// Suppress the console window in release builds — a shipped GUI viewer should
// open as a window, not alongside a terminal.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// Fully safe (invariant 9): the GPU bootstrap lives behind `review-render`'s
// safe `Gpu` wrapper, so no `unsafe` may land in this crate again.
#![forbid(unsafe_code)]

mod animation;
mod audit;
mod cli_install;
mod colliders;
mod dialog;
mod docs_dir;
mod events;
mod flycam;
mod frame;
mod gate;
mod imported_textures;
mod input;
mod last_used;
mod loading;
mod logging;
mod opt;
mod palette;
mod paths;
mod pick;
mod prof;
mod recent;
mod redraw;
mod rematch;
mod settings;
mod shortcuts;
#[cfg(test)]
mod test_scene;
mod texture_manager;
mod ui_intents;
mod undo;
mod update;
mod window_state;

/// The typed message keys, generated from `crates/localization/locales/en/*.ftl` by this
/// crate's build script (invariant 12). Private on purpose: a `pub` const that
/// nothing uses warns about nothing, a private one is `dead_code`.
mod keys {
    include!(concat!(env!("OUT_DIR"), "/keys.rs"));
}

/// Stream allocations to Tracy, but only while the client is running (started by
/// `--tracy`). On a normal launch this never starts the client and costs one
/// atomic load per allocation; the `unsafe` lives in `review_import` (invariant 9).
#[global_allocator]
static GLOBAL: review_import::TracyAllocator<std::alloc::System> =
    review_import::TracyAllocator::new(std::alloc::System);

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Instant;

use anyhow::Context;
use glam::Vec2;
use review_import::StartupShow;
use review_model::{ModelData, PosedScene, SceneBvh};
use review_render::{
    CameraProjection, EguiRenderer, Gpu, GpuBringUp, GpuError, PresentStatus, Renderer,
    RendererConfig,
};
use review_ui::{MsaaSamples, Notifications, UiState, ViewportTool, init_style};
use winit::application::ApplicationHandler;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::ModifiersState;
use winit::window::{Window, WindowAttributes, WindowId};

use animation::AnimationSubsystem;
use events::UserEvent;
use flycam::FlyCam;
use gate::Gate;
use input::{DragMode, startup_framing_area};
use redraw::RedrawScheduler;
use texture_manager::TextureSubsystem;
use undo::{FileMaterials, UndoStack};
use window_state::PlacementTracker;
use window_state::{
    FirstShow, WindowBounds, default_windowed_placement, monitor_refresh_interval,
    placement_fills_monitor, placement_is_visible, reveal_startup_window,
};

fn main() -> anyhow::Result<()> {
    // The logger, before anything can say something: an atomic store and nothing
    // else, so the GPU bring-up below is not held up by it and what it logs is
    // kept. The file it writes to is opened further down (`logging::open`), and
    // gets everything logged until then. In a release build a panic ends the viewer,
    // as `panic = "abort"` did, except while a file is being read: fire-decode turns
    // one inside a texture decode into an error (its FD7) and the importer one inside
    // a model, so a crafted file is just a file that didn't load. A debug build keeps
    // unwinding, as it always has.
    if cfg!(debug_assertions) {
        review_log::install(env!("CARGO_CRATE_NAME"));
    } else {
        review_log::install_aborting(env!("CARGO_CRATE_NAME"), || {
            review_render::in_decode() || review_import::in_import()
        });
    }

    // The GPU device and `sg_setup` need no window and are the longest single item on
    // the launch path, so they start here, before anything else, and run alongside
    // the window creation and the argument scan (`docs/ARCHITECTURE.md`, Platform
    // decisions D8). The join is in `App::start`.
    let gpu_bring_up = Gpu::start();

    // Tiny manual arg scan (the workspace has no arg parser and needs two flags):
    // `--tracy` turns profiling on, `--gate-out <file>` runs the D2 measurement and
    // writes its stamp there (`gate.rs`); every non-flag argument is a file to open,
    // together as one session — a model and its animation files (Windows passes one
    // for a double-clicked `.fbx` via the file association). They coexist in any
    // order, e.g. `3d-review --tracy rig.fbx walk.fbx`.
    let mut tracy_enabled = false;
    let mut initial_files: Vec<PathBuf> = Vec::new();
    let mut gate_out: Option<PathBuf> = None;
    let mut locale: Option<String> = None;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--tracy" {
            tracy_enabled = true;
        } else if arg == "--gate-out" {
            gate_out = args.next().map(PathBuf::from);
        } else if arg == "--locale" {
            locale = args.next().map(|tag| tag.to_string_lossy().into_owned());
        } else if !arg.to_string_lossy().starts_with("--") {
            initial_files.push(PathBuf::from(arg));
        }
    }

    // Settle the interface language before anything can format a message: the
    // window title and the startup-failure dialog both come from the catalog, and
    // both can happen before the first frame. An explicit `--locale` wins, then a
    // saved setting, then the OS; an unknown tag negotiates down to English rather
    // than failing (invariant 12).
    review_localization::init(
        locale
            .or_else(settings::locale)
            .or_else(sys_locale::get_locale)
            .as_deref(),
    );

    // Debug > Tracy Profiler is a saved `--tracy`: it takes effect here, at
    // launch, because a started client cannot be stopped before the process ends
    // and the profile is only whole if it starts on this line. A gate run ignores
    // it - the two builds it compares must be measured the same way.
    let tracy_enabled = tracy_enabled || (gate_out.is_none() && settings::tracy_profiler());

    // Start the Tracy client only when asked, and keep the handle alive for the
    // whole process (dropping the last handle disconnects). With `manual-lifetime`
    // the client never auto-starts, so a normal launch opens no socket and every
    // zone/plot/message/alloc hook no-ops. `ondemand` means even a started client
    // buffers nothing until a Tracy server connects.
    let tracy = tracy_enabled.then(|| {
        let client = tracy_client::Client::start();
        prof::thread_name("main");
        log::info!("Tracy profiling enabled");
        client
    });

    // The updater (app-update, through `review-update`): off this thread, and it
    // waits before doing anything itself, so it never competes with the first
    // frame. Nothing on a dev build, off Windows, or where `system.toml` beside the
    // viewer turns updates off. A gate run measures the viewer alone.
    if gate_out.is_none() {
        review_update::at_launch();
    }

    let event_loop = EventLoop::<UserEvent>::with_user_event()
        .build()
        .context("failed to create winit event loop")?;
    event_loop.set_control_flow(ControlFlow::Wait);

    // The day's log file, off the GPU's critical path: the bring-up thread is
    // already running. Needs the event loop, whose proxy wakes an open Log window.
    let log_file = logging::open(event_loop.create_proxy());

    // The texture file-watcher posts reload events back through this proxy.
    let texture_proxy = event_loop.create_proxy();

    // The macOS open hook, installed here because it needs the event loop to exist
    // (the delegate to extend) and must be in place before it runs: a
    // launch-by-open delivers its file during launch. A no-op stub on Windows, as is
    // the menu bar below, so there is no `cfg` here — see `review_shell_macos`.
    //
    // A `.fbx` opened from Finder arrives as an Apple event, not as `argv[1]`
    // (D14): a fresh launch gets no arguments at all, and an already-running app
    // gets no new process. Without the hook the file association does nothing.
    let open_proxy = event_loop.create_proxy();
    review_shell_macos::install_open_handler(move |path| {
        // A closed event loop means the app is already exiting; a dropped open is
        // the right answer then.
        let _ = open_proxy.send_event(UserEvent::OpenPath(path));
    });

    // The menu bar's route back into the loop. The bar itself is installed once
    // the loop is running (`new_events`), which is the one time it can be.
    let menu_proxy = event_loop.create_proxy();

    let mut app = App {
        gpu_bring_up: Some(gpu_bring_up),
        initial_files,
        gate: gate_out.map(Gate::new),
        textures: TextureSubsystem::with_proxy(texture_proxy),
        tracy_enabled,
        _tracy: tracy,
        menu_proxy: Some(menu_proxy),
        ..App::default()
    };
    app.ui.log.file = log_file;
    // The remembered option-window values, when the user asked for them. After
    // `gate` is known, since a gate run must render the defaults whatever this box
    // last remembered.
    if app.gate.is_none() {
        settings::restore(&mut app.ui);
        app.restore_last_profile();
        app.restore_last_stack();
        // The palette file the Vertex Color panel used last, read again.
        app.restore_palette();
        // What was restored is where the session starts, not an edit made in it.
        // The undo baseline was taken by `App::default`, before the restore
        // bumped the profile's and the stack's revisions; left there, the first
        // Ctrl+Z on the start screen would "undo" the restore - and the next save
        // would then write the defaults over what is on disk.
        app.reset_undo_history();
    }
    let outcome = event_loop
        .run_app(&mut app)
        .context("application event loop failed");

    // Report a startup failure now, from `main`'s own stack rather than from the
    // `resumed` callback that hit it: `rfd`'s message box runs a modal loop of its
    // own, and on macOS AppKit aborts the process rather than re-enter one from
    // inside an event callback (`docs/ARCHITECTURE.md`, Platform decisions D9). By
    // here the event loop has returned, so there is no loop to re-enter.
    if let Some(error) = app.startup_error.take() {
        report_startup_failure(&error);
    }
    if let Some(reason) = app.device_lost.take() {
        show_fatal(&keys::app_window::device_lost(APP_NAME), &reason);
    }
    outcome
}

struct App {
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    egui_ctx: Option<egui::Context>,
    egui_state: Option<egui_winit::State>,
    /// Our own sokol_gfx egui renderer: tessellates the chrome and paints it into the
    /// swapchain pass the scene composited into (`docs/ARCHITECTURE.md`, Platform
    /// decisions D3).
    egui_renderer: Option<EguiRenderer>,
    /// egui texture changes a frame produced but could not hand the renderer,
    /// because the backbuffer was refused before the chrome was prepared. Held
    /// for the next frame that draws (`frame.rs`).
    undelivered_textures: frame::UndeliveredTextures,
    drag_mode: Option<DragMode>,
    /// A press that has not yet been confirmed as the viewer's to act on.
    ///
    /// `egui_winit` answers "did egui claim this press?" from the layout of the
    /// *previous* frame, and a resize handle is precisely where that answer is
    /// wrong — see [`App::settle_pending_drag`], which turns one of these into
    /// [`App::drag_mode`] a frame later, or drops it.
    pending_drag: Option<DragMode>,
    /// Whether the in-progress drag started in the *right* half of the Opt
    /// workspace's split view. Fixed at press time so a drag that wanders across
    /// the divider keeps moving the camera it began with.
    drag_in_opt_right_view: bool,
    /// Whether the in-progress drag started in a split's UV half (the Aud
    /// split's, or the Opt UV view's), fixed at press time like
    /// [`Self::drag_in_opt_right_view`].
    drag_in_split_uv: bool,
    /// The right-button WASD/QE flycam's held movement keys (`flycam.rs`); its
    /// speed is the Camera panel's, on `ui.camera`. Held here rather than in the renderer
    /// because it is input state — the renderer only ever sees the resulting
    /// per-frame move (invariant 2).
    flycam: FlyCam,
    last_pointer_position: Option<Vec2>,
    last_primary_click: Option<(Instant, Vec2)>,
    /// Latest keyboard modifier state, tracked from `ModifiersChanged` so
    /// per-key events (which don't carry modifiers in winit) can test for
    /// chords like Ctrl+N.
    modifiers: ModifiersState,
    /// The on-demand redraw scheduler (invariant 6): pacing state that decides
    /// when the next frame draws.
    redraw: RedrawScheduler,
    scene_model: Arc<ModelData>,
    /// The materials the file of [`Self::scene_model`] gives, which is how an
    /// edit to one is told from what the file says (`undo/carry.rs`).
    file_materials: FileMaterials,
    /// The source-property capture that accompanies [`Self::scene_model`]
    /// (`review_model::SourceExtras`): everything the file authored that the
    /// viewer does not draw with, carried so an export can write it back. `None`
    /// until the import worker marshals it, which happens right after the mesh
    /// is on screen — and `None` again the moment a new load begins.
    scene_extras: Option<Arc<review_model::SourceExtras>>,
    /// The files the session was opened from: the model's own first, then each
    /// attached animation file, in the order they were attached (so entry `n` is
    /// file `n` of a `review_model::ClipId`). What a rig taking over from a
    /// stand-in skeleton opens again, and what the notices name.
    scene_files: Vec<PathBuf>,
    /// The open requests waiting their turn, and the one being parsed
    /// (`loading/mod.rs`).
    loads: loading::LoadQueue,
    /// When the model's file, changed on disk, is next opened again: a moment
    /// after its last change event, so a save written in several goes is read
    /// once, whole (`loading::reload`).
    reload_due: Option<std::time::Instant>,
    /// The model's file as the viewer left it, once an export has replaced it:
    /// the change that raises is the viewer's own, and is not opened.
    model_written: Option<paths::FileStamp>,
    /// Which nodes are collision meshes, worked out once per model and list of
    /// names (`colliders.rs`).
    colliders: colliders::ColliderCache,
    scene_revision: u64,
    /// Source of every model revision handed to the renderer, for the source mesh
    /// and each processed Opt level alike. One shared counter because the
    /// renderer caches mesh buffers by revision alone: two different meshes that
    /// ever drew the same number would leave one of them stale on screen.
    model_revision_counter: u64,
    /// Generation of the newest model-load request (imports run on a worker
    /// thread — see `loading/`). A finished import carrying an older
    /// generation was superseded by a newer open or a Ctrl+N and is dropped,
    /// so a slow parse can never overwrite what the user asked for since.
    ///
    /// Shared with the workers rather than kept as a plain `u64`, so each one can
    /// also *read* it: dropping a stale result keeps the wrong model off screen,
    /// but the parse behind it runs to completion either way, and on a large FBX
    /// that is several seconds of work for something nobody will see. A worker
    /// whose generation has moved on stops instead.
    model_load_generation: Arc<AtomicU64>,
    /// Generation of the model on screen, which its measuring worker (`loading/
    /// measure.rs`) is cancelled through and its measurements are matched
    /// against. Separate from [`Self::model_load_generation`] because a request
    /// supersedes the parses in flight the moment it is made, but the model on
    /// screen only when the request has produced one to replace it: a request
    /// that fails leaves that model where it was, and it has to stay measured.
    measure_generation: Arc<AtomicU64>,
    /// The Opt workspace's processing state. `None` until the user first opens
    /// the workspace — a session that never does pays nothing for it.
    opt: Option<opt::OptSubsystem>,
    /// The Opt stack kept for the next launch. Not part of `opt`, which a session
    /// that never opens the workspace does not have.
    last_stack: last_used::LastUsed,
    /// The audit's run state. Always present: the audit runs on every load, so
    /// the toolbar can show its count from any workspace.
    audit: audit::AuditSubsystem,
    /// Per-mesh-part triangle BVH over [`Self::scene_model`]: the spatial index
    /// behind both the viewport pick and the bounding-box dimension labels'
    /// occlusion.
    ///
    /// Built on the **import worker**, once, after the model is already on
    /// screen, and posted back as its own measurement — the build is
    /// `O(n log n)` over every triangle, which on a multi-million-triangle scene
    /// is far too long to spend on the main thread (invariant 6). It used to be
    /// built lazily on the first frame the labels asked for it, which was
    /// affordable only because that view is rarely on; a pick has to answer the
    /// first time the pointer moves.
    ///
    /// `None` until it lands, which every reader treats as "not ready": the
    /// labels draw unoccluded and a pick finds nothing, for the moment between
    /// the mesh appearing and this arriving.
    scene_bvh: Option<Arc<SceneBvh>>,
    /// [`Self::scene_bvh`] projected onto the pose currently drawn, so a pick on
    /// an animated model hits the mesh where it is rather than where its bind
    /// pose sits. Keyed on `(scene revision, pose revision)`, so a paused clip is
    /// indexed once however long it is looked at, and a static model never builds
    /// one at all.
    posed_pick: Option<((u64, u64), PosedScene)>,
    /// Where the left button went down, while a click could still come of it.
    /// Dropped as soon as the pointer moves far enough to be a drag, which is
    /// what lets the same button orbit and select without either taking the
    /// other's gesture.
    click_press: Option<Vec2>,
    /// A pointer position whose hover has not been resolved yet. `CursorMoved`
    /// can fire many times between frames and only the last position matters, so
    /// the cast is deferred to once per event batch.
    hover_pending: Option<Vec2>,
    /// The viewport tool the mode notice last announced.
    ///
    /// Held across frames rather than snapshotted inside one, because the tool
    /// has two ways to change and only one of them happens during the egui pass:
    /// the toolbar button is clicked inside it, but `Q` is handled between
    /// frames, and a within-frame comparison would see it already changed and
    /// say nothing.
    announced_tool: ViewportTool,
    /// The animation clock + the pose it evaluates for the renderer; its logic
    /// lives in `animation.rs`.
    animation: AnimationSubsystem,
    ui: UiState,
    /// Files to open once the window/renderer exist, taken from the command line
    /// (file association / `3d-review.exe <path>...`). Consumed in `resumed`.
    initial_files: Vec<PathBuf>,
    /// The D2 gate run, when `--gate-out` was passed: it measures startup, frame
    /// time and (from the outside, during its hold) memory, then exits. `None` for
    /// every normal launch, which is every launch that is not `scripts/gate.ps1`.
    gate: Option<Gate>,
    /// The window-placement tracker: startup maximize + the windowed bounds
    /// persisted on exit.
    placement: PlacementTracker,
    /// The unified undo/redo history for all document edits (selection, hide/
    /// unhide, material params, texture slot bindings, and the texture pool). Fed
    /// once per frame by [`Self::observe_edit_state`]; `Ctrl+Z` / `Ctrl+Y` restore
    /// a step. Lives in `app` because it coordinates the UI + renderer + pool state
    /// (invariant 2) and the redraw loop / keyboard routing are here. See
    /// `undo.rs`.
    undo: UndoStack,
    /// Whether a material editor widget is being actively dragged this frame
    /// (mirrored from [`review_ui::UiOutput::material_edit_active`] after the egui
    /// pass), so
    /// the undo observer coalesces a continuous drag into a single step.
    drag_in_progress: bool,
    /// Whether the camera is currently framed on the selection rather than the
    /// whole model, so `F` alternates between the two while a mesh part is
    /// selected. Reset whenever the selection changes (the next `F` frames the
    /// part first).
    frame_showing_selection: bool,
    /// The scene texture pool + decode cache + disk-auto-reload subsystem; its
    /// logic lives in `texture_manager.rs`.
    textures: TextureSubsystem,
    /// Whether a native file dialog is currently up on its worker thread
    /// (`dialog.rs`; `docs/ARCHITECTURE.md`, Platform decisions D9). The dialogs no
    /// longer block the event loop, which is what makes it possible to ask for a
    /// second one while the first is on screen — this is what says no.
    dialog_open: bool,
    /// The menu's **Exit** was chosen. It is chosen inside the egui pass, which
    /// has no event loop to stop, so it is carried out in `about_to_wait` — the
    /// same close `CloseRequested` performs.
    exit_requested: bool,
    /// A Help > Check for Updates request is on its way to GitHub; a second one
    /// is ignored until it answers.
    update_check_in_flight: bool,
    /// 3D Review > Install Command Line Tool is waiting on the system's password
    /// prompt; a second one is ignored until it answers.
    cli_install_in_flight: bool,
    /// The macOS menu bar (D15), brought in line with [`UiState`] after every
    /// batch of events. Always `None` on Windows, which has none.
    menu_bar: Option<review_shell_macos::MenuBar>,
    /// What the menu bar posts its commands through, held until the loop starts
    /// and the bar is installed.
    menu_proxy: Option<EventLoopProxy<UserEvent>>,
    /// The failure that stopped `start` from bringing the viewer up, held until
    /// `run_app` has returned so the error dialog is opened from `main` rather than
    /// from inside a winit callback (D9 again: on macOS a modal run loop entered
    /// from a callback aborts the process).
    startup_error: Option<anyhow::Error>,
    /// Why the graphics device went away, once it has. The viewer closes over it and
    /// `main` says so after the loop, for the same reason as `startup_error`.
    device_lost: Option<String>,
    /// The notification system. `app` owns it because it owns the egui frame and
    /// triggers the notices (texture decode start/finish); the UI crate only
    /// provides the themed type and draws it. Shown once per frame in `render`.
    notifications: Notifications,
    /// Whether Tracy profiling is on for this run — `--tracy` was passed, or the
    /// saved Debug > Tracy Profiler switch asked for it: arms the GPU profiler (via
    /// `review_render::enable_tracy_gpu`) in `resumed`, and turns on sokol's per-frame
    /// resource counters.
    tracy_enabled: bool,
    /// Every GPU fault reported this session, by what the report said. A fault
    /// repeats on every frame once the device is wedged, so each is said once
    /// (`report_gpu_fault`).
    gpu_faults: HashSet<String>,
    /// The live Tracy client handle, held for the whole process so the profiler
    /// session stays up (dropping the last handle disconnects). `None` on a normal
    /// launch — the client is never started, so all instrumentation no-ops.
    _tracy: Option<tracy_client::Client>,
    /// The GPU bring-up started on its own thread from the first line of `main`
    /// (D8), taken and joined by `start` once the window exists.
    gpu_bring_up: Option<GpuBringUp>,
    /// The GPU device and the window's swapchain.
    ///
    /// **Last on purpose**: dropping it shuts sokol_gfx down, and every field above
    /// that owns a GPU handle must be dropped before that happens. (Each of those
    /// also guards its own `Drop` on `sg::isvalid()`, so the order is belt and
    /// braces rather than the only thing holding it up.)
    gpu: Option<Gpu>,
}

/// Startup warmup frames to pump after the first (core-only) frame, so
/// the deferred GPU-resource build drains behind the already-shown grid. The
/// build completes in two stages (scene pipelines, then GTAO) — i.e. by the
/// third frame — so the extra frames are a safety margin and cost only a few cheap
/// grid redraws. `app` can't observe the render-side build state (invariant 2), so
/// this is a fixed count rather than a completion signal.
const STARTUP_WARMUP_FRAMES: u32 = 6;

/// Redraw cadence used until the real monitor refresh rate is known (and as the
/// fallback when it can't be queried) — a conventional 60 Hz.
const FALLBACK_REFRESH_HZ: f64 = 60.0;

/// The application's display name: the window title, the caption on a startup
/// failure dialog, the macOS About panel and menu, and the per-user config folder
/// the window placement is saved under (D17).
///
/// From `product.json` via `build.rs`, not a literal, so the binary, the installer
/// and the `.app` bundle cannot disagree about what this program is called.
pub(crate) const APP_NAME: &str = env!("REVIEW_PRODUCT");

/// Minimum window inner size (logical points), so the chrome never collapses.
const MIN_WINDOW_WIDTH: f64 = 960.0;
const MIN_WINDOW_HEIGHT: f64 = 640.0;

impl Default for App {
    fn default() -> Self {
        let scene_model = Arc::new(ModelData::default());
        let mut ui = UiState {
            stats: scene_model.stats,
            ..UiState::default()
        };
        // The manual's images, if this install has them. `None` renders each
        // image as its alt text and changes nothing else (invariant 12), so this
        // is resolved once here rather than checked on every page turn.
        ui.help.docs_dir = docs_dir::docs_dir();
        // What the About box says this build is; the renderer line joins it once
        // the GPU is up (`init_shell`).
        ui.about.info = review_ui::AboutInfo {
            product: APP_NAME.to_owned(),
            version: env!("REVIEW_VERSION").to_owned(),
            copyright: env!("REVIEW_COPYRIGHT").to_owned(),
            homepage: env!("REVIEW_HOMEPAGE").to_owned(),
            ..review_ui::AboutInfo::default()
        };

        Self {
            window: None,
            renderer: None,
            egui_ctx: None,
            egui_state: None,
            egui_renderer: None,
            undelivered_textures: frame::UndeliveredTextures::default(),
            drag_mode: None,
            pending_drag: None,
            drag_in_opt_right_view: false,
            drag_in_split_uv: false,
            flycam: FlyCam::default(),
            last_pointer_position: None,
            last_primary_click: None,
            modifiers: ModifiersState::empty(),
            redraw: RedrawScheduler::default(),
            scene_model,
            file_materials: FileMaterials::default(),
            scene_extras: None,
            scene_files: Vec::new(),
            loads: loading::LoadQueue::default(),
            reload_due: None,
            model_written: None,
            colliders: colliders::ColliderCache::default(),
            scene_revision: 0,
            model_revision_counter: 0,
            model_load_generation: Arc::new(AtomicU64::new(0)),
            measure_generation: Arc::new(AtomicU64::new(0)),
            opt: None,
            last_stack: last_used::LastUsed::default(),
            audit: audit::AuditSubsystem::default(),
            scene_bvh: None,
            posed_pick: None,
            click_press: None,
            hover_pending: None,
            announced_tool: ViewportTool::default(),
            animation: AnimationSubsystem::default(),
            ui,
            initial_files: Vec::new(),
            gate: None,
            placement: PlacementTracker::default(),
            undo: UndoStack::new(),
            drag_in_progress: false,
            frame_showing_selection: false,
            textures: TextureSubsystem::default(),
            dialog_open: false,
            exit_requested: false,
            update_check_in_flight: false,
            cli_install_in_flight: false,
            menu_bar: None,
            menu_proxy: None,
            startup_error: None,
            device_lost: None,
            notifications: Notifications::new(),
            tracy_enabled: false,
            gpu_faults: HashSet::new(),
            _tracy: None,
            gpu_bring_up: None,
            gpu: None,
        }
    }
}

/// Decode the embedded application logo into a winit window icon — used for the
/// title bar, Alt+Tab, and the taskbar button while the app is running. A decode
/// failure is non-fatal: the window simply falls back to the system default.
/// (The *exe* icon for Explorer / pinned shortcuts is embedded separately in
/// `build.rs`.)
fn load_window_icon() -> Option<winit::window::Icon> {
    const PNG: &[u8] = include_bytes!("../../../assets/icons/application-logo.png");
    let image = image::load_from_memory_with_format(PNG, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (width, height) = image.dimensions();
    winit::window::Icon::from_rgba(image.into_raw(), width, height).ok()
}

impl App {
    /// Build the whole shell: window, renderer, GPU, egui, then the first frame.
    /// Split out of `resumed` (which cannot fail) so each phase propagates its failure
    /// to one place that can report it.
    ///
    /// Startup phase timing rides along as a sequence of Tracy zones (replacing the
    /// old `StartupTimer` laps): `phase` holds the current zone and is ended by
    /// dropping its guard before the next begins, so they read as adjacent spans
    /// under the "main" thread. All no-op unless `--tracy` started the client.
    /// Each phase's work lives in its own helper below.
    fn start(&mut self, event_loop: &ActiveEventLoop) -> anyhow::Result<()> {
        let mut phase = prof::zone!("Window Create");
        let window = self.create_startup_window(event_loop)?;

        drop(phase.take());
        phase = prof::zone!("Renderer Init");
        let renderer = build_startup_renderer(
            &window,
            self.ui.camera.fov_degrees,
            self.ui.projection_mode.into(),
        );
        let egui_ctx = egui::Context::default();
        // Install fonts + visuals once: the style is derived purely from the
        // central theme tokens (no per-frame state), so it never needs re-syncing.
        init_style(&egui_ctx);

        drop(phase.take());
        phase = prof::zone!("GPU Attach");
        let (gpu, egui_renderer) = self.create_startup_gpu(&window)?;

        drop(phase.take());
        phase = prof::zone!("Shell Init");
        self.init_shell(event_loop, window, renderer, egui_ctx, gpu, egui_renderer);
        log::debug!("application shell started");

        drop(phase.take());
        phase = prof::zone!("Queue Initial Model Load");
        // Open the files the launch asked for, now that the renderer exists.
        // Reuses the same path as every other open — the parse runs on a worker
        // thread and lands via `FilesParsed`, so the first frame below paints the
        // chrome without waiting on it.
        //
        // Two sources: the command line (a Windows file association, or CLI args
        // on either OS) and the macOS opens that arrived before this window existed
        // (D14). A launch-by-open on a Mac carries *no* argv, so in practice
        // exactly one of them is ever non-empty; when both are, the Finder open is
        // the more specific intent and wins. Draining is also what switches the
        // hook from queueing to delivering, so it must happen even when nothing is
        // queued.
        let opened_from_os = review_shell_macos::take_pending_opens();
        let initial = if opened_from_os.is_empty() {
            std::mem::take(&mut self.initial_files)
        } else {
            opened_from_os
        };
        self.open_files(initial, loading::OpenIntent::NewSession);

        // Paint the first frame directly rather than waiting on the first
        // `RedrawRequested`, so the window shows the rendered (grid-only) scene as
        // soon as it appears instead of an unpainted surface. Only the cheap core
        // resources build here; the deferred scene pipelines + GTAO pass compile
        // over the next few frames, which the startup warmup keeps pumping until
        // the build drains.
        self.redraw.warmup_frames = STARTUP_WARMUP_FRAMES;
        drop(phase.take());
        phase = prof::zone!("First Frame");
        self.render();
        drop(phase);
        Ok(())
    }

    /// Startup phase 1: create the application window, honoring the OS show hint
    /// and restoring the persisted placement (dropped when it lands on a
    /// disconnected monitor, so the window can't open off-screen), then show it.
    fn create_startup_window(
        &mut self,
        event_loop: &ActiveEventLoop,
    ) -> anyhow::Result<Arc<Window>> {
        // Honor the OS launch hint (e.g. a shortcut set to "Run: Maximized" or
        // "Run: Minimized"). winit never consults `STARTUPINFO.wShowWindow`, so we
        // query it and set the initial state ourselves.
        let launch = review_import::startup_show();

        // A gate run opens at a fixed size and ignores the saved placement: the two
        // builds have to render the same number of pixels for their frame times to
        // mean anything, and whatever this box's window happens to be is not that.
        let saved = (self.gate.is_none())
            .then(window_state::load)
            .flatten()
            .filter(|placement| placement_is_visible(event_loop, placement));
        let first = FirstShow {
            maximized: self.gate.is_none()
                && (launch == Some(StartupShow::Maximized)
                    || saved.is_some_and(|placement| placement.maximized)),
            // Says how to *show* the window, not what it is once it comes back:
            // restoring it from the taskbar gives back the saved maximized state.
            minimized: self.gate.is_none() && launch == Some(StartupShow::Minimized),
        };
        self.placement.maximized = first.maximized;

        // The position/size in a maximized placement are meant to be the *restored*
        // (pre-maximize) bounds, used as the un-maximize target. Pre-fix builds could
        // instead record the maximized geometry itself; applying that as the restore
        // target leaves un-maximize landing on a full-screen rect. When the saved
        // bounds fill a monitor, substitute a sane centered window so un-maximize and
        // the re-saved placement describe a real window (not the full screen).
        let restore_bounds = saved.map(|placement| {
            if placement.maximized && placement_fills_monitor(event_loop, &placement) {
                default_windowed_placement(event_loop, &placement)
            } else {
                placement
            }
        });

        // Visible and maximized from creation only where that shows the window once,
        // in its final state; otherwise `reveal_startup_window` below applies it.
        let mut attributes = WindowAttributes::default()
            .with_title(APP_NAME)
            .with_window_icon(load_window_icon())
            .with_min_inner_size(winit::dpi::LogicalSize::new(
                MIN_WINDOW_WIDTH,
                MIN_WINDOW_HEIGHT,
            ))
            .with_visible(FirstShow::CREATE_VISIBLE)
            .with_maximized(first.create_maximized());
        // A Linux desktop finds a window's icon, and groups its windows, by this name
        // (Wayland's `app_id`, X11's `WM_CLASS`) rather than by the icon above, which
        // only X11 reads: the binary's name, as a desktop entry for it is named.
        #[cfg(target_os = "linux")]
        {
            use winit::platform::wayland::WindowAttributesExtWayland;
            attributes = attributes.with_name(env!("CARGO_BIN_NAME"), "");
        }
        if self.gate.is_some() {
            attributes = attributes.with_inner_size(winit::dpi::PhysicalSize::new(
                gate::WINDOW_SIZE.0,
                gate::WINDOW_SIZE.1,
            ));
        }
        if let Some(placement) = restore_bounds {
            // Position/size are the restored (non-maximized) bounds; setting them
            // even when maximized gives un-maximize a sensible target. A placement
            // saved on Wayland has no position: the compositor places the window.
            attributes = attributes.with_inner_size(winit::dpi::PhysicalSize::new(
                placement.width,
                placement.height,
            ));
            if let Some((x, y)) = placement.position {
                attributes = attributes.with_position(winit::dpi::PhysicalPosition::new(x, y));
            }
            self.placement.last_windowed_bounds = Some(WindowBounds {
                position: placement.position,
                width: placement.width,
                height: placement.height,
            });
        }

        let window = Arc::new(
            event_loop
                .create_window(attributes)
                .context("failed to create the application window")?,
        );
        // A window created normal is the better source for the restored bounds: it
        // is what un-maximize returns to, after any clamping to the minimum size, and
        // it gives a launch with no saved placement bounds to save at all. On
        // Wayland it has no position to give, so the restored one (none) stays.
        if !first.create_maximized() {
            let size = window.inner_size();
            if size.width > 0 && size.height > 0 {
                let position = window
                    .outer_position()
                    .ok()
                    .map(|position| (position.x, position.y))
                    .or_else(|| restore_bounds.and_then(|placement| placement.position));
                self.placement.last_windowed_bounds = Some(WindowBounds {
                    position,
                    width: size.width,
                    height: size.height,
                });
            }
        }
        reveal_startup_window(&window, first);
        Ok(window)
    }

    /// Startup phase 3: join the GPU bring-up, put a swapchain on the window, and
    /// build the egui renderer.
    ///
    /// The device and `sg_setup` already happened on their own thread, started from
    /// the first line of `main` (D8); what is left here is the swapchain, which needs
    /// the window. It also kills the white startup flash by presenting one black frame
    /// before any scene exists — the ordinary swapchain pass with nothing drawn into
    /// it, not a special case (§3.2).
    ///
    /// Every failure is fatal and reported as such: a blocked or broken graphics
    /// driver leaves the viewer with nothing to draw through, and so does a device
    /// lost at the very first present, whose window would never paint.
    fn create_startup_gpu(&mut self, window: &Window) -> anyhow::Result<(Gpu, EguiRenderer)> {
        let size = window.inner_size();
        let bring_up = self
            .gpu_bring_up
            .take()
            .context("the GPU bring-up was already consumed")?;
        let mut gpu = bring_up
            .attach(window, size.width, size.height)
            .context("failed to create the graphics device + swapchain")?;
        if let Some(mut frame) = gpu.begin_frame().context("the first frame failed")? {
            frame.begin_swapchain_pass();
            if let PresentStatus::DeviceLost { reason } = frame.finish(false) {
                return Err(GpuError::DeviceLost { reason }).context("the first frame failed");
            }
        }
        let egui_renderer = EguiRenderer::new().context("failed to create the egui renderer")?;
        Ok((gpu, egui_renderer))
    }

    /// Startup phase 4: wire the built pieces onto `self`, seed the UI's initial
    /// stats + capability gates, and arm the optional GPU profiler.
    fn init_shell(
        &mut self,
        event_loop: &ActiveEventLoop,
        window: Arc<Window>,
        renderer: Renderer,
        egui_ctx: egui::Context,
        gpu: Gpu,
        egui_renderer: EguiRenderer,
    ) {
        // Gate the Anti-Aliasing menu on the adapter's real MSAA support (the backend
        // leaf's `supported_sample_counts`, since sokol only reports MSAA as a yes/no
        // per format). IBL + AO stay enabled — every target the renderer supports has
        // the formats they need.
        let supported_counts = gpu.supported_msaa_counts();
        self.ui.capabilities.msaa_levels = MsaaSamples::ALL
            .into_iter()
            .filter(|level| supported_counts.contains(&level.sample_count()))
            .collect();
        // A remembered level can be one this adapter cannot do (the settings were
        // saved on another GPU): step down to the highest level it can, by the same
        // rule the Anti Aliasing panel's reset uses.
        self.ui.anti_aliasing.msaa = self
            .ui
            .capabilities
            .nearest_msaa(self.ui.anti_aliasing.msaa);

        self.ui.capabilities.overdraw = gpu.supports_overdraw();
        self.ui.about.info.renderer = gpu.backend_name().to_owned();
        log::info!("graphics: {} on {}", gpu.backend_name(), gpu.adapter_name());

        // Under `--tracy`, arm the GPU profiler. A normal launch never calls this, so
        // nothing profiling-related is ever built.
        if self.tracy_enabled {
            review_render::enable_tracy_gpu();
        }

        let egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            event_loop,
            Some(window.scale_factor() as f32),
            window.theme(),
            // The device's real limit, rather than the 16384 the D3D11 path assumed.
            Some(gpu.max_texture_size()),
        );

        self.renderer = Some(renderer);
        self.egui_ctx = Some(egui_ctx);
        self.egui_state = Some(egui_state);
        self.gpu = Some(gpu);
        self.egui_renderer = Some(egui_renderer);
        self.ui.stats = self.scene_model.stats;
        self.ui.bounds = self.scene_model.bounds;
        self.ui.uv_sets = self.scene_model.uv_set_labels();
        self.redraw.refresh_interval = monitor_refresh_interval(&window);
        self.window = Some(window);
    }

    /// The next model revision, from the counter shared by the source mesh and
    /// every processed Opt level. The renderer keys its mesh-buffer cache on this
    /// number alone, so revisions must be unique across *all* models it is ever
    /// handed — not merely increasing within one of them.
    fn next_model_revision(&mut self) -> u64 {
        self.model_revision_counter = self.model_revision_counter.saturating_add(1);
        self.model_revision_counter
    }
}

/// Startup phase 2: the renderer with its cameras seeded for the real window
/// size, the chrome bands and the remembered field of view and projection, so
/// the startup view matches what reset (`animate_camera_to_home`) produces
/// instead of the full-window default.
fn build_startup_renderer(
    window: &Window,
    fov_degrees: f32,
    projection: CameraProjection,
) -> Renderer {
    let mut renderer = Renderer::new(RendererConfig::default());
    // Before the home framing below, which fits the grid through this angle.
    renderer.set_camera_fov(fov_degrees.to_radians());
    let size = window.inner_size();
    if size.height > 0 {
        renderer.set_camera_aspect_ratio(size.width as f32 / size.height as f32);
        renderer.set_uv_aspect_ratio(size.width as f32 / size.height as f32);
        renderer.set_framing_area(
            startup_framing_area(size, window.scale_factor() as f32),
            projection,
        );
        renderer.reset_camera_to_home();
    }
    renderer
}

impl ApplicationHandler<UserEvent> for App {
    /// The loop's first turn is where the macOS menu bar is installed (D15), and
    /// the only place it can be: winit's `applicationDidFinishLaunching:` puts its
    /// own default menu up just before this, over anything set earlier. Its ⌘O / ⌘N
    /// accelerators intercept those chords before winit sees them, which is why
    /// they route to the same handlers `shortcuts.rs` reaches rather than to
    /// anything of their own.
    fn new_events(&mut self, _event_loop: &ActiveEventLoop, cause: StartCause) {
        if cause != StartCause::Init {
            return;
        }
        if let Some(proxy) = self.menu_proxy.take() {
            let workspaces = review_ui::WorkspaceMode::ALL.map(review_ui::workspace_name);
            self.menu_bar =
                review_shell_macos::install_menu_bar(APP_NAME, workspaces, move |command| {
                    // A closed event loop means the app is already exiting.
                    let _ = proxy.send_event(UserEvent::MenuCommand(command));
                });
        }
        self.suggest_cli_install();
    }

    /// Handle a message a worker thread posted back through the event loop
    /// (`events.rs`): the texture watcher and decoder, the model import, the Opt
    /// runs and export, native dialogs, macOS open-file and menu events, the
    /// update check, and the logger. Each is dispatched to the handler that owns
    /// its concern.
    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: UserEvent) {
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
            UserEvent::OpenPath(path) => self.open_model_from_path(&path),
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

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        };

        // A startup failure has no window to report itself in and, in a release
        // build (`windows_subsystem = "windows"`), no console either — so it is
        // held here and shown as a native dialog by `main`, once the loop has
        // returned. Opening it from inside this callback is exactly the re-entrant
        // modal D9 forbids.
        if let Err(error) = self.start(event_loop) {
            self.startup_error = Some(error);
            event_loop.exit();
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        // Clone the `Arc` so `self` stays free to mutate inside the match arms
        // (e.g. recording window bounds), rather than holding an immutable borrow
        // of `self.window` for the whole handler.
        let Some(window) = self.window.clone() else {
            return;
        };

        if window.id() != window_id {
            return;
        }

        let egui_response = self
            .egui_state
            .as_mut()
            .map(|egui_state| egui_state.on_window_event(&window, &event));

        // egui reports `repaint` for `RedrawRequested` itself; honoring that here
        // would make every frame schedule the next one, spinning the loop
        // uncapped. Only let *other* events (input, resize, …) request a repaint,
        // and route it through the paced flag so mouse-over/hover repaints are
        // capped to the monitor refresh rather than redrawn immediately.
        if egui_response
            .as_ref()
            .is_some_and(|response| response.repaint)
            && !matches!(event, WindowEvent::RedrawRequested)
        {
            self.redraw.requested = true;
        }

        // Whether the interface took this pointer event. A key goes to the
        // shortcuts either way: they ask what the interface needs it for.
        let egui_consumed = egui_response.is_some_and(|response| response.consumed);

        match event {
            WindowEvent::CloseRequested => {
                self.save_window_placement();
                event_loop.exit();
            }
            WindowEvent::RedrawRequested => {
                self.render();
            }
            WindowEvent::Moved(_) => {
                // Defer recording: a maximize delivers `Moved` before the window's
                // maximized flag is set, so sample in `about_to_wait` instead.
                self.placement.bounds_dirty = true;
            }
            WindowEvent::Resized(size) => self.handle_resized(size, &window),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                // The backend's business, and a no-op on Windows where the
                // swapchain's buffers *are* the window's pixels; on macOS it sets the
                // layer's `contentsScale`, without which a window dragged between
                // displays of different backing scale goes soft. A `Resized` follows,
                // which is what re-sizes the buffers.
                if let Some(gpu) = self.gpu.as_mut() {
                    gpu.set_scale_factor(scale_factor);
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.handle_mouse_input(state, button, egui_consumed);
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.handle_cursor_moved(position, &window)
            }
            WindowEvent::CursorLeft { .. } => {
                self.drag_mode = None;
                self.pending_drag = None;
                self.flycam.release_all();
                self.last_pointer_position = None;
                // A press the pointer carried out of the window is not a click,
                // and nothing is hovered once there is no pointer over the
                // viewport to hover with.
                self.click_press = None;
                self.hover_pending = None;
                self.set_hover(None);
            }
            WindowEvent::MouseWheel { delta, .. } => self.handle_mouse_wheel(delta, egui_consumed),
            WindowEvent::PinchGesture { delta, .. } => {
                self.handle_pinch_gesture(delta, egui_consumed);
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
            }
            WindowEvent::KeyboardInput { event, .. } => self.handle_keyboard_shortcut(&event),
            WindowEvent::DroppedFile(path) => self.handle_dropped_file(path),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.exit_requested {
            self.save_window_placement();
            event_loop.exit();
            return;
        }
        // Every file of a drop has been delivered by now, one event each.
        self.flush_dropped_files();
        self.sync_menu_bar();
        self.pace_next_frame(event_loop);
    }

    /// Every way out passes through here — the window's close button, the menu's
    /// Exit, and on macOS the menu bar's Quit — so it is where the settings are
    /// written.
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        // Every way out passes through here - including the macOS menu's Quit,
        // which never raises a close request - so the placement is saved here as
        // well as where a close is requested.
        self.save_window_placement();
        self.persist_settings();
        self.keep_audit_profile();
        self.keep_opt_stack();
        // Everything bound to the window system goes now, while it is still
        // connected. `run_app` consumes the event loop, which closes winit's
        // connection before `App` drops, and on Wayland both the egui-winit state's
        // clipboard (a worker thread speaking the protocol) and the Vulkan swapchain
        // on the window's surface send requests as they are destroyed: left until
        // then, either crashed the exit on a dead connection. The `Gpu` shuts
        // sokol_gfx down as it drops, so every other GPU-holding field's `Drop` finds
        // `sg::isvalid()` false and does nothing — the guard the field order below
        // already leans on. Nothing reads any of the three after this.
        self.egui_state = None;
        self.gpu = None;
        self.window = None;
        log::info!("exiting");
    }
}

/// Report a failure that stopped the viewer from starting, in the only channel a
/// shipped build has: a native modal dialog. A release build is a windows-subsystem
/// binary with no console, so a panic or a returned `Err` would end the process
/// with no diagnostic at all — the symptom being an icon that bounces and nothing
/// opening. The whole `anyhow` chain is shown (`{:#}`), so the dialog names both
/// the stage that failed and the underlying cause.
///
/// Called from `main` **after** `run_app` returns, never from a winit callback —
/// unlike the file dialogs in `dialog.rs` this one legitimately blocks, because at
/// that point there is nothing left for it to block.
fn report_startup_failure(error: &anyhow::Error) {
    let detail = format!("{error:#}");
    log::error!("startup failed: {detail}");
    show_fatal(&keys::app_window::startup_failed(APP_NAME), &detail);
}

/// Say in a native box why there is no viewer any more: `words` for whoever was using
/// it, then the `detail` a bug report quotes. Blocks until it is closed, so it is for
/// `main` alone, after the event loop has returned.
fn show_fatal(words: &str, detail: &str) {
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title(keys::app_window::fatal_title(APP_NAME))
        .set_description(format!("{words}\n\n{detail}"))
        .show();
}
