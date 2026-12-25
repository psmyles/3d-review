//! The audit profile on disk: the one used last, kept for the next launch, and
//! the Save / Load profile dialogs.

use std::path::Path;
use std::sync::Arc;

use review_audit::AuditProfile;
use review_audit::profile::envelope;
use review_ui::SavedFile;

use crate::App;
use crate::dialog::Dialog;
use crate::keys;
use crate::last_used::LastUsed;

/// The profile used last, in the config directory.
const LAST_PROFILE_FILE: &str = "audit-profile.json";

/// The profile name a file stands for: its name without the extension.
fn profile_name_from(path: &Path) -> Option<String> {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().trim().to_owned())
        .filter(|name| !name.is_empty())
}

impl App {
    /// Start the session with the profile the last one ended with.
    pub(crate) fn restore_last_profile(&mut self) {
        let revision = self.ui.aud.profile_revision;
        self.start_with_profile(LastUsed::new(LAST_PROFILE_FILE, revision));
    }

    /// Start with the profile in `kept`, or with the default when there is none
    /// this build can read.
    fn start_with_profile(&mut self, mut kept: LastUsed) {
        match kept.read().map(|json| envelope::from_json(&json)) {
            None => {}
            Some(Ok(profile)) => {
                self.ui.aud.set_profile(Arc::new(profile));
                kept.holds(self.ui.aud.profile_revision);
            }
            Some(Err(error)) => {
                log::warn!("saved audit profile rejected: {error}");
                self.notifications
                    .warning(keys::app_audit::saved_profile_reset(
                        review_labels::audit::explain_audit_error(&error),
                    ));
                kept.outdated();
            }
        }
        self.audit.last_used = kept;
    }

    /// Write the profile for the next launch, if it was edited since it last was.
    pub(crate) fn keep_audit_profile(&mut self) {
        let profile = &self.ui.aud.profile;
        self.audit
            .last_used
            .keep(self.ui.aud.profile_revision, || envelope::to_json(profile));
    }

    /// Ask where to save the profile. It travels with the request, so the
    /// profile written is the one the user was looking at.
    ///
    /// With `copy_command`, the `review3d-cli` command that checks the model
    /// against it is on the clipboard once it is saved.
    pub(crate) fn save_audit_profile(&mut self, copy_command: bool) {
        self.ask(Dialog::SaveAuditProfile {
            profile: Arc::clone(&self.ui.aud.profile),
            copy_command,
        });
    }

    pub(super) fn load_audit_profile(&mut self) {
        self.ask(Dialog::LoadAuditProfile);
    }

    /// Write `profile` to the chosen path, named after the file — the save is
    /// where a profile is named, as an Opt preset is by its file alone. The
    /// profile on screen takes the name too unless it has been edited since the
    /// request: then it is no longer the profile that file holds. Returns whether
    /// it was written.
    pub(crate) fn write_audit_profile(&mut self, path: &Path, profile: &AuditProfile) -> bool {
        let mut named = profile.clone();
        named.name = profile_name_from(path).unwrap_or_default();
        let json = match envelope::to_json(&named) {
            Ok(json) => json,
            Err(error) => {
                self.notifications
                    .error(keys::app_audit::profile_unreadable(
                        review_labels::audit::explain_audit_error(&error),
                    ));
                return false;
            }
        };
        match review_optimize::write_bytes_replacing(path, &json) {
            Ok(()) => {
                let live = &self.ui.aud.profile;
                if live.base == named.base && live.rules == named.rules && live.name != named.name {
                    self.ui.aud.rename_profile(named.name.clone());
                    // A new name checks nothing again, so it bumps no revision.
                    self.audit.last_used.outdated();
                    self.keep_audit_profile();
                    self.redraw.requested = true;
                }
                self.ui.aud.saved = Some(SavedFile::new(path.to_owned(), Arc::new(named)));
                self.notifications.success(keys::app_audit::profile_saved(
                    crate::loading::file_label(path),
                ));
                true
            }
            Err(error) => {
                log::error!("audit profile save failed {}: {error}", path.display());
                self.notifications
                    .error(keys::app_notifications::couldnt_save(
                        crate::loading::file_label(path),
                    ));
                false
            }
        }
    }

    /// Apply a chosen profile file.
    pub(crate) fn read_audit_profile(&mut self, path: &Path) {
        let json = match std::fs::read_to_string(path) {
            Ok(json) => json,
            Err(error) => {
                log::error!("audit profile read failed {}: {error}", path.display());
                self.notifications
                    .error(keys::app_notifications::couldnt_read(
                        crate::loading::file_label(path),
                    ));
                return;
            }
        };
        match envelope::from_json(&json) {
            Ok(mut profile) => {
                // A file saved before the name came from the file name may
                // carry none; its file name is what the user called it.
                if profile.name.trim().is_empty() {
                    profile.name = profile_name_from(path).unwrap_or_default();
                }
                let profile = Arc::new(profile);
                self.ui.aud.saved = Some(SavedFile::new(path.to_owned(), Arc::clone(&profile)));
                self.ui.aud.set_profile(profile);
                self.redraw.requested = true;
                self.notifications.success(keys::app_audit::profile_loaded(
                    crate::loading::file_label(path),
                ));
            }
            Err(error) => {
                self.notifications
                    .error(keys::app_audit::profile_unreadable(
                        review_labels::audit::explain_audit_error(&error),
                    ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use review_audit::{AuditProfile, Engine};

    use super::profile_name_from;
    use crate::App;
    use crate::last_used::LastUsed;
    use crate::test_scene::TestScene;

    /// A viewer started where the last session kept its profile at `path`.
    fn started(path: PathBuf) -> App {
        let mut app = App::default();
        app.start_with_profile(LastUsed::at(path, 0));
        app
    }

    /// The profile used last is the one the next launch starts with: edits nobody
    /// saved, and the name it was given by saving it. A drag is written once, when
    /// it ends.
    #[test]
    fn the_profile_used_last_is_there_at_the_next_launch() {
        let scene = TestScene::new("audit_profile_kept");
        let path = scene.file("audit-profile.json");
        let mut app = started(path.clone());
        app.drag_in_progress = true;
        app.ui
            .aud
            .set_profile(AuditProfile::builtin(Engine::Unreal).into());
        app.sync_audit();
        assert!(!path.exists(), "the drag goes on");
        app.drag_in_progress = false;
        app.sync_audit();
        assert_eq!(started(path.clone()).ui.aud.profile, app.ui.aud.profile);

        let profile = app.ui.aud.profile.clone();
        app.write_audit_profile(&scene.file("Studio.json"), &profile);
        assert_eq!(started(path).ui.aud.profile.name, "Studio");
    }

    /// A saved profile is named after its file, without the extension.
    #[test]
    fn a_profile_is_named_after_its_file() {
        let name = |path: &str| profile_name_from(&PathBuf::from(path));
        assert_eq!(
            name("/teams/Studio props.json").as_deref(),
            Some("Studio props")
        );
        assert_eq!(name("/teams/hero.v2.json").as_deref(), Some("hero.v2"));
        assert_eq!(name("/"), None);
    }

    /// A file that is not a profile is not half applied, and gives way to the
    /// profile in use, so it is complained about once.
    #[test]
    fn a_damaged_profile_is_replaced_by_the_default() {
        let scene = TestScene::new("audit_profile_damaged");
        let path = scene.file("audit-profile.json");
        std::fs::write(&path, "{ not json").expect("written");
        let mut app = started(path.clone());
        assert_eq!(app.ui.aud.profile, App::default().ui.aud.profile);
        app.keep_audit_profile();
        let kept = std::fs::read_to_string(&path).expect("still there");
        assert_ne!(kept, "{ not json");
    }
}
