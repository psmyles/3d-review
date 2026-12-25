//! The one cross-module message bus: everything a worker thread, a watcher or
//! the shell posts back into the event loop.
//!
//! `winit` delivers these to `App::user_event`, which hands them to
//! [`App::handle_event`] — a background job never touches `App` directly.

use std::path::PathBuf;

use review_shell_macos::CliInstallError;

use crate::texture_manager::TextureDecode;
use crate::{App, audit, dialog, imported_textures, loading, opt, update};

/// Custom event posted from a background thread to the winit event loop, so work
/// done off the main thread is applied back on it (the redraw loop + all renderer
/// state stay in `app` — invariant 6).
///
/// Deliberately not `Clone`: a variant carries a whole LOD chain of meshes, and
/// an accidental clone would deep-copy every one of them (invariant 1).
#[derive(Debug)]
pub(crate) enum UserEvent {
    /// A watched file changed: a texture the scene holds is re-decoded and
    /// re-uploaded, and the model's own file is opened again. Posted by the
    /// file-watcher thread (`watch.rs`), as the path the viewer holds the file by.
    FileChanged(PathBuf),
    /// A background texture decode finished (posted by the decode thread). The
    /// result is uploaded + the slot/binding updated here on the main thread.
    TextureDecoded(TextureDecode),
    /// A background Opt processing run finished (posted by the optimize thread).
    /// Boxed because a `ProcessedResult` carries a mesh per LOD level, which
    /// would otherwise make every variant of this enum that large.
    OptProcessed(Box<opt::OptProcessed>),
    /// A background Opt run reached a new step, or moved within one (posted by
    /// the optimize thread, which sends only a line that has changed and
    /// deliberately no time throttle - see `opt/process.rs`). Rewrites the
    /// optimizing card's stage line in place.
    OptProgressed(opt::OptProgressed),
    /// A background Opt run produced a mesh part way through (posted by the
    /// optimize thread, throttled there to a few a second). Drawn in place of
    /// the finished level until that run lands. Boxed: it carries a whole model.
    OptPreviewed(Box<opt::OptPreviewed>),
    /// A background audit run finished (posted by the audit thread). Boxed: the
    /// report carries every finding's element list.
    AuditDone(Box<audit::AuditDone>),
    /// A background FBX export finished (posted by the export thread).
    OptExported(Box<crate::opt::OptExported>),
    /// A background import has parsed every file of an open request (posted by
    /// the import thread). Boxed because it carries the parsed models.
    FilesParsed(Box<loading::FilesParsed>),
    /// A background model import reached a new stage, or moved within one
    /// (posted by the import thread, already throttled there — see
    /// `loading/parse.rs` — or by the measuring thread once per stage, see
    /// `loading/measure.rs`). Rewrites the loading card's stage line in place.
    ModelLoadProgress(loading::ModelLoadProgress),
    /// One of the measurements the import deferred until after the model was on
    /// screen has landed (posted by the same thread, which keeps measuring once
    /// it has published the mesh). Boxed because the draw-group table is one
    /// entry per (node, material) pair.
    ModelMeasured(Box<loading::ModelMeasured>),
    /// The source-property capture of the model on screen has been marshaled
    /// (posted by the import thread right after the mesh). Carried for the
    /// exporter; nothing in the viewport reads it.
    SourceExtrasReady(Box<loading::SourceExtrasReady>),
    /// The textures the model's own materials name have been found and decoded
    /// (posted by the thread `imported_textures.rs` starts once the capture
    /// that names them lands). Boxed: it carries every decoded image.
    ImportedTexturesLoaded(Box<imported_textures::ImportedTexturesLoaded>),
    /// A native file dialog closed (posted by the thread that opened it —
    /// `docs/ARCHITECTURE.md`, Platform decisions D9). `None` when the user
    /// cancelled. Boxed because the export variant carries a whole LOD chain's
    /// worth of `Arc`s.
    DialogDone(Option<Box<dialog::DialogAnswer>>),
    /// Help > Check for Updates has its answer (posted by the thread that asked
    /// GitHub - see `update.rs`).
    UpdateChecked(update::UpdateCheck),
    /// 3D Review > Install Command Line Tool finished (posted by the thread that
    /// waited on it - see `cli_install.rs`). macOS only.
    CliInstalled(Result<PathBuf, CliInstallError>),
    /// The OS asked for a file to be opened (`docs/ARCHITECTURE.md`, Platform
    /// decisions D14): a Finder double-click, an `open(1)`, or a drop on the Dock
    /// icon. One event per file, however many are opened at once. macOS only — Windows delivers the same intent as `argv[1]`, which
    /// `main` reads directly.
    OpenPath(PathBuf),
    /// A macOS menu item the viewer performs itself was chosen (D15). Routed
    /// through the loop rather than acted on in muda's callback so it lands on the
    /// main thread, in order with every other event, instead of racing the state
    /// it is about to change.
    MenuCommand(review_shell_macos::MenuCommand),
    /// A line was logged while the Log window is open (posted by whichever
    /// thread logged it, at most once until the window next reads the log).
    /// Asks for a frame, which is where the window is handed the line.
    LogUpdated,
}

impl App {
    /// Hand `event` to whatever owns its concern.
    pub(crate) fn handle_event(&mut self, event: UserEvent) {
        match event {
            UserEvent::FileChanged(path) => {
                self.reload_texture_file(&path);
                self.model_file_changed(&path);
            }
            UserEvent::TextureDecoded(decode) => self.handle_texture_decoded(decode),
            UserEvent::OptProcessed(message) => self.handle_opt_processed(*message),
            UserEvent::OptProgressed(message) => self.handle_opt_progressed(message),
            UserEvent::OptPreviewed(message) => self.handle_opt_previewed(*message),
            UserEvent::OptExported(outcome) => self.handle_opt_exported(*outcome),
            UserEvent::AuditDone(done) => self.handle_audit_done(*done),
            UserEvent::FilesParsed(message) => self.handle_files_parsed(*message),
            UserEvent::ModelLoadProgress(message) => self.handle_model_load_progress(message),
            UserEvent::ModelMeasured(message) => self.handle_model_measured(*message),
            UserEvent::SourceExtrasReady(message) => self.handle_source_extras_ready(*message),
            UserEvent::ImportedTexturesLoaded(message) => {
                self.handle_imported_textures_loaded(*message);
            }
            UserEvent::DialogDone(answer) => self.handle_dialog_done(answer),
            UserEvent::OpenPath(path) => self.loads.gather(path, loading::OpenIntent::NewSession),
            UserEvent::MenuCommand(command) => self.handle_menu_command(command),
            UserEvent::UpdateChecked(result) => self.handle_update_checked(result),
            UserEvent::CliInstalled(result) => self.handle_cli_installed(result),
            // Only an open Log window asks for these, but one can close between
            // the line being logged and this arriving.
            UserEvent::LogUpdated => {
                if self.ui.log.open {
                    self.request_redraw();
                }
            }
        }
    }
}
