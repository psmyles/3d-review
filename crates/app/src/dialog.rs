//! Native file dialogs, opened on a worker thread and answered back through the
//! event loop (`docs/ARCHITECTURE.md`, Platform decisions D9).
//!
//! Every `rfd` call used to run *inline*, inside the winit callback that handled
//! the click or the key: the event loop stopped while the OS ran its own modal
//! loop, and picked up again with the answer in hand. Three of those sites were
//! reached from `render()` itself, one frame deep in the draw. On Windows that
//! merely freezes the window; on macOS it is a reliable abort, because nothing
//! called from a winit callback may pump a run loop of its own — AppKit ends the
//! process rather than re-entering.
//!
//! So a dialog now takes the shape every other slow thing in this crate already
//! has (`loading.rs`, `texture_manager.rs`, `opt.rs`): the request goes to a
//! worker thread, the worker blocks on the OS dialog, and the answer comes home
//! as a [`UserEvent::DialogDone`] applied on the main thread. The event loop
//! keeps running the whole time, so the viewport still draws and animates while
//! the picker is up. (On Windows the picker is owned by the window, so it stays
//! in front of it and the window takes no input until it closes — see
//! [`App::dialog_picker`].)
//!
//! Two consequences the inline version got for free and this one has to arrange:
//!
//! * **One dialog at a time.** A modal dialog made a second one unreachable —
//!   the window it would have been asked from was frozen. Nothing freezes now, so
//!   `Ctrl+O` twice in a row would open two pickers; [`App::ask`] drops a request
//!   that arrives while one is open, and says so.
//! * **The answer's payload is captured when the dialog opens, not when it
//!   closes.** An export or a preset save is *about* something — a LOD chain, an
//!   operation stack — and while the picker is up the user can still edit the
//!   stack or a background run can land a new chain. Writing whatever the state
//!   happened to be at the moment they clicked Save would be a race with no
//!   visible cause, so each request carries its own subject with it, out to the
//!   worker and back. What the user chose Export on is what gets exported.

use std::path::PathBuf;
use std::sync::Arc;

use review_optimize::{OptStack, preset};

use crate::cli_command::absolute;
use crate::events::UserEvent;
use crate::keys;
use crate::loading::OpenIntent;
use crate::opt::ExportRequest;
use crate::{App, prof};

/// A dialog to open, carrying whatever its answer will act on.
///
/// Deliberately not `Clone`: the export variant holds a whole LOD chain, and an
/// accidental clone would deep-copy every mesh in it (invariant 1). The `Arc`s
/// are shares of what the app already holds, so building one of these is cheap
/// however large the model.
#[derive(Debug)]
pub(crate) enum Dialog {
    /// Pick the FBX files to open as a new session (`Ctrl+O`, the toolbar, a
    /// double-click on the empty viewport): a model, and any animation files to
    /// play on it.
    OpenModel,
    /// Pick animation files to attach to the model on screen.
    AddAnimations,
    /// Pick any number of images to add to the scene texture pool.
    ImportTextures,
    /// Choose where to write the Opt workspace's LOD chain.
    ExportOpt {
        /// The chain as it stood when Export was clicked.
        export: ExportRequest,
        /// The file name to suggest, without its extension; the per-LOD packaging
        /// also suffixes it.
        name: String,
    },
    /// Say what exporting to `path` does before it is done: it replaces a file
    /// open in the viewer, `file` by name.
    ReplaceOpenFile {
        path: PathBuf,
        export: ExportRequest,
        file: String,
    },
    /// Choose where to write an operation-stack preset. The JSON is serialized
    /// before the dialog opens, so it describes the stack the user was looking at.
    SavePreset {
        json: String,
        stack: Arc<OptStack>,
        /// Copy the command that runs it once it is saved.
        copy_command: bool,
    },
    /// Pick an operation-stack preset to load.
    LoadPreset,
    /// Choose where to save the audit profile. The file's name becomes the
    /// profile's, so it is serialized once the picker answers; the profile is
    /// the one the user was looking at when they asked.
    SaveAuditProfile {
        profile: Arc<review_audit::AuditProfile>,
        /// Copy the command that checks against it once it is saved.
        copy_command: bool,
    },
    /// Pick an audit profile to load.
    LoadAuditProfile,
    /// Pick a palette for the Vertex Color panel's palette-index mode.
    LoadPalette,
    /// Choose where to save the audit report, built before the picker opens.
    /// `stem` is the model's name, for the default file name.
    SaveAuditReport { json: String, stem: String },
}

/// A dialog the user answered, with the request's payload carried back alongside
/// the path(s) they chose. A cancelled picker produces no answer at all.
#[derive(Debug)]
pub(crate) enum DialogAnswer {
    OpenModel(Vec<PathBuf>),
    AddAnimations(Vec<PathBuf>),
    ImportTextures(Vec<PathBuf>),
    ExportOpt {
        path: PathBuf,
        export: ExportRequest,
    },
    ReplaceOpenFile {
        path: PathBuf,
        export: ExportRequest,
        /// The user said to go ahead.
        go: bool,
    },
    SavePreset {
        path: PathBuf,
        json: String,
        stack: Arc<OptStack>,
        copy_command: bool,
    },
    LoadPreset(PathBuf),
    SaveAuditProfile {
        path: PathBuf,
        profile: Arc<review_audit::AuditProfile>,
        copy_command: bool,
    },
    LoadAuditProfile(PathBuf),
    LoadPalette(PathBuf),
    SaveAuditReport {
        path: PathBuf,
        json: String,
    },
}

impl Dialog {
    /// A short name for the worker thread, so a Tracy capture says which dialog is
    /// up rather than showing five identically-named threads.
    fn thread_name(&self) -> &'static str {
        match self {
            Dialog::OpenModel => "dialog-open-model",
            Dialog::AddAnimations => "dialog-add-animations",
            Dialog::ImportTextures => "dialog-import-textures",
            Dialog::ExportOpt { .. } => "dialog-export",
            Dialog::ReplaceOpenFile { .. } => "dialog-replace-open-file",
            Dialog::SavePreset { .. } => "dialog-save-preset",
            Dialog::LoadPreset => "dialog-load-preset",
            Dialog::SaveAuditProfile { .. } => "dialog-save-audit-profile",
            Dialog::LoadAuditProfile => "dialog-load-audit-profile",
            Dialog::LoadPalette => "dialog-load-palette",
            Dialog::SaveAuditReport { .. } => "dialog-save-audit-report",
        }
    }

    /// Run the dialog, built on `picker`, or on `question` if it is one.
    /// **Blocks** for as long as it is on screen, which is why this is only ever
    /// called from the worker [`App::ask`] spawns.
    fn ask(self, picker: rfd::FileDialog, question: rfd::MessageDialog) -> Option<DialogAnswer> {
        match self {
            Dialog::OpenModel => picker
                .add_filter(
                    review_localization::tr(keys::app_dialogs::FILTER_MODELS),
                    &["fbx", "gltf", "glb"],
                )
                .add_filter(
                    review_localization::tr(keys::app_dialogs::FILTER_FBX),
                    &["fbx"],
                )
                .add_filter(
                    review_localization::tr(keys::app_dialogs::FILTER_GLTF),
                    &["gltf", "glb"],
                )
                .set_title(review_localization::tr(keys::app_dialogs::OPEN_MODEL))
                .pick_files()
                .map(DialogAnswer::OpenModel),
            Dialog::AddAnimations => picker
                .add_filter(
                    review_localization::tr(keys::app_dialogs::FILTER_FBX),
                    &["fbx"],
                )
                .set_title(review_localization::tr(keys::app_dialogs::ADD_ANIMATIONS))
                .pick_files()
                .map(DialogAnswer::AddAnimations),
            Dialog::ImportTextures => picker
                .add_filter(
                    review_localization::tr(keys::app_dialogs::FILTER_IMAGE),
                    // Every format fire-decode decodes (FD9), as drag-and-drop accepts them.
                    review_render::texture_extensions(),
                )
                .set_title(review_localization::tr(keys::app_dialogs::IMPORT_TEXTURES))
                .pick_files()
                .map(DialogAnswer::ImportTextures),
            Dialog::ExportOpt { export, name } => {
                let extension = export.options.file_type.extension();
                let filter = match export.options.file_type {
                    review_optimize::ExportFileType::Fbx => keys::app_dialogs::FILTER_FBX,
                    review_optimize::ExportFileType::Glb => keys::app_dialogs::FILTER_GLB,
                };
                picker
                    .set_title(review_localization::tr(keys::app_dialogs::EXPORT_MESH))
                    .add_filter(review_localization::tr(filter), &[extension])
                    .set_file_name(format!("{name}.{extension}")) // localization: exempt a file name and its extension, not prose
                    .save_file()
                    .map(|path| DialogAnswer::ExportOpt { path, export })
            }
            Dialog::ReplaceOpenFile { path, export, file } => {
                let replace =
                    review_localization::tr(keys::app_dialogs::REPLACE_OPEN_FILE_GO).into_owned();
                let cancel = review_localization::tr(keys::app_dialogs::REPLACE_OPEN_FILE_CANCEL)
                    .into_owned();
                let answer = question
                    .set_level(rfd::MessageLevel::Warning)
                    .set_title(review_localization::tr(
                        keys::app_dialogs::REPLACE_OPEN_FILE,
                    ))
                    .set_description(format!(
                        "{}\n\n{}",
                        keys::app_dialogs::replace_open_file_detail(file),
                        review_localization::tr(keys::app_dialogs::REPLACE_OPEN_FILE_ADVICE)
                    ))
                    .set_buttons(rfd::MessageButtons::OkCancelCustom(replace.clone(), cancel))
                    .show();
                // Windows' message box has no labels of its own to give: its
                // buttons read OK and Cancel, and the first answers as `Ok`.
                let go = answer == rfd::MessageDialogResult::Ok
                    || answer == rfd::MessageDialogResult::Custom(replace);
                Some(DialogAnswer::ReplaceOpenFile { path, export, go })
            }
            Dialog::SavePreset {
                json,
                stack,
                copy_command,
            } => picker
                .set_title(review_localization::tr(keys::app_dialogs::SAVE_PRESET))
                .add_filter(
                    review_localization::tr(keys::app_dialogs::FILTER_PRESET),
                    &[preset::PRESET_EXTENSION],
                )
                .set_file_name(review_localization::tr(keys::app_dialogs::PRESET_FILE_NAME))
                .save_file()
                .map(|path| DialogAnswer::SavePreset {
                    path,
                    json,
                    stack,
                    copy_command,
                }),
            Dialog::LoadPreset => picker
                .set_title(review_localization::tr(keys::app_dialogs::LOAD_PRESET))
                .add_filter(
                    review_localization::tr(keys::app_dialogs::FILTER_PRESET),
                    &[preset::PRESET_EXTENSION],
                )
                .pick_file()
                .map(DialogAnswer::LoadPreset),
            Dialog::SaveAuditProfile {
                profile,
                copy_command,
            } => picker
                .set_title(review_localization::tr(
                    keys::app_dialogs::SAVE_AUDIT_PROFILE,
                ))
                .add_filter(
                    review_localization::tr(keys::app_dialogs::FILTER_AUDIT_PROFILE),
                    &[review_audit::profile::envelope::PROFILE_EXTENSION],
                )
                .set_file_name(if profile.name.trim().is_empty() {
                    review_localization::tr(keys::app_dialogs::AUDIT_PROFILE_FILE_NAME).into_owned()
                } else {
                    format!(
                        "{}.{}", // localization: exempt a file name and its extension, not prose
                        profile.name.trim(),
                        review_audit::profile::envelope::PROFILE_EXTENSION
                    )
                })
                .save_file()
                .map(|path| DialogAnswer::SaveAuditProfile {
                    path,
                    profile,
                    copy_command,
                }),
            Dialog::LoadAuditProfile => picker
                .set_title(review_localization::tr(
                    keys::app_dialogs::LOAD_AUDIT_PROFILE,
                ))
                .add_filter(
                    review_localization::tr(keys::app_dialogs::FILTER_AUDIT_PROFILE),
                    &[review_audit::profile::envelope::PROFILE_EXTENSION],
                )
                .pick_file()
                .map(DialogAnswer::LoadAuditProfile),
            Dialog::LoadPalette => picker
                .set_title(review_localization::tr(keys::app_dialogs::LOAD_PALETTE))
                .add_filter(
                    review_localization::tr(keys::app_dialogs::FILTER_PALETTE),
                    &["json", "png"],
                )
                .pick_file()
                .map(DialogAnswer::LoadPalette),
            Dialog::SaveAuditReport { json, stem } => picker
                .set_title(review_localization::tr(
                    keys::app_dialogs::SAVE_AUDIT_REPORT,
                ))
                .add_filter(
                    review_localization::tr(keys::app_dialogs::FILTER_AUDIT_REPORT),
                    &["json"],
                )
                .set_file_name(keys::app_dialogs::audit_report_file_name(stem))
                .save_file()
                .map(|path| DialogAnswer::SaveAuditReport { path, json }),
        }
    }
}

impl App {
    /// Open a dialog on a worker thread. Its answer arrives later as
    /// [`UserEvent::DialogDone`] and is applied by [`Self::handle_dialog_done`].
    ///
    /// A request that arrives while another dialog is open is dropped: the OS
    /// modal used to make a second one unreachable, and two pickers fighting over
    /// the same click is not an improvement on that. It is dropped *out loud*:
    /// a picker that has ended up out of sight would otherwise turn every later
    /// Ctrl+O, Export or Load Preset into a command that does nothing at all.
    pub(crate) fn ask(&mut self, dialog: Dialog) {
        if self.dialog_open {
            log::info!(
                "a file dialog is already open; {} not opened",
                dialog.thread_name()
            );
            self.notifications.info(
                review_localization::tr(keys::app_notifications::DIALOG_ALREADY_OPEN).into_owned(),
            );
            return;
        }
        // Without a proxy there is nowhere for the answer to land. `main` installs
        // one before the loop runs, so this is unreachable in a real launch — and
        // the fallback is *not* to run the dialog inline, which is the exact thing
        // this module exists to stop doing.
        let Some(proxy) = self.textures.proxy.clone() else {
            log::error!("no event-loop proxy; cannot open a file dialog");
            self.notifications.error(
                review_localization::tr(keys::app_notifications::DIALOG_FAILED).into_owned(),
            );
            return;
        };

        self.dialog_open = true;
        let name = dialog.thread_name();
        let picker = self.dialog_picker();
        let question = self.dialog_question();
        let spawned = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                prof::thread_name(name);
                let answer = dialog.ask(picker, question);
                // A send failure only means the event loop has exited.
                let _ = proxy.send_event(UserEvent::DialogDone(answer.map(Box::new)));
            });
        if let Err(error) = spawned {
            // The OS would not give us a thread (it is out of them, or of memory).
            // Nothing opened, so nothing is waiting on an answer.
            self.dialog_open = false;
            log::error!("could not start the file dialog thread: {error}");
            self.notifications.error(
                review_localization::tr(keys::app_notifications::DIALOG_FAILED).into_owned(),
            );
        }
    }

    /// The picker every dialog is built on: owned by the viewer's window on
    /// Windows, so it opens in front of that window and stays in front of it.
    ///
    /// An unowned picker shown from a worker thread can come up behind the
    /// window it was asked from, where it reads as a click that did nothing.
    /// Setting the owner only reads the window's handle, here on the main
    /// thread; the dialog is still shown on the worker, so nothing about D9
    /// changes. Owned, the picker is modal to the window the way a native one
    /// is — the viewport keeps drawing and animating while it is up, but takes
    /// no input. Not on macOS: rfd raises its panel above every window there
    /// already, and an owner would turn the panel into a sheet, which is a
    /// different dialog rather than a fix.
    fn dialog_picker(&self) -> rfd::FileDialog {
        match self.window.as_deref() {
            Some(window) if cfg!(windows) => rfd::FileDialog::new().set_parent(window),
            _ => rfd::FileDialog::new(),
        }
    }

    /// The message box a question is asked in: owned by the viewer's window on
    /// every system. On macOS too, where that makes it a sheet on the window it is
    /// about; without an owner, rfd's alert there holds the main thread until it is
    /// answered, and the viewport would stand still behind it.
    fn dialog_question(&self) -> rfd::MessageDialog {
        match self.window.as_deref() {
            Some(window) => rfd::MessageDialog::new().set_parent(window),
            None => rfd::MessageDialog::new(),
        }
    }

    /// Apply a finished dialog on the main thread — the continuation of whichever
    /// request opened it, running exactly where the inline `rfd` call used to
    /// return.
    pub(crate) fn handle_dialog_done(&mut self, answer: Option<Box<DialogAnswer>>) {
        self.dialog_open = false;
        let Some(answer) = answer else {
            // Cancelled: nothing to apply, and nothing on screen changed.
            return;
        };
        match *answer {
            DialogAnswer::OpenModel(paths) => self.open_files(paths, OpenIntent::NewSession),
            DialogAnswer::AddAnimations(paths) => self.open_files(paths, OpenIntent::Attach),
            DialogAnswer::ImportTextures(files) => {
                for path in files {
                    self.import_texture_path(path);
                }
            }
            DialogAnswer::ExportOpt { path, export } => self.export_to(path, export),
            DialogAnswer::ReplaceOpenFile { path, export, go } => {
                self.replace_open_file(path, export, go);
            }
            DialogAnswer::SavePreset {
                path,
                json,
                stack,
                copy_command,
            } => {
                if self.write_opt_preset(&path, &json, stack) && copy_command {
                    self.copy_optimize_command_with(&absolute(&path));
                }
            }
            DialogAnswer::LoadPreset(path) => self.read_opt_preset(&path),
            DialogAnswer::SaveAuditProfile {
                path,
                profile,
                copy_command,
            } => {
                if self.write_audit_profile(&path, &profile) && copy_command {
                    self.copy_check_command_with(&absolute(&path));
                }
            }
            DialogAnswer::LoadAuditProfile(path) => self.read_audit_profile(&path),
            DialogAnswer::LoadPalette(path) => self.load_palette(&path),
            DialogAnswer::SaveAuditReport { path, json } => self.write_audit_report(&path, &json),
        }
        if let Some(window) = self.window.as_ref() {
            window.request_redraw();
        }
    }
}
