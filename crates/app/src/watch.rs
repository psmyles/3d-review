//! Watching the files on screen, the textures and the model itself, for changes
//! made elsewhere (an `impl App` block).
//!
//! The system watches folders, so a change to any file in one is reported: a bake
//! writing a thousand maps beside the one on screen is a thousand of them. Each is
//! looked up here, on the watcher's own thread, and only a change to a file the
//! viewer holds reaches the event loop - by the path the viewer holds it under, so
//! nothing there has to ask the disk which file it is.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use review_ui::NoticeKind;
use winit::event_loop::EventLoopProxy;

use crate::events::UserEvent;
use crate::loading::file_label;
use crate::{App, keys};

/// The files watched, and the watcher.
#[derive(Default)]
pub(crate) struct FileWatch {
    files: WatchedFiles,
    /// Started with the first file. Dropping it stops the watching.
    watcher: Option<RecommendedWatcher>,
    /// The platform refused a watcher. Remembered for the session, so the
    /// failure is reported once rather than once per texture - a restore after
    /// an undo re-watches every pooled texture in a row.
    unavailable: bool,
    /// The folders the watcher is registered on, each once. One it refused is among
    /// them, so that is not tried (and announced) again for every texture in it.
    folders: HashSet<PathBuf>,
}

/// Why a file could not be watched.
enum WatchError {
    /// There is no watcher to be had.
    Unavailable(notify::Error),
    /// The watcher will not watch this folder.
    Folder(PathBuf, notify::Error),
}

impl FileWatch {
    /// Watch `path`, reporting its changes through `proxy`. Its folder is what is
    /// watched, not the file, which tolerates editors that save via an atomic rename.
    ///
    /// Without an event loop to report to (a test) it is only noted as watched.
    fn add(
        &mut self,
        path: &Path,
        proxy: Option<EventLoopProxy<UserEvent>>,
    ) -> Result<(), WatchError> {
        self.files.add(path);
        let (Some(folder), Some(proxy)) = (path.parent(), proxy) else {
            return Ok(());
        };
        if self.unavailable || self.folders.contains(folder) {
            return Ok(());
        }
        let watcher = match &mut self.watcher {
            Some(watcher) => watcher,
            none => {
                let files = self.files.clone();
                let watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
                    match event {
                        Ok(event) => {
                            for held in files.changed_by(&event) {
                                let _ = proxy.send_event(UserEvent::FileChanged(held));
                            }
                        }
                        // A backend error stops reload events for its watch; leave a
                        // trace instead of dropping it without a word.
                        Err(error) => log::warn!("file watcher error: {error}"),
                    }
                });
                match watcher {
                    Ok(watcher) => none.insert(watcher),
                    Err(error) => {
                        self.unavailable = true;
                        return Err(WatchError::Unavailable(error));
                    }
                }
            }
        };
        self.folders.insert(folder.to_path_buf());
        watcher
            .watch(folder, RecursiveMode::NonRecursive)
            .map_err(|error| WatchError::Folder(folder.to_path_buf(), error))
    }

    /// Stop watching all of them, for another model.
    pub(crate) fn clear(&mut self) {
        *self = Self {
            unavailable: self.unavailable,
            ..Self::default()
        };
    }
}

/// Every file watched, by the path the viewer holds it under, with where that is on
/// disk ([`on_disk`]). Shared with the watcher's thread.
#[derive(Clone, Default)]
struct WatchedFiles(Arc<Mutex<HashMap<PathBuf, PathBuf>>>);

impl WatchedFiles {
    fn lock(&self) -> MutexGuard<'_, HashMap<PathBuf, PathBuf>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, path: &Path) {
        let mut files = self.lock();
        if !files.contains_key(path) {
            files.insert(path.to_path_buf(), on_disk(path));
        }
    }

    /// The watched files `event` says were written, as the viewer holds them.
    fn changed_by(&self, event: &Event) -> Vec<PathBuf> {
        // Only content writes / creates matter (a save is one or both).
        if !matches!(event.kind, EventKind::Modify(_) | EventKind::Create(_)) {
            return Vec::new();
        }
        let changed: Vec<PathBuf> = event.paths.iter().map(|path| on_disk(path)).collect();
        let files = self.lock();
        let held = files.iter().filter(|(_, place)| changed.contains(place));
        held.map(|(path, _)| path.clone()).collect()
    }
}

/// Where `path` is on disk, the same however it was written: a relative path, a
/// `..`, a link, another case on a disk that does not tell them apart. A file that is
/// not there, as between the two halves of a save, is where its folder would have it.
fn on_disk(path: &Path) -> PathBuf {
    let folder = || path.parent()?.canonicalize().ok();
    path.canonicalize()
        .ok()
        .or_else(|| Some(folder()?.join(path.file_name()?)))
        .unwrap_or_else(|| path.to_path_buf())
}

impl App {
    /// Have `path`, a texture or the model's own file, read again when it changes on
    /// disk. The user is told once when that cannot be done.
    pub(crate) fn watch_file(&mut self, path: &Path) {
        match self.watch.add(path, self.textures.proxy.clone()) {
            Ok(()) => {}
            Err(WatchError::Unavailable(error)) => {
                log::warn!("failed to create file watcher: {error}");
                let text = |key| review_localization::tr(key).into_owned();
                self.notifications.report(
                    NoticeKind::Warning,
                    text(keys::app_notifications::WATCHER_UNAVAILABLE),
                    vec![text(
                        keys::app_notifications::WATCHER_UNAVAILABLE_DESCRIPTION,
                    )],
                );
            }
            Err(WatchError::Folder(folder, error)) => {
                log::warn!("failed to watch folder {}: {error}", folder.display());
                self.notifications
                    .warning(keys::app_notifications::watch_failed(file_label(&folder)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use notify::event::{ModifyKind, RemoveKind};

    use super::*;
    use crate::test_scene::{Paint, Part, TestScene, viewer};

    fn written(path: &Path) -> Event {
        Event::new(EventKind::Modify(ModifyKind::Any)).add_path(path.to_path_buf())
    }

    /// The disk reports a file by its own name for it, which need not be the one the
    /// user opened it by, and what comes back is the user's.
    #[test]
    fn a_change_is_reported_for_the_path_the_file_is_held_by() {
        let scene = TestScene::new("watch_held");
        let rust = scene.paint_texture("Rust.png", [200, 80, 20, 255]);
        let folder = rust.parent().expect("a folder");
        let detour = folder.join("..").join(folder.file_name().expect("a name"));
        let files = WatchedFiles::default();
        files.add(&detour.join("Rust.png"));
        assert_eq!(files.changed_by(&written(&rust)), [detour.join("Rust.png")]);

        // An editor that saves by removing the file first: gone for a moment, and
        // then the file again.
        std::fs::remove_file(&rust).expect("remove the texture");
        let removed = Event::new(EventKind::Remove(RemoveKind::Any)).add_path(rust.clone());
        assert!(files.changed_by(&removed).is_empty());
        assert_eq!(files.changed_by(&written(&rust)).len(), 1);
    }

    /// Its folder is full of other files. A change to one of those goes no further.
    #[test]
    fn a_change_to_a_file_beside_a_watched_one_is_nobodys() {
        let scene = TestScene::new("watch_beside");
        let rust = scene.paint_texture("Rust.png", [200, 80, 20, 255]);
        let bake = scene.paint_texture("Bake_0001.png", [0; 4]);
        let files = WatchedFiles::default();
        files.add(&rust);
        assert!(files.changed_by(&written(&bake)).is_empty());
    }

    /// Everything a session reads is watched: the model, and its textures as they
    /// come in. Another model starts over.
    #[test]
    fn the_files_on_screen_are_the_ones_watched() {
        let scene = TestScene::new("watch_screen");
        let wood = scene.paint_texture("Wood.png", [90, 60, 30, 255]);
        let rust = scene.paint_texture("Rust.png", [200, 80, 20, 255]);
        scene.export(
            &[Part("Body", None, "Wood")],
            &[Paint("Wood", [0.5; 3], Some("Wood.png"))],
        );
        let mut app = viewer();
        scene.open_in(&mut app);
        app.import_texture_path(rust.clone());
        for path in [scene.model(), wood.clone(), rust] {
            assert_eq!(app.watch.files.changed_by(&written(&path)), [path]);
        }

        let other = TestScene::new("watch_other");
        other.export(
            &[Part("Door", None, "Iron")],
            &[Paint("Iron", [0.5; 3], None)],
        );
        other.open_in(&mut app);
        assert!(app.watch.files.changed_by(&written(&wood)).is_empty());
        assert_eq!(
            app.watch.files.changed_by(&written(&other.model())).len(),
            1
        );
    }
}
