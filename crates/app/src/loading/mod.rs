//! The model-load funnel: everything that turns "some paths arrived from
//! somewhere" into a model in the renderer, with any animation files played on it.
//!
//! Split by concern, one file each: the parse worker ([`parse`]), the pure rules
//! deciding which file is the model and which attach to it ([`classify`]),
//! putting the result on screen ([`session`]), and the measurements made once it
//! is there ([`measure`]). This file holds the entry points and the request queue
//! between them.
//!
//! **Every way of opening a file is a request with an intent**, and lands in
//! [`App::open_files`]: File > Open, the command line and the OS file association
//! open a *new session* of the files; File > Add Animations *attaches* them to
//! the model on screen; a drop on the window and File > Open Recent are a *drop*,
//! which attaches what binds to the model and replaces it otherwise
//! (`docs/animation-sources-plan.md` has the rules). So framing, stats, texture
//! watches, undo and redraw behave identically whichever way a file arrives.
//! [`App::reset_to_start_state`] (Ctrl+N) is the same reset run with an empty
//! model. Data still flows one way: these mutate `App`'s own state and drive the
//! renderer through its public API (invariant 2).
//!
//! **A request's files are parsed together, on a worker, and decided together.**
//! Which file is the rig is a property of the whole batch, so nothing is shown
//! until every file of it is read; the parse runs off the event loop as texture
//! decodes do ([`crate::texture_manager`]), so the chrome keeps running and a
//! loading card reports what the import is doing.
//!
//! **One request is parsed at a time.** A request that arrives while another is
//! being read waits for it, and is then decided against what that one put on
//! screen — so animation files dropped while their rig is still loading attach to
//! it rather than replacing it. Opening a new session is the exception: it
//! supersedes whatever is in flight, as opening a file always has. Opening the
//! model again because its file changed is the one open nobody asked for just
//! then, so it waits for all of them ([`App::reload_if_due`]).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use review_import::ImportError;
use review_labels::import::explain_import_error;
use review_model::ModelData;
use review_render::Renderer;
use review_ui::ActivityId;

use crate::dialog::Dialog;
use crate::paths::{FileStamp, same_file};
use crate::{APP_NAME, App, keys};

mod classify;
mod measure;
mod parse;
mod session;

/// How long the model's file has to stay unchanged before it is opened again:
/// an exporter writes a file in several goes, and each raises its own change.
pub(crate) const RELOAD_SETTLE: Duration = Duration::from_millis(400);

/// The notice slot of a changed model that could not be read, so a broken file
/// saved over and over rewrites one card.
const RELOAD_FAILED_NOTICE: &str = "reload-failed";

pub(crate) use measure::{ModelMeasured, SourceExtrasReady};
use parse::ParsedFile;
pub(crate) use parse::{FilesParsed, ModelLoadProgress};

/// A second primary click counts as a double-click only within this interval…
const DOUBLE_CLICK_MAX_INTERVAL: Duration = Duration::from_millis(450);
/// …and only if the pointer stayed within this many physical pixels of the first.
const DOUBLE_CLICK_MAX_DISTANCE_PX: f32 = 6.0;

/// What the user meant by handing the viewer some files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OpenIntent {
    /// Replace whatever is open with these files (File > Open, the command line,
    /// the OS file association).
    NewSession,
    /// Attach these to the model on screen; a file that does not bind to it is
    /// not loaded (File > Add Animations).
    Attach,
    /// Attach what binds to the model on screen, and replace it otherwise (a drop
    /// on the window, File > Open Recent).
    Drop,
    /// Open the session's files again, because the model's file changed on disk
    /// (**Reload Changed Files**): a new session, as [`Self::NewSession`] is,
    /// that keeps the view where it was and what the user did to the model
    /// (`undo/carry.rs`).
    Reload,
}

/// Files to open, and what opening them means.
#[derive(Debug)]
pub(crate) struct LoadRequest {
    pub(crate) paths: Vec<PathBuf>,
    pub(crate) intent: OpenIntent,
}

/// The requests waiting their turn, and the one being parsed.
#[derive(Debug, Default)]
pub(crate) struct LoadQueue {
    /// The request whose files are being parsed, if any: its id, and what
    /// opening them means.
    parsing: Option<(u64, OpenIntent)>,
    /// The id the next request gets.
    next_id: u64,
    waiting: VecDeque<LoadRequest>,
    /// The loading card of the request being parsed, which its Cancel names.
    parse_activity: Option<ActivityId>,
    /// Every measuring job still running, by the loading card it carries, with
    /// a counter of its own its worker stops on — so a card's Cancel stops that
    /// job alone. An entry goes when its job says it is done.
    measuring: Vec<(ActivityId, Arc<AtomicU64>)>,
    /// Model files that arrived this turn of the event loop. A drop of several files
    /// on the window arrives as one event per file, and so do several files opened
    /// together from Finder, so they are gathered here and opened as the one request
    /// they are once the loop goes idle ([`App::open_gathered_files`]).
    gathered: Vec<LoadRequest>,
}

impl LoadQueue {
    /// Hold `path` until every file that came with it has arrived.
    pub(crate) fn gather(&mut self, path: PathBuf, intent: OpenIntent) {
        match self.gathered.last_mut() {
            Some(request) if request.intent == intent => request.paths.push(path),
            _ => self.gathered.push(LoadRequest {
                paths: vec![path],
                intent,
            }),
        }
    }

    /// Whether the model's changed file may be read now. Not while other files
    /// are being opened, or are waiting to be: a reload would take their place,
    /// and what was asked for would never open. Another reload it does take the
    /// place of, since that one is reading a version already gone.
    fn free_for_reload(&self) -> bool {
        self.waiting.is_empty()
            && self
                .parsing
                .is_none_or(|(_, intent)| intent == OpenIntent::Reload)
    }
}

/// Whether `path`'s extension is one the texture pool accepts (case-insensitive).
fn is_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(review_render::is_texture_extension)
}

impl App {
    /// A file dropped on the window. An image joins the scene texture pool at once
    /// (the Inspector's "drop to add"); anything else is held until every file of
    /// the drop has arrived, then opened with them.
    pub(crate) fn handle_dropped_file(&mut self, path: PathBuf) {
        if is_image_path(&path) {
            self.import_texture_path(path);
        } else {
            self.loads.gather(path, OpenIntent::Drop);
        }
    }

    /// Open the model files gathered since the last call. Called when the event loop
    /// goes idle, by which time every file of a drop, or of an open from Finder, has
    /// been delivered.
    pub(crate) fn open_gathered_files(&mut self) {
        for request in std::mem::take(&mut self.loads.gathered) {
            self.open_files(request.paths, request.intent);
        }
    }

    /// A watched file changed on disk. The model's own file, with **Reload
    /// Changed Files** on, is opened again once it has settled ([`RELOAD_SETTLE`]
    /// after its last change), so a save is read once, whole.
    pub(crate) fn model_file_changed(&mut self, changed: &Path) {
        if !self.ui.reload_changed_files {
            return;
        }
        let Some(model) = self.scene_files.first() else {
            return;
        };
        if same_file(model, changed) {
            self.reload_due = Some(Instant::now() + RELOAD_SETTLE);
        }
    }

    /// The viewer has written `file`, and left it as `stamp` says. When that is
    /// the model on screen, the change it raises is not one to open it for.
    pub(crate) fn wrote_file(&mut self, file: &Path, stamp: FileStamp) {
        if self
            .scene_files
            .first()
            .is_some_and(|model| same_file(model, file))
        {
            self.model_written = Some(stamp);
        }
    }

    /// Open the session's files again if a change has settled (from the event
    /// loop's idle step), and say when to look next otherwise. A change that has
    /// settled while other files are being opened, or while an export is still
    /// writing the model, stays due and is looked at again when they land, which
    /// turns the loop.
    ///
    /// The viewer's own export over the model is no such change. It is told apart
    /// by the file, which is still exactly as the export left it, so one the
    /// artist makes a moment later is opened as ever.
    pub(crate) fn reload_if_due(&mut self, now: Instant) -> Option<Instant> {
        let due = self.reload_due?;
        if now < due {
            return Some(due);
        }
        let Some(model) = self.scene_files.first() else {
            self.reload_due = None;
            return None;
        };
        if !self.loads.free_for_reload() || self.exporting_over(model) {
            return None;
        }
        self.reload_due = None;
        if self.model_written.is_some() && self.model_written == FileStamp::of(model) {
            log::info!("{} is as the viewer exported it", model.display());
        } else if self.ui.reload_changed_files {
            log::info!("{} changed on disk; reloading", model.display());
            self.open_files(self.scene_files.clone(), OpenIntent::Reload);
        }
        None
    }

    /// Ask for files to open as a new session. The picker runs on a worker thread
    /// and comes back through the event loop (`dialog.rs`), so the answer lands in
    /// [`Self::open_files`] one turn of the loop later rather than in this call.
    pub(crate) fn open_model_from_dialog(&mut self) {
        self.ask(Dialog::OpenModel);
    }

    /// Ask for animation files to attach to the model on screen.
    pub(crate) fn add_animations_from_dialog(&mut self) {
        self.ask(Dialog::AddAnimations);
    }

    /// Open `paths` the way `intent` says. A new session starts at once,
    /// superseding any parse in flight (the model on screen goes on being
    /// measured until the new one replaces it); anything else waits for the
    /// request being parsed, so it is decided against what that one puts on
    /// screen.
    pub(crate) fn open_files(&mut self, mut paths: Vec<PathBuf>, intent: OpenIntent) {
        // The same file twice in one request would only be attached to itself.
        let mut seen: Vec<PathBuf> = Vec::with_capacity(paths.len());
        paths.retain(|path| {
            let absolute = std::path::absolute(path).unwrap_or_else(|_| path.clone());
            if seen.iter().any(|other| same_file(other, &absolute)) {
                return false;
            }
            seen.push(absolute);
            true
        });
        if paths.is_empty() {
            return;
        }
        let request = LoadRequest { paths, intent };
        if matches!(intent, OpenIntent::NewSession | OpenIntent::Reload) {
            self.supersede_loads();
            self.loads.waiting.clear();
            self.start_request_now(request);
        } else if self.loads.parsing.is_some() {
            self.loads.waiting.push_back(request);
        } else {
            self.start_request_now(request);
        }
        if let Some(window) = self.window.as_ref() {
            window.request_redraw();
        }
    }

    /// Start parsing `request` now, whatever else is waiting.
    fn start_request_now(&mut self, request: LoadRequest) {
        let id = self.loads.next_id;
        self.loads.next_id = id.wrapping_add(1);
        self.loads.parsing = Some((id, request.intent));
        self.spawn_parse(id, request);
    }

    /// Request `id` has finished parsing (or failed to start). The next waiting
    /// request is started by [`Self::start_next_request`] once its result is on
    /// screen.
    fn finish_request(&mut self, id: u64) {
        self.loads.parsing.take_if(|(parsing, _)| *parsing == id);
    }

    /// Start the next waiting request, if nothing is being parsed.
    fn start_next_request(&mut self) {
        if self.loads.parsing.is_none()
            && let Some(request) = self.loads.waiting.pop_front()
        {
            self.start_request_now(request);
        }
    }

    /// The newest model-load request's generation.
    pub(crate) fn model_load_generation(&self) -> u64 {
        self.model_load_generation.load(Ordering::Relaxed)
    }

    /// Supersede every parse in flight, and return the new generation.
    ///
    /// One store does both jobs: a result carrying an older generation is dropped
    /// when it lands, and a worker reading the same counter through its
    /// [`review_import::CancelToken`] sees that it has been superseded and stops.
    ///
    /// The model on screen is not touched: its measuring runs on a counter of its
    /// own ([`Self::supersede_measuring`]), because a request can still fail, and
    /// the model it would have replaced has to stay measured if it does.
    fn supersede_loads(&mut self) -> u64 {
        let next = self.model_load_generation().saturating_add(1);
        self.model_load_generation.store(next, Ordering::Relaxed);
        next
    }

    /// The generation of the model on screen, as its measurements are matched.
    pub(crate) fn measure_generation(&self) -> u64 {
        self.measure_generation.load(Ordering::Relaxed)
    }

    /// Stop measuring the model on screen, because it is being replaced, and
    /// return the generation the next one is measured under.
    ///
    /// Only ever called with the replacement in hand: superseding when the
    /// request is *made* cancelled the measuring of a model that then stayed on
    /// screen whenever the request failed, and left it without a pick index,
    /// clip envelopes, a source capture or an audit for the rest of the session.
    fn supersede_measuring(&mut self) -> u64 {
        let next = self.measure_generation().saturating_add(1);
        self.measure_generation.store(next, Ordering::Relaxed);
        next
    }

    /// A loading card's Cancel. Whether `activity` was one.
    ///
    /// **While the files are read**, the request is superseded exactly as a
    /// newer open would supersede it, but with nothing to replace it: the model
    /// on screen stays, and its own measuring is untouched. The requests waiting
    /// behind it go too, since each was to be decided against what this one put
    /// on screen.
    ///
    /// **Once the model is on screen**, its measuring job stops before the next
    /// measurement it has not started. The capture and the pick index are made
    /// first and are not stopped (`measure::run`): the export, the audit and
    /// picking need them, and they are a small share of the job. What a stop
    /// skips is the clip envelopes and the stats card's draw-group table, which
    /// the viewer already reads as "not measured".
    pub(crate) fn cancel_load(&mut self, activity: ActivityId) -> bool {
        if self.loads.parse_activity == Some(activity) {
            self.loads.parse_activity = None;
            self.supersede_loads();
            self.loads.waiting.clear();
            log::info!("load cancelled while reading");
            return true;
        }
        if let Some((_, stop)) = self
            .loads
            .measuring
            .iter()
            .find(|(card, _)| *card == activity)
        {
            stop.fetch_add(1, Ordering::Relaxed);
            log::info!("load cancelled while measuring");
            return true;
        }
        false
    }

    /// A request's files, parsed: report the ones that failed, decide what the
    /// rest become, and put that on screen.
    pub(crate) fn handle_files_parsed(&mut self, message: FilesParsed) {
        let FilesParsed {
            request,
            generation,
            intent,
            started,
            activity,
            files,
        } = message;
        self.finish_request(request);
        if self.loads.parse_activity == Some(activity) {
            self.loads.parse_activity = None;
        }
        if generation != self.model_load_generation() {
            // A newer open superseded it while it was being read.
            log::debug!("load superseded, dropped: {} files", files.len());
            self.notifications.end_activity(activity);
            self.start_next_request();
            return;
        }

        // The model comes first in a reload. When its new version can't be read,
        // the one on screen stays, with the files attached to it and the watch on
        // its file: the next change opens it again.
        let model_lost =
            intent == OpenIntent::Reload && files.first().is_none_or(|model| model.result.is_err());
        let mut parsed = Vec::with_capacity(files.len());
        for (index, ParsedFile { path, result }) in files.into_iter().enumerate() {
            match result {
                Ok(staged) => parsed.push((path, staged)),
                // Not a failure: the parse stopped because something newer
                // superseded it, which says nothing the user needs to hear.
                Err(ImportError::Cancelled) => {
                    log::debug!("model load cancelled mid-parse: {}", path.display());
                }
                Err(error) => {
                    log::error!("model load failed: {} ({error})", path.display());
                    // Surface the cause, not just the file name.
                    let (file, detail) = (file_label(&path), explain_import_error(&error));
                    if model_lost && index == 0 {
                        self.notifications.error_keyed(
                            RELOAD_FAILED_NOTICE,
                            keys::app_notifications::CouldntReload { file, detail }.text(),
                        );
                    } else {
                        self.notifications
                            .error(keys::app_notifications::CouldntLoad { file, detail }.text());
                    }
                    // A reload can catch a file between an exporter's writes: it
                    // has not gone, and the next change opens it again.
                    if intent != OpenIntent::Reload {
                        self.forget_missing_recent_file(&path);
                    }
                }
            }
        }

        let measure = (!model_lost)
            .then(|| self.apply_parsed(intent, parsed, started, activity))
            .flatten();
        match measure {
            Some(job) => self.spawn_measure(job),
            None => self.notifications.end_activity(activity),
        }
        self.start_next_request();
        self.request_redraw();
    }

    /// Name the loaded model in the window title — `Barrel.fbx — 3D Review`
    /// — so the title bar, Alt+Tab and the taskbar button say which file is
    /// open. `None` is the empty start state, which restores the bare product name.
    fn set_window_title(&self, model: Option<&str>) {
        if let Some(window) = self.window.as_ref() {
            match model {
                Some(name) => {
                    window.set_title(
                        &keys::app_window::TitleWithModel {
                            file: name,
                            product: APP_NAME,
                        }
                        .text(),
                    );
                }
                None => window.set_title(APP_NAME),
            }
        }
    }

    /// Ask for one more frame, from a background result that changed what is on
    /// screen.
    pub(crate) fn request_redraw(&mut self) {
        self.redraw.requested = true;
        if let Some(window) = self.window.as_ref() {
            window.request_redraw();
        }
    }

    /// Return the viewer to its launch state (Ctrl+N): drop the loaded model and
    /// every file attached to it so the empty viewport is shown again, reset the
    /// dependent UI, and animate the camera back to its home framing. Bumping the
    /// scene revision drops the previously-uploaded GPU geometry on the next
    /// paint.
    pub(crate) fn reset_to_start_state(&mut self) {
        // A load still on the worker describes a model the user has just
        // dismissed; superseding it both drops its result when it lands (its
        // "Loading..." card ends there) and stops the worker at its next progress
        // report or stage boundary. Nothing waiting is wanted either.
        self.supersede_loads();
        self.loads.waiting.clear();

        if let Some(renderer) = self.renderer.as_mut() {
            renderer.animate_camera_to_home();
            renderer.reset_uv_camera();
        }
        self.replace_scene_model(Arc::new(ModelData::default()), Vec::new(), false);
        self.set_window_title(None);

        log::info!("reset to start state");
        self.redraw.requested = true;
    }

    /// Make `model`, opened from `files`, the model on screen — an empty
    /// [`ModelData`] and no files for the Ctrl+N start state — and re-point
    /// everything that described the outgoing one at it. Both entry points go
    /// through here, since the steps are only correct as a set: leaving one out
    /// strands the UI on indices, watches or history that describe a model no
    /// longer on screen. Returns the generation the new model is measured under.
    ///
    /// A `reload` is the model on screen opened again after its file changed:
    /// everything the user did to it is carried over to the new version rather
    /// than reset ([`Self::carry_review`]).
    fn replace_scene_model(
        &mut self,
        model: Arc<ModelData>,
        files: Vec<PathBuf>,
        reload: bool,
    ) -> u64 {
        // First, while the model all of it was done to is still the one on screen.
        let moved = reload.then(|| self.carry_review(&model));
        if !reload {
            self.start_materials(&model);
            // A change seen to the file that was open says nothing about this one.
            self.reload_due = None;
        }
        self.reset_ui_for_new_model(&model, reload);
        // The outgoing model's measuring describes a model about to leave the
        // screen; its results would be dropped on landing anyway.
        let generation = self.supersede_measuring();
        self.scene_model = model;
        self.scene_files = files;
        self.model_written = None;
        // The capture describing this model arrives on its own event a moment
        // later; the previous model's must not stand in for it.
        self.scene_extras = None;
        self.scene_revision = self.next_model_revision();
        if reload {
            // The stack is the one it was, so the row picked in it still is too.
            let stack_row = self.ui.opt.selected;
            self.restore_newest_state();
            self.ui.opt.selected = stack_row;
        }
        // Any Opt result describes the previous model, so drop it before the new
        // one is drawn.
        self.reset_opt_for_new_model(reload);
        self.reset_audit_for_new_model(moved.as_ref());
        // Last, because the resets above bump revisions the undo snapshot compares
        // (clearing the Opt overrides is a stack edit): a baseline taken before
        // them would read their bumps as an edit on the next frame, and the first
        // Ctrl+Z would put the outgoing model's per-object overrides onto this
        // one.
        if reload {
            self.rebaseline();
        } else {
            self.reset_undo_history();
        }
        generation
    }

    /// Re-point every piece of UI state that belongs to the *outgoing* model at
    /// `model`, the one about to be shown. Part of [`Self::replace_scene_model`],
    /// which is the only caller, and which puts back what a `reload` keeps.
    fn reset_ui_for_new_model(&mut self, model: &ModelData, reload: bool) {
        // Indexes the outgoing model's triangles; the worker rebuilds it for the
        // incoming one a moment after it is drawn.
        self.scene_bvh = None;
        self.posed_pick = None;
        // Picking is a tool, not a document edit: a new file starts in View, so
        // opening one can never leave a stray click selecting something.
        self.ui.tool = review_ui::ViewportTool::View;
        self.announced_tool = review_ui::ViewportTool::View;
        self.ui.hover = None;
        // The Outliner selection, solo and hidden sets are node / material indices
        // into the old model; the skeleton state likewise. Through the one helper
        // `Esc` uses, so a texture inspected in the Textures tab is let go with
        // the rest — the pool it was in is cleared too. The audit profile is
        // the exception: it describes no model, so a load leaves it open.
        if !reload {
            let profile_open = self.ui.aud.profile_open;
            self.ui.clear_selection();
            self.ui.aud.profile_open = profile_open;
            self.ui.solo = false;
            self.ui.hidden_meshes.clear();
            // Its texture watches / decode cache do not apply to another model.
            self.reset_texture_state();
        }
        // Its own textures stop decoding, rather than finish only to be dropped.
        self.supersede_imported_textures();
        self.ui.reset_skeletal_state(model);
        // The clip selection, the playback clock and the attached animation files
        // all index the old session's clips, and so do their measured envelopes —
        // which the measuring worker refills a moment after the model is drawn.
        self.ui.reset_animation_state(model);
        self.reset_animation();
        // Every cached measurement is keyed on the outgoing model's node indices
        // or selection. Clearing the inputs above is not enough on its own: a new
        // model that reproduces a key — the same node index hidden or selected
        // again — would be served the previous model's box.
        self.ui.caches.reset();

        self.ui.stats = model.stats;
        self.ui.bounds = model.bounds;
        // Every UV picker starts on channel 0, and none may point past the UV sets
        // the model has; the view's dropdown labels come with them.
        self.ui.uv_sets = model.uv_set_labels();
        let sets = self.ui.uv_sets.len() as u32;
        for channel in [
            &mut self.ui.uv_checker.uv_channel,
            &mut self.ui.uv_seams.uv_channel,
            &mut self.ui.uv_view_channel,
        ] {
            if !reload || *channel >= sets {
                *channel = 0;
            }
        }
    }

    pub(crate) fn should_open_on_double_click(&self) -> bool {
        // Only on the empty start state: a skeleton with no mesh has no vertices
        // either, and a double-click there is a click on the model.
        if !self.scene_model.is_empty() {
            return false;
        }

        let Some((last_click_time, last_click_position)) = self.last_primary_click else {
            return false;
        };
        let Some(current_position) = self.last_pointer_position else {
            return false;
        };

        last_click_time.elapsed() <= DOUBLE_CLICK_MAX_INTERVAL
            && current_position.distance(last_click_position) <= DOUBLE_CLICK_MAX_DISTANCE_PX
    }
}

fn frame_camera_to_model(renderer: &mut Renderer, model: &ModelData, animate: bool) {
    if let Some(bounds) = model.bounds {
        if animate {
            renderer.animate_camera_to_bounds(bounds);
        } else {
            renderer.snap_camera_to_bounds(bounds);
        }
    }
}

/// A short human label for a texture path — its file name, or the full path when
/// it has no file-name component. Used in the notification toast captions.
pub(crate) fn file_label(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// How long a load took, as the number the success notice puts its unit after:
/// `2.3`. Under a second a tenth is most of the figure, so those get two
/// decimals (`0.42`) - long enough to read as a real measurement rather than a
/// rounded `0.4`.
fn format_load_time(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs_f64();
    if seconds < 1.0 {
        format!("{seconds:.2}")
    } else {
        format!("{seconds:.1}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_scene::{Paint, Part, TestScene, part, viewer};

    const PAINT: [Paint; 1] = [Paint("Wood", [0.5; 3], None)];

    fn named(name: &'static str) -> Part {
        Part(name, None, "Wood")
    }

    /// An exporter that dies half way leaves a file that is no model. The one on
    /// screen stays - not an animation attached to it, which does read - and goes
    /// on being watched, so the next good export shows.
    #[test]
    fn a_changed_model_that_cannot_be_read_leaves_the_one_on_screen() {
        let scene = TestScene::new("reload_broken");
        let attached = TestScene::new("reload_broken_attached");
        attached.export(&[named("Bone")], &PAINT);
        scene.export(&[named("Body")], &PAINT);
        let mut app = viewer();
        scene.open_in(&mut app);
        // An attached file is one more of the session's files.
        app.scene_files.push(attached.model());
        let before = Arc::clone(&app.scene_model);
        let settled = Instant::now() + 2 * RELOAD_SETTLE;

        std::fs::write(scene.model(), "half of a").expect("write the broken file");
        app.model_file_changed(&scene.model());
        app.reload_if_due(settled);
        assert!(Arc::ptr_eq(&app.scene_model, &before));
        assert_eq!(app.scene_files, [scene.model(), attached.model()]);

        scene.export(&[named("Body"), named("Door")], &PAINT);
        app.model_file_changed(&scene.model());
        app.reload_if_due(settled);
        part(&app, "Door");
    }

    /// While another file is being opened, a change to the model on screen waits:
    /// reading it would take the other's place, and what the user asked for would
    /// never open. It is not forgotten either, should the other not open.
    #[test]
    fn a_changed_model_waits_for_the_file_being_opened() {
        let scene = TestScene::new("reload_waits");
        scene.export(&[named("Body")], &PAINT);
        let mut app = viewer();
        scene.open_in(&mut app);
        let before = Arc::clone(&app.scene_model);
        let settled = Instant::now() + 2 * RELOAD_SETTLE;
        // Another file, being read on its worker.
        let generation = app.supersede_loads();
        app.loads.parsing = Some((7, OpenIntent::NewSession));

        scene.export(&[named("Body"), named("Door")], &PAINT);
        app.model_file_changed(&scene.model());
        app.reload_if_due(settled);
        assert_eq!(app.model_load_generation(), generation, "still being read");
        assert!(Arc::ptr_eq(&app.scene_model, &before));

        let activity = app.notifications.begin_activity("");
        app.handle_files_parsed(FilesParsed {
            request: 7,
            generation,
            intent: OpenIntent::NewSession,
            started: Instant::now(),
            activity,
            files: vec![ParsedFile {
                path: scene.file("Other.fbx"),
                result: Err(ImportError::Empty),
            }],
        });
        app.reload_if_due(settled);
        part(&app, "Door");
    }

    /// Finder hands over the files opened together one at a time, and a new session
    /// takes the place of the one before it: opened as they come, only the last of
    /// them would be. The same goes for the files of a drop.
    #[test]
    fn files_that_arrive_together_are_one_request() {
        for intent in [OpenIntent::NewSession, OpenIntent::Drop] {
            let scene = TestScene::new("open_together");
            scene.export(&[named("Body")], &PAINT);
            let walk = scene.file("Walk.fbx");
            std::fs::copy(scene.model(), &walk).expect("copy the model");
            let mut app = viewer();
            app.loads.gather(scene.model(), intent);
            app.loads.gather(walk, intent);
            app.open_gathered_files();
            assert_eq!(app.loads.next_id, 1, "{intent:?}");
            assert_eq!(app.scene_files[0], scene.model(), "{intent:?}");
            app.open_gathered_files();
            assert_eq!(app.loads.next_id, 1, "nothing is left to open");
        }
    }

    /// The change was to a file that is no longer open.
    #[test]
    fn opening_another_model_forgets_the_change_to_the_last_one() {
        let scene = TestScene::new("reload_other");
        let other = TestScene::new("reload_other_next");
        scene.export(&[named("Body")], &PAINT);
        other.export(&[named("Door")], &PAINT);
        let mut app = viewer();
        scene.open_in(&mut app);
        app.model_file_changed(&scene.model());
        assert!(app.reload_due.is_some());
        other.open_in(&mut app);
        assert_eq!(app.reload_due, None);
    }

    /// A request supersedes the parses in flight the moment it is made, but
    /// not the measuring of the model on screen: if every file of it fails, that
    /// model stays, and it must go on being measured — its pick index, clip
    /// envelopes, capture and audit all arrive through that worker.
    #[test]
    fn a_failed_open_leaves_the_model_on_screen_measured() {
        let mut app = App::default();
        let loads = app.model_load_generation();
        let measuring = app.measure_generation();
        app.open_files(
            vec![PathBuf::from("no-such-model-anywhere.fbx")],
            OpenIntent::NewSession,
        );
        assert!(
            app.model_load_generation() > loads,
            "the open superseded parses"
        );
        assert_eq!(
            app.measure_generation(),
            measuring,
            "the model on screen is still measured under its own generation"
        );
        assert!(
            app.loads.parsing.is_none(),
            "the failed request is finished"
        );
    }

    #[test]
    fn load_time_reads_as_seconds() {
        assert_eq!(format_load_time(Duration::from_millis(2340)), "2.3");
        assert_eq!(format_load_time(Duration::from_millis(420)), "0.42");
        assert_eq!(format_load_time(Duration::from_millis(1000)), "1.0");
        assert_eq!(format_load_time(Duration::from_secs(125)), "125.0");
    }
}
