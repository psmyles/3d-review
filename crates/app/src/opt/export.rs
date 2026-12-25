//! Exporting the processed chain: the dialog, the question asked before a file
//! open here is replaced, the worker that writes it, and the report once it lands.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use review_model::{ModelData, SourceExtras};
use review_optimize::export::planned_files;
use review_optimize::{
    CancelToken, ExportOptions, ExportReport, OptError, ProcessedResult, export_cancellable,
};
use review_ui::{ActivityId, NoticeKind};

use super::*;
use crate::paths::{FileStamp, same_file};

/// A chain to write, with everything the writing reads.
///
/// Captured when Export is clicked, not when the picker closes: the workspace
/// stays live behind the dialog, so a background run could land a different
/// chain, or the user edit the stack, between the click and the chosen path.
/// What they clicked Export on is what travels out to the dialog worker and
/// comes back to be written.
#[derive(Debug)]
pub(crate) struct ExportRequest {
    result: Arc<ProcessedResult>,
    /// The model the chain was processed from - the exporter reads its materials
    /// and node names.
    source: Arc<ModelData>,
    /// The source's property capture, or `None` if the chain was processed
    /// before it landed, which the report notes.
    extras: Option<Arc<SourceExtras>>,
    pub(crate) options: ExportOptions,
}

impl ExportRequest {
    /// The files exporting to `path` writes.
    fn files(&self, path: &Path) -> Vec<PathBuf> {
        let levels = self.result.lods.iter().map(|lod| lod.level);
        planned_files(levels, path, &self.options)
    }

    /// Write the chain to `path`, for the card `activity`. The export worker's
    /// whole job.
    fn write(self, path: &Path, cancel: &CancelToken, activity: ActivityId) -> OptExported {
        log::info!("exporting to {}", path.display());
        let started = Instant::now();
        let outcome = export_cancellable(
            &self.result.lods,
            &self.source,
            self.extras.as_deref(),
            path,
            &self.options,
            Some(cancel),
        );
        let files = match &outcome {
            Ok(report) => report.files.as_slice(),
            Err(OptError::ExportIncomplete { replaced, .. }) => replaced,
            Err(_) => &[],
        };
        // At once, while each file is still exactly as it was written.
        let written = files
            .iter()
            .filter_map(|file| Some((file.clone(), FileStamp::of(file)?)))
            .collect();
        // The failures are logged where they are reported, on the main thread.
        if let Ok(report) = &outcome {
            let files: Vec<String> = files
                .iter()
                .map(|file| file.display().to_string())
                .collect();
            log::info!(
                "exported {} meshes, {} triangles, in {:.2} s: {}",
                report.mesh_count,
                report.triangle_count,
                started.elapsed().as_secs_f64(),
                files.join(", ")
            );
        }
        OptExported {
            outcome,
            written,
            activity,
        }
    }
}

/// An export being written.
#[derive(Debug)]
pub(super) struct RunningExport {
    /// Its card.
    activity: ActivityId,
    /// The counter its worker's token reads: bumping it is what the card's Cancel
    /// does.
    stop: Arc<AtomicU64>,
    /// The files it will have written when it is done.
    files: Vec<PathBuf>,
}

/// A finished export, posted from its worker: what it wrote (or why it did not),
/// each file it put in place as it left it, and the card it opened.
#[derive(Debug)]
pub(crate) struct OptExported {
    outcome: Result<ExportReport, OptError>,
    written: Vec<(PathBuf, FileStamp)>,
    activity: ActivityId,
}

/// The file name the export dialog suggests, without its extension, for a model
/// called `model`. Never the model's own name: the dialog opens in the folder
/// used last, so that would put the model itself one confirmation away from being
/// replaced.
fn suggested_name(model: &str) -> String {
    if model.is_empty() {
        review_localization::tr(keys::app_dialogs::EXPORT_FILE_NAME).into_owned()
    } else {
        keys::app_dialogs::export_file_name_for(model)
    }
}

/// The first of the files `open` here that writing `files` would replace.
fn replaced_open_file<'a>(files: &[PathBuf], open: &'a [PathBuf]) -> Option<&'a Path> {
    open.iter()
        .find(|open| files.iter().any(|file| same_file(file, open)))
        .map(PathBuf::as_path)
}

impl App {
    /// File > Export, from any workspace: Opt's export settings, and the question
    /// where to save as soon as they are on screen beside a result. Without a
    /// result the settings are where the artist waits for it, or finds out what is
    /// missing.
    pub(crate) fn export_from_menu(&mut self) {
        self.ui.show_export();
        self.redraw.requested = true;
        // The list may have changed since the last run, and only Opt runs it.
        self.sync_opt();
        if self.ui.opt.processing {
            return;
        }
        if self.ui.opt.has_result() {
            self.export_opt_result();
        } else {
            self.notifications.info(
                review_localization::tr(keys::app_notifications::NOTHING_TO_EXPORT).into_owned(),
            );
        }
    }

    /// Ask where to write the current LOD chain.
    pub(super) fn export_opt_result(&mut self) {
        let Some(result) = self.opt.as_ref().and_then(|opt| opt.processed.clone()) else {
            self.notifications.error(
                review_localization::tr(keys::app_notifications::NOTHING_TO_EXPORT).into_owned(),
            );
            return;
        };
        // The capture the chain was processed with, and none if it was processed
        // before the capture landed (the rerun that fixes that may still be on
        // its way): the chain and the capture have to describe the same run.
        let with_capture = self
            .opt
            .as_ref()
            .is_some_and(OptSubsystem::processed_with_capture);
        let extras = self.scene_extras.clone().filter(|_| with_capture);

        self.ask(Dialog::ExportOpt {
            export: ExportRequest {
                result,
                source: Arc::clone(&self.scene_model),
                extras,
                options: self.ui.opt.stack.export,
            },
            name: suggested_name(&self.scene_model.name),
        });
    }

    /// The user chose `path` for `export`. A path that replaces a file open here
    /// is asked about before anything is written: the picker has only said that a
    /// file of that name exists, not that it is the model they are looking at.
    pub(crate) fn export_to(&mut self, path: PathBuf, export: ExportRequest) {
        match replaced_open_file(&export.files(&path), &self.scene_files) {
            Some(file) => {
                let file = crate::loading::file_label(file);
                self.ask(Dialog::ReplaceOpenFile { path, export, file });
            }
            None => self.spawn_opt_export(path, export),
        }
    }

    /// The answer to that question. A no is said back, so an export always ends
    /// in a notice - also where the question could not be put on screen, which
    /// counts as one.
    pub(crate) fn replace_open_file(&mut self, path: PathBuf, export: ExportRequest, go: bool) {
        if go {
            self.spawn_opt_export(path, export);
        } else {
            self.notifications.info(
                review_localization::tr(keys::app_notifications::EXPORT_CANCELLED).into_owned(),
            );
        }
    }

    /// Write `export` out to `path`.
    ///
    /// The write runs on a worker like processing does: a large chain in ASCII is
    /// slow enough to drop frames, and freezing the window mid-export is exactly
    /// the failure the workspace is built to avoid. Without an event loop to post
    /// back through (a test), it is written in place.
    fn spawn_opt_export(&mut self, path: PathBuf, export: ExportRequest) {
        let activity = self.notifications.begin_activity(
            review_localization::tr(keys::app_notifications::EXPORTING).into_owned(),
        );
        // A counter of the export's own, so its card's Cancel stops this export
        // and no other: the token is live until the counter leaves 0.
        let stop = Arc::new(AtomicU64::new(0));
        let cancel = CancelToken::new(Arc::clone(&stop), 0);
        if let Some(opt) = self.opt.as_mut() {
            opt.exports.push(RunningExport {
                activity,
                stop,
                files: export.files(&path),
            });
        }

        let Some(proxy) = self.textures.proxy.clone() else {
            let exported = export.write(&path, &cancel, activity);
            self.handle_opt_exported(exported);
            return;
        };
        let spawned = std::thread::Builder::new()
            .name("mesh-export".into())
            .spawn(move || {
                prof::thread_name("mesh-export");
                let _z = prof::zone!("Export");
                let exported = export.write(&path, &cancel, activity);
                let _ = proxy.send_event(UserEvent::OptExported(Box::new(exported)));
            });
        if let Err(error) = spawned {
            log::error!("could not start the export thread: {error}");
            self.forget_export(activity);
            self.notifications.end_activity(activity);
            self.notifications.error(
                review_localization::tr(keys::app_notifications::EXPORT_START_FAILED).into_owned(),
            );
        }
    }

    /// An export card's Cancel: ask that export's worker to stop. Whether
    /// `activity` was an export's card.
    ///
    /// The worker gives up before it replaces any file, and says so when it
    /// lands; one that had already put every file in place lands as a success,
    /// which is then the truth and is reported as one.
    pub(crate) fn cancel_opt_export(&mut self, activity: ActivityId) -> bool {
        let running = self.opt.iter().flat_map(|opt| &opt.exports);
        let Some(export) = running.into_iter().find(|run| run.activity == activity) else {
            return false;
        };
        export.stop.fetch_add(1, Ordering::Relaxed);
        log::info!("export cancel requested");
        true
    }

    /// Whether an export still being written will replace `file`.
    pub(crate) fn exporting_over(&self, file: &Path) -> bool {
        let running = self.opt.iter().flat_map(|opt| &opt.exports);
        running
            .flat_map(|export| &export.files)
            .any(|written| same_file(written, file))
    }

    /// Stop tracking the export that opened `activity`.
    fn forget_export(&mut self, activity: ActivityId) {
        if let Some(opt) = self.opt.as_mut() {
            opt.exports.retain(|export| export.activity != activity);
        }
    }

    /// Report a finished export on the main thread.
    pub(crate) fn handle_opt_exported(&mut self, exported: OptExported) {
        self.forget_export(exported.activity);
        self.notifications.end_activity(exported.activity);
        for (file, stamp) in &exported.written {
            self.wrote_file(file, *stamp);
        }
        match exported.outcome {
            Ok(report) => {
                let files = report.files.len();
                let name = report
                    .files
                    .first()
                    .map(|path| crate::loading::file_label(path))
                    .unwrap_or_else(|| {
                        review_localization::tr(keys::app_notifications::EXPORTED_FALLBACK)
                            .into_owned()
                    });
                let title = if files > 1 {
                    keys::app_notifications::ExportedMany {
                        files: files as f64,
                        triangles: report.triangle_count as f64,
                    }
                    .text()
                } else {
                    keys::app_notifications::ExportedOne {
                        file: name,
                        triangles: report.triangle_count as f64,
                    }
                    .text()
                };
                // The notes say what the model had that the file does not, which
                // the user should learn now rather than when the file reaches an
                // engine. They ride the success notice as its body rather than one
                // notice each, which would bury the export's own result under a
                // column of boxes.
                for note in &report.notes {
                    log::info!("export: {note}");
                }
                let notes = report
                    .notes
                    .iter()
                    .map(review_labels::opt::explain_export_note)
                    .collect();
                self.notifications.report(NoticeKind::Success, title, notes);
            }
            // A partial replacement is the one failure the user has to act on:
            // some of their assets on disk are now from this run and some are
            // not, so name them rather than leaving it to be discovered in an
            // engine.
            Err(OptError::ExportIncomplete {
                replaced,
                failed,
                reason,
            }) => {
                log::error!("FBX export incomplete at {}: {reason}", failed.display());
                let mut lines = vec![
                    keys::app_notifications::ExportIncompleteFile {
                        file: crate::loading::file_label(&failed),
                        reason: reason.clone(),
                    }
                    .text(),
                ];
                if replaced.is_empty() {
                    lines.push(
                        review_localization::tr(keys::app_notifications::EXPORT_NOTHING_CHANGED)
                            .into_owned(),
                    );
                } else {
                    lines.push(
                        review_localization::tr(keys::app_notifications::EXPORT_REPLACED)
                            .into_owned(),
                    );
                    lines.extend(replaced.iter().map(|path| crate::loading::file_label(path)));
                }
                self.notifications.report(
                    NoticeKind::Error,
                    review_localization::tr(keys::app_notifications::EXPORT_INCOMPLETE)
                        .into_owned(),
                    lines,
                );
            }
            // Its card's Cancel, honoured before anything was replaced.
            Err(OptError::Cancelled) => {
                log::info!("export cancelled; nothing written");
                self.notifications.info(
                    review_localization::tr(keys::app_notifications::EXPORT_CANCELLED).into_owned(),
                );
            }
            Err(error) => {
                log::error!("FBX export failed: {error}");
                self.notifications
                    .error(keys::app_notifications::export_failed(
                        review_labels::opt::explain_opt_error(&error),
                    ));
            }
        }
        if let Some(window) = self.window.as_ref() {
            window.request_redraw();
        }
    }
}

#[cfg(test)]
mod tests {
    use review_optimize::{LodPackaging, LodParams, OpKind, OptStack, ProcessInput, process};

    use review_ui::{StackItem, WorkspaceMode};

    use super::*;
    use crate::loading::RELOAD_SETTLE;
    use crate::test_scene::{Paint, Part, TestScene, part, viewer};

    const PAINT: [Paint; 1] = [Paint("Wood", [0.5; 3], None)];

    fn named(name: &'static str) -> Part {
        Part(name, None, "Wood")
    }

    /// The model on screen, put through `operation` and ready to be written.
    fn processed(app: &App, operation: OpKind) -> ExportRequest {
        let mut stack = OptStack::default();
        stack.push_op(operation);
        let result = process(ProcessInput {
            model: &app.scene_model,
            stack: &stack,
            render_vertex_size: 64,
            hidden_nodes: &[],
            extras: None,
        });
        ExportRequest {
            result: Arc::new(result.expect("the test scene is processed")),
            source: Arc::clone(&app.scene_model),
            extras: None,
            options: ExportOptions::default(),
        }
    }

    fn optimized(app: &App) -> ExportRequest {
        processed(app, OpKind::VertexFetch)
    }

    #[test]
    fn the_suggested_name_is_not_the_models_own() {
        assert_eq!(suggested_name("Crate"), "Crate_opt");
        assert_eq!(suggested_name(""), "optimized");
    }

    /// Whatever workspace it is asked from, and whether or not there is something
    /// to write yet.
    #[test]
    fn the_menu_leads_to_the_export_settings() {
        let scene = TestScene::new("export_menu");
        scene.export(&[named("Body")], &PAINT);
        let mut app = viewer();
        scene.open_in(&mut app);

        app.export_from_menu();
        assert_eq!(app.ui.mode, WorkspaceMode::Opt);
        assert_eq!(app.ui.opt.selected, None, "nothing in the list to export");

        app.ui.mode = WorkspaceMode::Uv;
        app.ui.opt.edit_stack(|stack| {
            stack.push_op(OpKind::VertexFetch);
        });
        app.export_from_menu();
        assert_eq!(app.ui.mode, WorkspaceMode::Opt);
        assert_eq!(app.ui.opt.selected, Some(StackItem::ExportSettings));
    }

    /// The picker has only said that a file of that name exists. Written over the
    /// open model, or one of a chain landing on it, is asked about first.
    #[test]
    fn an_export_over_an_open_file_is_asked_about_first() {
        let scene = TestScene::new("export_asks");
        scene.export(&[named("Body")], &PAINT);
        let mut app = viewer();
        scene.open_in(&mut app);
        let before = std::fs::read(scene.model()).expect("the model is there");

        app.export_to(scene.model(), optimized(&app));
        let after = std::fs::read(scene.model()).expect("the model is still there");
        assert_eq!(before, after, "nothing is written before the answer");
        app.replace_open_file(scene.model(), optimized(&app), false);
        let after = std::fs::read(scene.model()).expect("the model is still there");
        assert_eq!(before, after, "the answer was no");
        app.replace_open_file(scene.model(), optimized(&app), true);
        let after = std::fs::read(scene.model()).expect("the export is there");
        assert_ne!(before, after, "the answer was yes");

        app.export_to(scene.file("Other.fbx"), optimized(&app));
        assert!(
            scene.file("Other.fbx").exists(),
            "no question about this one"
        );
    }

    /// Also when only one of the files does: a level of a chain written one file
    /// each, or an animation file attached to the model.
    #[test]
    fn a_chain_that_lands_on_an_open_file_replaces_it() {
        let scene = TestScene::new("export_chain");
        scene.export(&[named("Body")], &PAINT);
        let mut app = viewer();
        scene.open_in(&mut app);
        let mut chain = processed(&app, OpKind::SimplifyLod(LodParams::default()));
        chain.options.packaging = LodPackaging::FilePerLod;
        let open = [PathBuf::from("Crate_LOD1.fbx"), PathBuf::from("Walk.fbx")];

        let replaced = |path: &str| replaced_open_file(&chain.files(Path::new(path)), &open);
        assert_eq!(replaced("Crate.fbx"), Some(open[0].as_path()));
        assert_eq!(replaced("Crate_opt.fbx"), None);
        let walk = optimized(&app).files(Path::new("Walk.fbx"));
        assert_eq!(replaced_open_file(&walk, &open), Some(open[1].as_path()));
    }

    /// Taken for the artist's, the viewer's own export would become the model on
    /// screen and be optimized a second time. The artist's next export is still
    /// theirs.
    #[test]
    fn the_viewers_own_export_is_not_opened_as_a_changed_model() {
        let scene = TestScene::new("export_own");
        scene.export(&[named("Body")], &PAINT);
        let mut app = viewer();
        app.opt = Some(OptSubsystem::default());
        scene.open_in(&mut app);
        let before = Arc::clone(&app.scene_model);
        let settled = Instant::now() + 2 * RELOAD_SETTLE;

        app.replace_open_file(scene.model(), optimized(&app), true);
        app.model_file_changed(&scene.model());
        app.reload_if_due(settled);
        assert!(Arc::ptr_eq(&app.scene_model, &before));

        scene.export(&[named("Body"), named("Door")], &PAINT);
        app.model_file_changed(&scene.model());
        app.reload_if_due(settled);
        part(&app, "Door");
    }

    /// The change is seen as the file is replaced, which can be before the export
    /// is back with what it wrote.
    #[test]
    fn a_change_waits_for_the_export_that_may_have_made_it() {
        let scene = TestScene::new("export_running");
        scene.export(&[named("Body")], &PAINT);
        let mut app = viewer();
        scene.open_in(&mut app);
        let before = Arc::clone(&app.scene_model);
        let settled = Instant::now() + 2 * RELOAD_SETTLE;
        let activity = app.notifications.begin_activity("");
        app.opt = Some(OptSubsystem {
            exports: vec![RunningExport {
                activity,
                stop: Arc::default(),
                files: vec![scene.model()],
            }],
            ..OptSubsystem::default()
        });

        scene.export(&[named("Body"), named("Door")], &PAINT);
        app.model_file_changed(&scene.model());
        app.reload_if_due(settled);
        assert!(Arc::ptr_eq(&app.scene_model, &before));

        // It wrote nothing after all, so the change was somebody else's.
        app.handle_opt_exported(OptExported {
            outcome: Err(OptError::Cancelled),
            written: Vec::new(),
            activity,
        });
        app.reload_if_due(settled);
        part(&app, "Door");
    }
}
