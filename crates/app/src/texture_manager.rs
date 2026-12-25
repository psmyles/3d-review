//! The scene texture pool + disk-auto-reload subsystem (an `impl App` block).
//!
//! Owns the import → decode → cache → pool → assign flow and the file-watcher
//! that re-decodes a pooled texture when its source changes on disk. The state
//! lives in [`TextureSubsystem`] (`App::textures`); this module holds its logic.
//! Every decode runs on one of a fixed set of worker threads ([`DecodeWorkers`]) and posts its
//! result back through the winit event loop ([`UserEvent`]) so all renderer mutation + redraw
//! stays on the main thread in `app` (invariant 6). One decode per path is in flight at a
//! time — a second request folds into the running one ([`TextureSubsystem::join_decode`]) —
//! and each goes by the card it opened, so a result nobody waits for any more, because
//! its card was cancelled or another model was opened, is dropped when it lands.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, mpsc};

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use review_render::{ChannelSelect, DecodedImage, TextureSlot, decode_image, suggested_channel};
use review_ui::{ActivityId, NoticeKind, TexturePoolEntry, TextureSlotRef};
use winit::event_loop::EventLoopProxy;

use crate::dialog::Dialog;
use crate::events::UserEvent;
use crate::keys;
use crate::loading::file_label;
use crate::{App, prof};

/// A finished background texture decode, posted back to the event loop.
#[derive(Debug, Clone)]
pub(crate) struct TextureDecode {
    path: PathBuf,
    /// Decoded pixels, or a human-readable error (shown as an error toast).
    result: Result<DecodedImage, String>,
    /// The progress card the request opened, closed when this lands.
    activity: ActivityId,
}

/// A texture to decode, and what for.
#[derive(Debug, Clone)]
enum TextureDecodeRequest {
    /// The user imported `path` into the scene texture pool; on completion it
    /// joins the pool (and the disk watcher) so material properties can bind it.
    Import { path: PathBuf },
    /// A watched file changed on disk; re-upload every binding using `path`.
    Reload { path: PathBuf },
}

impl TextureDecodeRequest {
    /// The source path this decode reads.
    fn path(&self) -> &Path {
        match self {
            TextureDecodeRequest::Import { path } | TextureDecodeRequest::Reload { path } => path,
        }
    }
}

/// A decode on a worker.
#[derive(Debug)]
struct Decoding {
    /// The card it opened, which is what its result goes by. A decode is one call and
    /// cannot stop part way, so one that is cancelled is only forgotten: it runs out,
    /// and what it read finds no entry with its card.
    activity: ActivityId,
    /// The file changed again after the worker started reading it, so one more
    /// decode is owed.
    dirty: bool,
    /// An import asked for this file: whatever the decode was started for, its
    /// result joins the pool. A reload that lands without pooling would lose an
    /// import folded into it without a word.
    pool: bool,
}

impl App {
    /// Bring the UI's list of pooled textures in line with the pool. The one
    /// being looked at is an index into it, so it follows its file when textures
    /// before it come or go.
    pub(crate) fn refresh_texture_pool(&mut self) {
        let selected = &mut self.ui.texture_view.selected;
        let shown = self.ui.texture_pool.get(*selected).map(|entry| &entry.path);
        if let Some(at) = shown.and_then(|path| self.textures.pool.iter().position(|p| p == path)) {
            *selected = at;
        }
        self.ui.texture_pool = self
            .textures
            .pool
            .iter()
            .filter_map(|path| {
                self.textures.cache.get(path).map(|image| TexturePoolEntry {
                    path: path.clone(),
                    image: Arc::clone(image),
                    // On-disk size for the Tex viewport's stats panel; 0 (shown as
                    // "—") when the file can't be stat'd.
                    file_size: std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0),
                })
            })
            .collect();
    }

    /// Ask for images to add to the scene texture pool. The multi-select picker
    /// runs on a worker thread (`dialog.rs`); each chosen file reaches
    /// [`Self::import_texture_path`] when the answer comes back.
    pub(crate) fn import_textures(&mut self) {
        self.ask(Dialog::ImportTextures);
    }

    /// Import `path` into the scene texture pool. An already-decoded file (cache
    /// hit, or a drop of one already pooled) joins immediately; otherwise the
    /// decode runs on a background thread (so a slow PSD / large image can't freeze
    /// the event loop) and a "Decoding…" toast shows until it lands back via
    /// [`UserEvent::TextureDecoded`].
    pub(crate) fn import_texture_path(&mut self, path: PathBuf) {
        if self.textures.pool.contains(&path) {
            return;
        }
        // Already decoded (a prior import that was removed, say): pool on the spot.
        if self.textures.cache.contains_key(&path) {
            self.textures.pool.push(path.clone());
            self.textures.revision = self.textures.revision.wrapping_add(1);
            self.watch_texture(&path);
            self.refresh_texture_pool();
            self.redraw.requested = true;
            return;
        }
        let request = TextureDecodeRequest::Import { path };
        if self.textures.join_decode(&request) {
            return;
        }
        let activity = self
            .notifications
            .begin_activity(keys::app_notifications::decoding(file_label(
                request.path(),
            )));
        self.redraw.requested = true;
        self.spawn_decode(request, activity);
    }

    /// Bind an already-pooled texture to a material slot, auto-detecting the
    /// channel routing from its filename. The image is in the pool (decoded), so
    /// this applies immediately.
    pub(crate) fn assign_pooled_texture(&mut self, slot_ref: TextureSlotRef, path: PathBuf) {
        let Some(slot) = TextureSlot::from_index(slot_ref.slot) else {
            return;
        };
        let Some(image) = self.textures.cache.get(&path).cloned() else {
            log::warn!("assign of a texture not in the pool: {}", path.display());
            return;
        };
        let channel = suggested_channel(&path, slot);
        self.apply_assigned_texture(slot_ref, &path, image, channel);
    }

    /// Remove a texture from the pool and unbind every material slot that
    /// referenced it (reverting those slots to their neutral fallback).
    pub(crate) fn remove_texture(&mut self, path: &Path) {
        if let Some(renderer) = self.renderer.as_mut() {
            // `material_snapshot` is an owned copy, so iterating it while mutating
            // the renderer's slots below is fine.
            let snapshot = renderer.material_snapshot();
            for (material_index, material) in snapshot.iter().enumerate() {
                for slot in TextureSlot::ALL {
                    let references = material.state.textures[slot.index()]
                        .as_ref()
                        .is_some_and(|binding| binding.path == path);
                    if references {
                        renderer.clear_texture_slot(material_index, slot);
                    }
                }
            }
        }
        self.textures.pool.retain(|pooled| pooled != path);
        self.textures.cache.remove(path);
        self.textures.revision = self.textures.revision.wrapping_add(1);
        self.refresh_materials();
        self.refresh_texture_pool();
    }

    /// Apply an already-decoded image to a material slot: upload it, register the
    /// file for disk-auto-reload, and refresh the UI. Used by both the cache-hit
    /// path and the background-decode completion.
    pub(crate) fn apply_assigned_texture(
        &mut self,
        slot_ref: TextureSlotRef,
        path: &Path,
        image: Arc<DecodedImage>,
        channel: ChannelSelect,
    ) {
        let Some(slot) = TextureSlot::from_index(slot_ref.slot) else {
            return;
        };
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.set_texture_slot(slot_ref.material, slot, path.to_path_buf(), image, channel);
        }
        self.watch_texture(path);
        self.refresh_materials();
        self.redraw.requested = true;
    }

    /// Hand `request`'s source image to a decode worker, which posts the result back to
    /// the event loop. Decoding (especially a large PSD composite or a 4K image) can
    /// take a while, so it must never run on the main thread.
    ///
    /// Without an event loop to post back through (a test), it is decoded in place.
    fn spawn_decode(&mut self, request: TextureDecodeRequest, activity: ActivityId) {
        self.textures.start_decode(&request, activity);
        let path = request.path().to_path_buf();
        let failed_path = path.clone();
        // A reload is uploaded as its last decode was, so the chains that decode was uploaded
        // with are built on the worker, not on the render thread in the frame that re-uploads it.
        let uploads = match &request {
            TextureDecodeRequest::Reload { path } => self
                .textures
                .cache
                .get(path)
                .map(|image| image.prepared_uploads())
                .unwrap_or_default(),
            TextureDecodeRequest::Import { .. } => Vec::new(),
        };
        let decode = move || {
            // Time the decode in Tracy (a no-op unless `--tracy`).
            let result = {
                let _z = prof::zone!("Decode Image");
                decode_image(&path)
            };
            let result = result.inspect(|image| {
                let _z = prof::zone!("Build Mips");
                image.prepare_mips(uploads);
            });
            TextureDecode {
                path,
                result,
                activity,
            }
        };
        let Some(proxy) = self.textures.proxy.clone() else {
            self.handle_texture_decoded(decode());
            return;
        };
        let submitted = self.textures.workers.submit(Box::new(move || {
            // A send failure only means the event loop has exited; nothing to do.
            let _ = proxy.send_event(UserEvent::TextureDecoded(decode()));
        }));
        if let Err(error) = submitted {
            // No worker, so this decode will never land: forget it, close its
            // card, and say so.
            log::error!("could not start a texture decode thread: {error}");
            self.textures.cancel_decode(activity);
            self.notifications.end_activity(activity);
            self.notifications
                .error(keys::app_notifications::texture_failed(file_label(
                    &failed_path,
                )));
        }
    }

    /// A decoding or reloading card's Cancel. Whether `activity` was one.
    pub(crate) fn cancel_texture_decode(&mut self, activity: ActivityId) -> bool {
        let cancelled = self.textures.cancel_decode(activity);
        if cancelled {
            log::info!("texture decode cancelled");
        }
        cancelled
    }

    /// Apply a finished background decode on the main thread: cache + upload the
    /// pixels and update the slot/binding, or report the failure. Always clears the
    /// activity toast it was paired with (in `import_texture_path` / `reload_texture_file`).
    pub(crate) fn handle_texture_decoded(&mut self, decode: TextureDecode) {
        // Balanced first and unconditionally: the activity is paired with the
        // *request*, so a result nobody waits for any more still has to close
        // the card its request opened.
        let TextureDecode {
            path,
            result,
            activity,
        } = decode;
        self.notifications.end_activity(activity);
        let name = file_label(&path);

        let Some(decoding) = self.textures.finish_decode(&path, activity) else {
            log::debug!("texture decode no longer wanted: {}", path.display());
            return;
        };
        if decoding.dirty {
            // The file was written again while this decode was reading it, so
            // what just landed is already out of date. One more, which also
            // rescues the common case of an editor's first event arriving
            // mid-save: that read fails or reads a fragment, and this is the
            // read of the finished file.
            let activity = self
                .notifications
                .begin_activity(keys::app_notifications::reloading(name.clone()));
            self.spawn_decode(
                TextureDecodeRequest::Reload { path: path.clone() },
                activity,
            );
        }

        match result {
            Ok(image) => {
                let image = Arc::new(image);
                // Whatever it was read for, this is what the file holds now, and
                // that is not an edit: older pixels of it are kept nowhere, not in
                // the undo history either.
                let bound = self.show_texture_file(&path, &image);
                if decoding.pool {
                    // An import — or one folded into a reload of the same file
                    // while it ran, which this result answers just the same. The
                    // file joining the pool is the user's doing, and a step.
                    if !self.textures.pool.contains(&path) {
                        self.textures.pool.push(path.clone());
                        self.textures.cache.insert(path.clone(), image);
                        self.textures.revision = self.textures.revision.wrapping_add(1);
                    }
                    self.watch_texture(&path);
                    self.refresh_texture_pool();
                    self.redraw.requested = true;
                    self.notifications
                        .success(keys::app_notifications::texture_loaded(name.clone()));
                } else {
                    // Refresh the pool regardless so the thumbnail and the Tex
                    // viewport pick up the re-decoded image even if the file
                    // isn't bound to a slot.
                    let pooled = self.textures.pool.contains(&path);
                    self.refresh_texture_pool();
                    if bound || pooled {
                        self.redraw.requested = true;
                        self.notifications
                            .info(keys::app_notifications::texture_reloaded(name.clone()));
                    }
                }
            }
            Err(error) => {
                log::error!("texture decode failed {}: {error}", path.display());
                self.notifications
                    .error(keys::app_notifications::texture_failed(name.clone()));
            }
        }
        if let Some(window) = self.window.as_ref() {
            window.request_redraw();
        }
    }

    /// Register a texture file's parent directory with the disk watcher.
    pub(crate) fn watch_texture(&mut self, path: &Path) {
        if self.textures.embedded.contains(path) {
            return;
        }
        self.watch_file(path);
    }

    /// Register a file's parent directory with the disk watcher (created
    /// lazily) — a texture's, or the model's own. Watching the directory — not
    /// the file — tolerates editors that save via an atomic rename. Each
    /// directory is watched at most once.
    pub(crate) fn watch_file(&mut self, path: &Path) {
        let Some(dir) = path.parent().map(Path::to_path_buf) else {
            return;
        };
        if self.textures.watched_dirs.contains(&dir) || self.textures.watcher_unavailable {
            return;
        }
        if self.textures.watcher.is_none() {
            let Some(proxy) = self.textures.proxy.clone() else {
                return;
            };
            let handler = move |result: notify::Result<Event>| {
                match result {
                    Ok(event) => {
                        // Only content writes / creates matter (a save is one or both).
                        if matches!(event.kind, EventKind::Modify(_) | EventKind::Create(_)) {
                            for changed in event.paths {
                                let _ = proxy.send_event(UserEvent::FileChanged(changed));
                            }
                        }
                    }
                    // A backend error stops reload events for its watch; leave a
                    // trace instead of dropping it without a word.
                    Err(error) => log::warn!("file watcher error: {error}"),
                }
            };
            match RecommendedWatcher::new(handler, notify::Config::default()) {
                Ok(watcher) => self.textures.watcher = Some(watcher),
                Err(error) => {
                    log::warn!("failed to create file watcher: {error}");
                    self.textures.watcher_unavailable = true;
                    self.notifications.report(
                        NoticeKind::Warning,
                        review_localization::tr(keys::app_notifications::WATCHER_UNAVAILABLE)
                            .into_owned(),
                        vec![
                            review_localization::tr(
                                keys::app_notifications::WATCHER_UNAVAILABLE_DESCRIPTION,
                            )
                            .into_owned(),
                        ],
                    );
                    return;
                }
            }
        }
        if let Some(watcher) = self.textures.watcher.as_mut() {
            match watcher.watch(&dir, RecursiveMode::NonRecursive) {
                Ok(()) => {
                    self.textures.watched_dirs.insert(dir);
                }
                Err(error) => {
                    log::warn!("failed to watch directory {}: {error}", dir.display());
                    self.notifications
                        .warning(keys::app_notifications::watch_failed(file_label(&dir)));
                    // Record the attempt so a failing directory isn't retried
                    // (and re-announced) on every texture it contains.
                    self.textures.watched_dirs.insert(dir);
                }
            }
        }
    }

    /// Re-decode + re-upload a texture that changed on disk (the watcher event).
    /// Matches the event path against every texture the scene holds - the ones
    /// bound to a material slot, the ones only imported into the pool, which the
    /// Tex viewport shows just the same, and the ones only an undo step still has,
    /// which Undo would bring back as they were - canonicalizing to tolerate
    /// path-form differences. Decodes off-thread (like an assign) so a slow
    /// re-decode of an edited PSD never freezes the loop; the reload is applied in
    /// `handle_texture_decoded`.
    pub(crate) fn reload_texture_file(&mut self, changed: &Path) {
        let Some(renderer) = self.renderer.as_ref() else {
            return;
        };
        let Some(held) = renderer
            .texture_paths()
            .into_iter()
            .chain(self.textures.pool.iter().cloned())
            .chain(self.undo.texture_paths().into_iter().cloned())
            .find(|held| crate::paths::same_file(held, changed))
        else {
            return;
        };
        let request = TextureDecodeRequest::Reload { path: held };
        if self.textures.join_decode(&request) {
            return;
        }
        let activity = self
            .notifications
            .begin_activity(keys::app_notifications::reloading(file_label(
                request.path(),
            )));
        self.spawn_decode(request, activity);
    }

    /// Drop all texture-watching + decode state (another model opened, or none):
    /// its materials carry no textures, so old watches / cached images no longer
    /// apply.
    pub(crate) fn reset_texture_state(&mut self) {
        self.textures.cache.clear();
        self.textures.pool.clear();
        self.textures.revision = self.textures.revision.wrapping_add(1);
        // Anything still on a decode worker was started for the scene being
        // replaced. Forgotten, its result is dropped when it lands, and the new
        // scene can ask for the same files without being folded into it.
        self.textures.decoding.clear();
        self.ui.texture_pool = Vec::new();
        self.ui.uv_texture = None;
        self.textures.watched_dirs.clear();
        self.textures.embedded.clear();
        // Dropping the watcher unregisters every directory.
        self.textures.watcher = None;
    }
}

/// The scene texture pool + decode cache + disk-auto-reload subsystem's state,
/// grouped out of [`App`]; the logic lives in `texture_manager.rs`.
#[derive(Default)]
pub(crate) struct TextureSubsystem {
    /// Proxy used by the texture file-watcher thread to post reload events to the
    /// event loop (set in `main` before the loop runs).
    pub(crate) proxy: Option<EventLoopProxy<UserEvent>>,
    /// The disk-auto-reload watcher, created lazily when the first texture is
    /// imported or assigned. Dropping it stops watching (done when another model
    /// is opened, or none).
    pub(crate) watcher: Option<RecommendedWatcher>,
    /// The platform refused a watcher. Remembered for the session, so the
    /// failure is reported once rather than once per texture - a restore after
    /// an undo re-watches every pooled texture in a row.
    pub(crate) watcher_unavailable: bool,
    /// Directories the watcher is registered on (the parents of pooled textures),
    /// so each directory is watched at most once.
    pub(crate) watched_dirs: HashSet<PathBuf>,
    /// Pooled textures whose pixels the model file embeds (`imported_textures.rs`):
    /// their key names no file, so they are never watched. Cleared with the pool.
    pub(crate) embedded: HashSet<PathBuf>,
    /// Decoded-image cache keyed by source path, so a packed map assigned to
    /// several slots / materials decodes once. Cleared for another model.
    pub(crate) cache: HashMap<PathBuf, Arc<DecodedImage>>,
    /// The scene-wide texture pool: imported source paths in insertion order. The
    /// decoded pixels live in [`Self::cache`]; this is just the ordered set the
    /// Inspector's Texture files list + property dropdowns draw from (mirrored
    /// into `UiState::texture_pool` by `App::refresh_texture_pool`). Cleared for
    /// another model.
    pub(crate) pool: Vec<PathBuf>,
    /// Monotonic change tag for the pool + cache, bumped when a file joins or
    /// leaves them. Lets `App::capture_edit_state` detect pool changes (and share
    /// the pool snapshot `Arc` when unchanged) as cheaply as the renderer's
    /// `material_revision` does for the material table. A file read again leaves it
    /// alone, being no edit ([`App::show_texture_file`]).
    pub(crate) revision: u64,
    /// The decodes something still waits for, one per path: an editor's save emits
    /// several change events, and a large PSD takes long enough that every one of
    /// them used to start its own full decode. Cleared for another model, so a slow
    /// PSD that lands after it was opened does not join the new model's pool.
    decoding: HashMap<PathBuf, Decoding>,
    /// The model's own textures being found and decoded
    /// (`imported_textures.rs`): the card they opened, and the counter their
    /// worker's token reads. The card's Cancel moves it, and a new model takes
    /// the job out, so what lands for the model before it is known by its card.
    pub(crate) imported_job: Option<(ActivityId, Arc<AtomicU64>)>,
    /// The threads the decodes run on, started with the first one.
    workers: DecodeWorkers,
}

/// One decode, as a worker runs it.
type DecodeJob = Box<dyn FnOnce() + Send>;

/// The texture decodes' worker threads: a fixed set of
/// [`review_render::decode_workers`] (half the cores), fed from one queue, in place of a
/// thread per texture (fire-decode plan, FD8). Twenty textures imported at once queue for
/// them rather than start twenty decodes, each holding its file and pixels at once.
/// fire-decode's process-wide thread budget divides the cores between the decodes that do
/// run. Started with the first decode; the threads end when the queue is dropped with the
/// subsystem.
#[derive(Default)]
pub(crate) struct DecodeWorkers {
    queue: Option<mpsc::Sender<DecodeJob>>,
}

impl DecodeWorkers {
    /// Queue `job` for the next free worker, starting the workers if this is the first.
    fn submit(&mut self, job: DecodeJob) -> Result<(), String> {
        if self.queue.is_none() {
            self.queue = Some(Self::start().map_err(|error| error.to_string())?);
        }
        match &self.queue {
            Some(queue) => queue
                .send(job)
                .map_err(|_| "the decode workers have stopped".to_owned()),
            None => Err("the decode workers did not start".to_owned()),
        }
    }

    fn start() -> std::io::Result<mpsc::Sender<DecodeJob>> {
        let (queue, jobs) = mpsc::channel::<DecodeJob>();
        let jobs = Arc::new(Mutex::new(jobs));
        for _ in 0..review_render::decode_workers() {
            let jobs = Arc::clone(&jobs);
            std::thread::Builder::new()
                .name("texture-decode".into())
                .spawn(move || {
                    // Name the decode thread in Tracy (a no-op unless `--tracy`).
                    prof::thread_name("texture-decode");
                    loop {
                        // One worker waits on the queue at a time; the lock is released
                        // before the job runs.
                        let job = match jobs.lock() {
                            Ok(jobs) => jobs.recv(),
                            Err(_) => return,
                        };
                        match job {
                            Ok(job) => job(),
                            Err(_) => return, // the queue was dropped
                        }
                    }
                })?;
        }
        Ok(queue)
    }
}

impl TextureSubsystem {
    /// The subsystem as `main` builds it: everything default except the proxy
    /// its workers post results back through.
    pub(crate) fn with_proxy(proxy: EventLoopProxy<UserEvent>) -> Self {
        Self {
            proxy: Some(proxy),
            ..Self::default()
        }
    }

    /// Fold `request` into the decode already reading its file. Whether there was
    /// one: without it, the request needs a decode of its own.
    ///
    /// This *is* the debounce, exactly as the Opt workspace's in-flight
    /// coalescing is (`crate::opt`): no timer, and no guess at how long an editor
    /// takes to finish writing.
    fn join_decode(&mut self, request: &TextureDecodeRequest) -> bool {
        let Some(running) = self.decoding.get_mut(request.path()) else {
            return false;
        };
        match request {
            // Answered by whatever the running decode produces, so long as the
            // result is pooled when it lands.
            TextureDecodeRequest::Import { .. } => running.pool = true,
            // The bytes it is reading are already out of date.
            TextureDecodeRequest::Reload { .. } => running.dirty = true,
        }
        true
    }

    /// `request` is on its way to a worker, under the card `activity`.
    fn start_decode(&mut self, request: &TextureDecodeRequest, activity: ActivityId) {
        self.decoding.insert(
            request.path().to_path_buf(),
            Decoding {
                activity,
                dirty: false,
                pool: matches!(request, TextureDecodeRequest::Import { .. }),
            },
        );
    }

    /// The decode of `path` under the card `activity` has landed: what it still owes,
    /// or `None` when nothing waits for it any more. Another decode of the file, one
    /// asked for since, is left to land in its own time.
    fn finish_decode(&mut self, path: &Path, activity: ActivityId) -> Option<Decoding> {
        if self.decoding.get(path)?.activity != activity {
            return None;
        }
        self.decoding.remove(path)
    }

    /// Stop waiting for the decode under the card `activity`. Whether there was one.
    fn cancel_decode(&mut self, activity: ActivityId) -> bool {
        let before = self.decoding.len();
        self.decoding
            .retain(|_, decoding| decoding.activity != activity);
        self.decoding.len() < before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_scene::{TestScene, viewer};

    fn reload(path: &str) -> TextureDecodeRequest {
        TextureDecodeRequest::Reload {
            path: PathBuf::from(path),
        }
    }

    fn import(path: &str) -> TextureDecodeRequest {
        TextureDecodeRequest::Import {
            path: PathBuf::from(path),
        }
    }

    /// `count` cards, as the decodes of a test open them.
    fn cards<const COUNT: usize>() -> [ActivityId; COUNT] {
        let mut notifications = review_ui::Notifications::default();
        std::array::from_fn(|_| notifications.begin_activity(""))
    }

    #[test]
    fn a_burst_of_change_events_starts_one_decode() {
        let mut textures = TextureSubsystem::default();
        let [card] = cards();
        // What one editor save looks like from the watcher: several modify
        // events for the same file.
        assert!(!textures.join_decode(&reload("a.psd")));
        textures.start_decode(&reload("a.psd"), card);
        assert!(textures.join_decode(&reload("a.psd")));
        assert!(textures.join_decode(&reload("a.psd")));

        // One more decode is owed, since the later writes landed after the
        // running one started reading.
        let landed = textures.finish_decode(Path::new("a.psd"), card).unwrap();
        assert!(landed.dirty && !landed.pool);
        assert!(
            !textures.join_decode(&reload("a.psd")),
            "the path is free again"
        );
    }

    #[test]
    fn a_second_import_of_one_path_does_not_mark_it_dirty() {
        let mut textures = TextureSubsystem::default();
        let [card] = cards();
        textures.start_decode(&import("a.png"), card);
        assert!(textures.join_decode(&import("a.png")));

        let landed = textures.finish_decode(Path::new("a.png"), card).unwrap();
        assert!(
            !landed.dirty,
            "the running decode already produces what the second import asked for"
        );
        assert!(landed.pool);
    }

    /// An import of a file a reload is already reading is folded into that
    /// reload, so the reload's result has to pool the file: it is the only
    /// decode the import will ever get.
    #[test]
    fn an_import_folded_into_a_reload_is_pooled_when_it_lands() {
        let mut textures = TextureSubsystem::default();
        let [card] = cards();
        textures.start_decode(&reload("a.png"), card);
        assert!(textures.join_decode(&import("a.png")));

        let landed = textures.finish_decode(Path::new("a.png"), card).unwrap();
        assert!(landed.pool && !landed.dirty);
    }

    #[test]
    fn decodes_of_different_paths_run_side_by_side() {
        let mut textures = TextureSubsystem::default();
        let [card] = cards();
        textures.start_decode(&import("a.png"), card);
        assert!(!textures.join_decode(&import("b.png")));
    }

    /// The user changed their mind twice: the import they cancelled is still being
    /// read when they ask for the file again, and it is the second one they wait for.
    #[test]
    fn a_texture_can_be_imported_again_while_its_cancelled_decode_runs_out() {
        let scene = TestScene::new("import_again");
        let rust = scene.paint_texture("Rust.png", [200, 80, 20, 255]);
        let mut app = viewer();
        let first = app.notifications.begin_activity("");
        let request = TextureDecodeRequest::Import { path: rust.clone() };
        app.textures.start_decode(&request, first);

        assert!(app.cancel_texture_decode(first));
        assert!(!app.cancel_texture_decode(first), "it is gone");
        app.import_texture_path(rust.clone());
        assert!(app.textures.pool.contains(&rust));

        app.remove_texture(&rust);
        app.handle_texture_decoded(TextureDecode {
            path: rust.clone(),
            result: decode_image(&rust),
            activity: first,
        });
        assert!(app.textures.pool.is_empty(), "the cancelled one is dropped");
    }

    /// The user opens another model while the decode is running, and that one asks
    /// for the same file before the old decode lands.
    #[test]
    fn a_decode_for_the_last_model_neither_lands_nor_retires_the_new_ones() {
        let mut app = viewer();
        let [old, new] = cards();
        app.textures.start_decode(&import("a.png"), old);
        app.reset_texture_state();
        assert!(!app.textures.join_decode(&reload("a.png")));
        app.textures.start_decode(&reload("a.png"), new);

        assert!(
            app.textures
                .finish_decode(Path::new("a.png"), old)
                .is_none()
        );
        assert!(
            app.textures.join_decode(&reload("a.png")),
            "the new model's decode is still running and must stay tracked"
        );
    }
}
