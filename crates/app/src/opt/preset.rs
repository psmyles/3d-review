//! The operation stack on disk: the one used last, kept for the next launch, and
//! the Save / Load preset dialogs.

use std::path::Path;
use std::sync::Arc;

use review_optimize::preset;
use review_ui::SavedFile;

use super::*;
use crate::last_used::LastUsed;

/// The stack used last, in the config directory: a preset like any other.
const LAST_STACK_FILE: &str = "opt-stack.json";

impl App {
    /// Start the session with the stack the last one ended with.
    pub(crate) fn restore_last_stack(&mut self) {
        let revision = self.ui.opt.stack_revision;
        self.start_with_stack(LastUsed::new(LAST_STACK_FILE, revision));
    }

    /// Start with the stack in `kept`, or with an empty one when there is none
    /// this build can read.
    fn start_with_stack(&mut self, mut kept: LastUsed) {
        match kept
            .read()
            .map(|json| preset::from_json_with_repairs(&json))
        {
            None => {}
            Some(Ok((stack, repairs))) => {
                self.ui.opt.set_stack(Arc::new(stack));
                if repairs.unknown_operations.is_empty() {
                    kept.holds(self.ui.opt.stack_revision);
                } else {
                    self.notifications
                        .warning(keys::app_notifications::last_stack_shortened(
                            repairs.unknown_operations.join(", "),
                        ));
                    kept.outdated();
                }
            }
            Some(Err(error)) => {
                log::warn!("saved Opt stack rejected: {error}");
                self.notifications
                    .warning(keys::app_notifications::last_stack_reset(
                        review_labels::opt::explain_opt_error(&error),
                    ));
                kept.outdated();
            }
        }
        self.last_stack = kept;
    }

    /// Write the stack for the next launch, if it was edited since it last was.
    ///
    /// Without what is set on single objects. That is about the model on screen,
    /// and goes when another is opened, as every model is to the next session.
    pub(crate) fn keep_opt_stack(&mut self) {
        let stack = &self.ui.opt.stack;
        self.last_stack.keep(self.ui.opt.stack_revision, || {
            let mut stack = OptStack::clone(stack);
            stack.clear_overrides();
            preset::to_json(&stack)
        });
    }

    /// Ask where to save the operation stack as a preset.
    ///
    /// The stack is serialized before the picker opens, for the same reason the
    /// export captures its chain: the chrome keeps running behind the dialog, so
    /// the stack the user was looking at when they clicked Save is the one that
    /// gets written, not whatever it has become by the time they choose a name.
    ///
    /// With `copy_command`, the `review3d-cli` command that runs the preset is on
    /// the clipboard once it is saved.
    pub(crate) fn save_opt_preset(&mut self, copy_command: bool) {
        // Per-object overrides address node *indices*, which mean nothing in
        // another file. Record the name of each one's object on the way out so
        // the preset can be rebound wherever it is loaded; the live stack keeps
        // addressing by index.
        let mut stack = (*self.ui.opt.stack).clone();
        stack.stamp_node_names(&self.scene.model.nodes);
        let json = match preset::to_json(&stack) {
            Ok(json) => json,
            Err(error) => {
                self.notifications
                    .error(keys::app_notifications::preset_build_failed(
                        review_labels::opt::explain_opt_error(&error),
                    ));
                return;
            }
        };
        self.ask(Dialog::SavePreset {
            json,
            stack: Arc::clone(&self.ui.opt.stack),
            copy_command,
        });
    }

    /// Write a serialized preset to the chosen path. `stack` is what it was made
    /// from. Returns whether it was written.
    ///
    /// Replaced rather than overwritten (`write_bytes_replacing`): saving over an
    /// existing preset truncates it before the first byte lands, so a failure
    /// halfway through would cost the user the setup they were replacing as well
    /// as the one they were saving.
    pub(crate) fn write_opt_preset(
        &mut self,
        path: &Path,
        json: &str,
        stack: Arc<OptStack>,
    ) -> bool {
        match review_optimize::write_bytes_replacing(path, json) {
            Ok(()) => {
                self.ui.opt.saved = Some(SavedFile::new(path.to_owned(), stack));
                self.notifications
                    .success(keys::app_notifications::preset_saved(
                        crate::loading::file_label(path),
                    ));
                true
            }
            Err(error) => {
                log::error!("preset save failed {}: {error}", path.display());
                self.notifications
                    .error(keys::app_notifications::couldnt_save(
                        crate::loading::file_label(path),
                    ));
                false
            }
        }
    }

    /// Ask for a preset to load.
    pub(super) fn load_opt_preset(&mut self) {
        self.ask(Dialog::LoadPreset);
    }

    /// Apply a chosen preset file to the operation stack.
    pub(crate) fn read_opt_preset(&mut self, path: &Path) {
        let json = match std::fs::read_to_string(path) {
            Ok(json) => json,
            Err(error) => {
                log::error!("preset read failed {}: {error}", path.display());
                self.notifications
                    .error(keys::app_notifications::couldnt_read(
                        crate::loading::file_label(path),
                    ));
                return;
            }
        };
        let (mut stack, repairs) = match preset::from_json_with_repairs(&json) {
            Ok(loaded) => loaded,
            Err(error) => {
                self.notifications
                    .error(keys::app_notifications::preset_load_failed(
                        review_labels::opt::explain_opt_error(&error),
                    ));
                return;
            }
        };

        // A preset authored against another asset carries that asset's node
        // indices, which say nothing about *which* object was meant here. Each
        // override names its object, so match on that and drop what this model
        // has no unambiguous answer for.
        let report = stack.rebind_to_model(&self.scene.model.nodes);

        let stack = Arc::new(stack);
        self.ui.opt.saved = Some(SavedFile::new(path.to_owned(), Arc::clone(&stack)));
        self.ui.opt.set_stack(stack);
        self.schedule_reprocess();
        self.redraw.requested = true;

        self.notifications
            .success(keys::app_notifications::preset_loaded(
                crate::loading::file_label(path),
            ));
        for line in review_labels::opt::repair_notes(repairs)
            .into_iter()
            .chain(review_labels::opt::rebind_notes(report))
        {
            self.notifications.warning(line);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use review_optimize::{FbxFormat, OpKind};

    use crate::App;
    use crate::last_used::LastUsed;
    use crate::test_scene::TestScene;

    /// A viewer started where the last session kept its stack at `path`.
    fn started(path: PathBuf) -> App {
        let mut app = App::default();
        app.start_with_stack(LastUsed::at(path, 0));
        app
    }

    /// A stack nobody saved as a preset is there again at the next launch, with
    /// the export settings beside it. What was set on one object was about the
    /// model that was open then. A drag is written once, when it ends.
    #[test]
    fn the_stack_used_last_is_there_at_the_next_launch() {
        let scene = TestScene::new("opt_stack_kept");
        let path = scene.file("opt-stack.json");
        let mut app = started(path.clone());
        app.ui.opt.edit_stack(|stack| {
            stack.push_op(OpKind::Overdraw { threshold: 1.25 });
            stack.push_op(OpKind::VertexFetch);
            stack.export.format = FbxFormat::Ascii;
            stack.node_override_mut(3).exclude = true;
        });
        app.drag_in_progress = true;
        app.sync_opt();
        assert!(!path.exists(), "the drag goes on");
        app.drag_in_progress = false;
        app.sync_opt();

        let next = started(path);
        let kinds = |app: &App| {
            let ops = app.ui.opt.stack.ops.iter();
            ops.map(|op| op.kind.clone()).collect::<Vec<_>>()
        };
        assert_eq!(kinds(&next), kinds(&app));
        assert_eq!(next.ui.opt.stack.export, app.ui.opt.stack.export);
        assert!(next.ui.opt.stack.overrides.is_empty());
        assert_eq!(app.ui.opt.stack.overrides.len(), 1, "this session's stay");
    }

    /// An operation this version no longer has goes, the rest is there, and it is said
    /// once, since the file gives way to the list as it is now.
    #[test]
    fn a_stack_with_an_operation_that_was_removed_keeps_the_rest() {
        let scene = TestScene::new("opt_stack_shortened");
        let path = scene.file("opt-stack.json");
        let kept = r#"{ "version": 1, "stack": { "ops": [
            { "id": 1, "enabled": true, "kind": { "Shrinkwrap": { "resolution": 64 } } },
            { "id": 2, "enabled": true, "kind": "VertexFetch" }
        ] } }"#;
        std::fs::write(&path, kept).expect("written");
        let mut app = started(path.clone());
        let ops = app.ui.opt.stack.ops.iter();
        let kinds: Vec<_> = ops.map(|op| op.kind.clone()).collect();
        assert_eq!(kinds, [OpKind::VertexFetch]);

        app.keep_opt_stack();
        let kept = std::fs::read_to_string(&path).expect("still there");
        assert!(kept.contains("VertexFetch") && !kept.contains("Shrinkwrap"));
    }

    /// A file that is not a stack gives way to the one in use, so it is
    /// complained about once.
    #[test]
    fn a_damaged_stack_is_replaced_by_an_empty_one() {
        let scene = TestScene::new("opt_stack_damaged");
        let path = scene.file("opt-stack.json");
        std::fs::write(&path, "{ not json").expect("written");
        let mut app = started(path.clone());
        assert!(app.ui.opt.stack.ops.is_empty());
        app.keep_opt_stack();
        let kept = std::fs::read_to_string(&path).expect("still there");
        assert_ne!(kept, "{ not json");
    }
}
