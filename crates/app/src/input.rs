//! Window-input routing: the per-event handlers `window_event` dispatches to.
//!
//! Split out of `main.rs` so the `ApplicationHandler::window_event` match stays a
//! thin dispatcher and each gesture's logic is a shallow, named method (rather than
//! one deeply nested match). Data still flows one way: these mutate `App`'s camera /
//! drag state and request redraws, never the renderer's internals beyond its public
//! camera API (invariant 2).

use std::time::Instant;

use glam::Vec2;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase};
use winit::window::Window;

use review_render::FramingArea;
use review_render::gesture::{
    DRAG_ZOOM_SENSITIVITY, PINCH_ZOOM_STEP, WHEEL_LINE_ZOOM_STEP, WHEEL_PIXELS_PER_ZOOM_STEP,
};
use review_ui::theme::size;
use review_ui::{OptLayout, WorkspaceMode};

use crate::App;
use crate::pointer::{Drag, DragMode, Press, ViewCamera};
use crate::window_state::monitor_refresh_interval;

impl App {
    /// A window resize: re-derive the monitor frame cap (a resize may follow a move
    /// to another monitor), flag the windowed bounds for a deferred resample, update
    /// the camera aspect ratios, and resize the swapchain. The framing area follows
    /// on the redraw this requests (`sync_framing_area`), once the chrome has been
    /// laid out at the new size.
    pub(crate) fn handle_resized(&mut self, size: PhysicalSize<u32>, window: &Window) {
        self.redraw.refresh_interval = monitor_refresh_interval(window);
        // Defer recording to `about_to_wait`: a maximize resize lands before winit's
        // maximized flag is set, so sampling here would store maximized geometry.
        self.placement.bounds_dirty = true;

        if let Some(renderer) = self.renderer.as_mut()
            && size.height > 0
        {
            let aspect = size.width as f32 / size.height as f32;
            renderer.set_camera_aspect_ratio(aspect);
            renderer.set_uv_aspect_ratio(aspect);
        }

        // Infallible: a zero size (a minimized window) is remembered and the frame
        // skipped, and a backend resize that fails leaves the old buffers for the next
        // frame to draw into. Neither is anything this handler could act on, which is
        // why the swapchain resize stopped returning a `Result` in the sokol port.
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.resize(size.width, size.height);
        }

        window.request_redraw();
    }

    /// A mouse-button press/release: drag-mode selection (orbit/look/pan/zoom
    /// depending on workspace and modifiers) and the double-click, which
    /// opens a file on the empty start state and frames the view after it.
    /// `egui_consumed` is whether egui claimed this event.
    pub(crate) fn handle_mouse_input(
        &mut self,
        state: ElementState,
        button: MouseButton,
        egui_consumed: bool,
    ) {
        if state == ElementState::Released {
            // A press that never moved is a click, and in Select mode a click
            // picks. Read before the drag is let go of: it is what says egui did
            // *not* take the press — one it grabbed leaves no drag, and must not
            // also select something under the panel the user was actually dragging.
            let unclaimed = self.pointer.is_held();
            let click = (button == MouseButton::Left)
                .then(|| self.pointer.press.take())
                .flatten();

            self.end_drag();

            if let Some(Press { position, double }) = click
                && unclaimed
            {
                // The primary modifier is Cmd on macOS, which is `app`'s own
                // distinction to make (`primary_held`) rather than one to read
                // back out of egui.
                let mode = review_ui::SelectMode::new(
                    crate::shortcuts::primary_held(self.modifiers),
                    self.modifiers.shift_key(),
                );
                self.pick_click(position, mode);
                // On the release, so a second press that turns into a drag goes on
                // orbiting. After the pick, which in Select mode has let go of the
                // selection: what is left is what `F` would frame now.
                if double && self.modifiers.is_empty() && self.frames_at(position) {
                    self.frame_view();
                }
            }
            return;
        }

        if egui_consumed {
            return;
        }
        let Some(camera) = self.camera_at(self.pointer.position) else {
            return;
        };
        if button == MouseButton::Left {
            let double = (self.pointer.position)
                .is_some_and(|position| self.pointer.pressed(position, Instant::now()));
            // Only on the empty start state: a skeleton with no mesh has no vertices
            // either, and a double-click there is a click on the model.
            if double && self.scene.model.is_empty() {
                self.open_model_from_dialog();
                self.pointer.end_drag();
                return;
            }
        }
        if let Some(mode) = DragMode::of(button, self.modifiers, camera.is_flat()) {
            self.pointer.proposed = Some(Drag { mode, camera });
        }
    }

    /// Whether a double-click at `position` frames the view: anywhere on the UV
    /// workspace's sheet, as on the Tex canvas, and where nothing is drawn in the
    /// scene. Only in a view `F` frames, which a split's second camera is not.
    fn frames_at(&mut self, position: Vec2) -> bool {
        match self.camera_at(Some(position)) {
            Some(ViewCamera::Uv) => true,
            Some(ViewCamera::Scene) => self.is_empty_at(position),
            _ => false,
        }
    }

    /// Let go of the camera, because the button came up or its release may never be
    /// heard of: a window that is no longer the active one loses the pointer to
    /// whatever took its place (Alt+Tab during a drag), and a drag left live would
    /// turn the camera with no button down.
    ///
    /// A flight lives only as long as the drag that armed it: a movement key still
    /// down now must not arm the next one.
    pub(crate) fn end_drag(&mut self) {
        self.pointer.end_drag();
        self.flycam.release_all();
    }

    /// The pointer left the window: nothing is hovered any more.
    ///
    /// A drag goes on, though ([`Pointer::leave`]): the moves out there and the
    /// release still arrive. winit reports the pointer as having left all the same,
    /// on Windows the moment it crosses the edge (`WM_MOUSEMOVE` in winit 0.30's
    /// Windows event loop, whose `SetCapture` is what keeps them coming).
    ///
    /// [`Pointer::leave`]: crate::pointer::Pointer::leave
    pub(crate) fn handle_pointer_left(&mut self) {
        self.pointer.leave();
        self.set_hover(None);
    }

    /// Turn the press a frame ago into a live camera drag, unless egui took it.
    ///
    /// A press cannot be judged as it arrives. `egui_winit` answers "did egui
    /// claim this?" out of the *previous* frame's layout, and a resize handle is
    /// exactly where that answer is wrong: egui straddles a panel's or a window's
    /// grab zone across its edge, so the outer half of it sits over what the last
    /// frame still considered free viewport. The press came back unclaimed, armed
    /// an orbit, and the scene then spun under the reader for the whole of the
    /// resize - the drag itself going to egui, its motion going to the camera as
    /// well.
    ///
    /// So a press only *proposes* a drag ([`Pointer::proposed`]), and this runs
    /// once the egui pass that resolves it has: if egui grabbed a widget with it,
    /// the proposal is dropped, otherwise it becomes the live drag. The cost is a
    /// frame of latency on starting an orbit, which is inside the redraw pacing
    /// interval and so not something a hand can feel.
    ///
    /// `egui_is_using_pointer` and not `egui_wants_pointer_input`: the question
    /// here is only whether egui *grabbed* something - merely hovering an area was
    /// already answered - correctly - when the press arrived.
    ///
    /// [`Pointer::proposed`]: crate::pointer::Pointer::proposed
    pub(crate) fn settle_pending_drag(&mut self, egui_ctx: &egui::Context) {
        let Some(drag) = self.pointer.proposed.take() else {
            return;
        };
        if !egui_ctx.egui_is_using_pointer() {
            self.pointer.drag = Some(drag);
        }
    }

    /// Pointer motion: drive the active drag (orbit/look/pan/zoom, 2D in UV mode) and
    /// record the new pointer position for the next delta. `size` is the window's.
    pub(crate) fn handle_cursor_moved(
        &mut self,
        position: PhysicalPosition<f64>,
        size: PhysicalSize<u32>,
    ) {
        let current = Vec2::new(position.x as f32, position.y as f32);

        let last = self.pointer.move_to(current);
        // Hovering previews what a click would pick. Not while a drag is live —
        // the pointer is driving the camera then, and whatever it sweeps over is
        // not being pointed at.
        if self.picking_enabled() && !self.pointer.is_held() {
            self.pointer.hover = Some(current);
        }
        if let (Some(last), Some(drag)) = (last, self.pointer.drag) {
            let window = Vec2::new(size.width as f32, size.height as f32);
            self.move_camera(drag, current - last, window);
        }
    }

    /// Move `drag`'s camera by a pointer (or two-finger) motion of `delta` pixels in
    /// a window of `window`. The Camera panel's Orbit Speed is the 3D cameras' alone,
    /// which are the only ones that turn.
    fn move_camera(&mut self, drag: Drag, delta: Vec2, window: Vec2) {
        let Drag { mode, camera } = drag;
        let turn = delta * self.ui.camera.orbit_speed;
        // A pan is scaled by the view it happens in, so in a split it covers the
        // same world distance as one across a half-width window rather than a full
        // one.
        let view = self.split_halves().map_or(window, |[(_, half), _]| half);
        let right = camera == ViewCamera::OptRight;
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        match mode {
            DragMode::Orbit if right => renderer.orbit_opt_camera(turn),
            DragMode::Orbit => renderer.orbit_camera(turn),
            DragMode::Look if right => renderer.look_opt_camera(turn),
            DragMode::Look => renderer.look_camera(turn),
            DragMode::Pan => match camera {
                ViewCamera::Scene => renderer.pan_camera(delta, view),
                ViewCamera::OptRight => renderer.pan_opt_camera(delta, view),
                ViewCamera::OptUv => renderer.pan_opt_uv_camera(delta, view),
                ViewCamera::AudUv => renderer.pan_aud_uv_camera(delta, view),
                ViewCamera::Uv => renderer.pan_uv_camera(delta, view),
            },
            // Pointer down (positive screen delta) zooms in, up zooms out —
            // matching the wheel's positive-is-in sign.
            DragMode::Zoom => {
                self.zoom_camera(camera, delta.y * DRAG_ZOOM_SENSITIVITY);
                return;
            }
        }
        self.camera_moved();
    }

    /// Apply `amount` zoom steps to `camera`. The Camera panel's Zoom Speed is the
    /// 3D cameras'; the 2D UV ones keep their own step.
    fn zoom_camera(&mut self, camera: ViewCamera, amount: f32) {
        let zoom_3d = amount * self.ui.camera.zoom_speed;
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        match camera {
            ViewCamera::Scene => renderer.zoom_camera(zoom_3d),
            ViewCamera::OptRight => renderer.zoom_opt_camera(zoom_3d),
            ViewCamera::OptUv => renderer.zoom_opt_uv_camera(amount),
            ViewCamera::AudUv => renderer.zoom_aud_uv_camera(amount),
            ViewCamera::Uv => renderer.zoom_uv_camera(amount),
        }
        self.camera_moved();
    }

    /// A gesture has moved a camera: with the Opt views synced the right one follows
    /// the left, so dragging either moves both.
    fn camera_moved(&mut self) {
        if self.opt_cameras_synced()
            && let Some(renderer) = self.renderer.as_mut()
        {
            renderer.sync_opt_camera();
        }
        self.redraw.requested = true;
    }

    /// Hand the renderer where framing should put the model, from the chrome this
    /// frame's egui pass has just laid out. Every frame rather than on a resize: a
    /// side panel can be dragged wider or closed at any time, and the next `F`
    /// has to see it.
    pub(crate) fn sync_framing_area(&mut self, egui_ctx: &egui::Context) {
        // Only the scene workspaces measure a viewport. Outside them the last
        // one stands, which is the layout a model loaded from there is framed for.
        if !self.ui.mode.is_scene() {
            return;
        }
        let Some(viewport) = self.ui.scene_viewport else {
            return;
        };
        let area = framing_area(egui_ctx.content_rect(), viewport, self.scene_is_split());
        let projection = self.ui.projection_mode.into();
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.set_framing_area(area, projection);
        }
    }

    /// Whether the scene is drawn as two views side by side — the Opt split or
    /// UV view, or the Aud split while a UV finding is focused — rather than one
    /// across the window. The same tests [`Self::opt_split_halves`] and
    /// [`Self::aud_split_halves`] make.
    fn scene_is_split(&self) -> bool {
        match self.ui.mode {
            WorkspaceMode::Opt => matches!(self.ui.opt.layout, OptLayout::Split | OptLayout::Uv),
            WorkspaceMode::Aud => self.ui.aud.split(),
            _ => false,
        }
    }

    /// Whether the Opt workspace's second camera follows the first: always,
    /// but in a split with camera sync off. The overlay and the UV view draw
    /// through one 3D camera only. False in every other workspace.
    pub(crate) fn opt_cameras_synced(&self) -> bool {
        self.ui.mode == WorkspaceMode::Opt
            && (self.ui.opt.layout != OptLayout::Split || self.ui.opt.camera_sync)
    }

    /// The camera a gesture at `position` moves: the one drawing the view it is in.
    /// `None` in the Texture workspace, whose canvas pans and zooms inside egui, so a
    /// gesture that gets past it must not move the 3D camera behind it.
    fn camera_at(&self, position: Option<Vec2>) -> Option<ViewCamera> {
        // The 3D half is a split's left one, and all there is of a single view.
        let in_right_half = || match (position, self.split_halves()) {
            (Some(position), Some([_, (right, _)])) => position.x >= right.x,
            _ => false,
        };
        Some(match self.ui.mode {
            WorkspaceMode::Texture => return None,
            WorkspaceMode::Uv => ViewCamera::Uv,
            WorkspaceMode::Opt if in_right_half() => match self.ui.opt.layout {
                OptLayout::Uv => ViewCamera::OptUv,
                // Synced, either half moves the one camera both follow.
                _ if self.opt_cameras_synced() => ViewCamera::Scene,
                _ => ViewCamera::OptRight,
            },
            WorkspaceMode::Aud if in_right_half() => ViewCamera::AudUv,
            WorkspaceMode::ThreeD | WorkspaceMode::Opt | WorkspaceMode::Aud => ViewCamera::Scene,
        })
    }

    /// The split's two views, left then right, each as `(top-left, size)` in the
    /// physical pixels a pointer position is measured in; `None` while the scene
    /// is one view ([`Self::scene_is_split`]).
    ///
    /// The renderer lays the split out inside the chrome-free scene area rather
    /// than across the whole window, so the halves are `ui`'s
    /// [`review_ui::split_halves`] of *that* rect — the same call the divider and
    /// the dimension labels make. Deriving them from the window instead would put
    /// the pointer in the wrong view for every pixel between the two centres.
    fn split_halves(&self) -> Option<[(Vec2, Vec2); 2]> {
        if !self.scene_is_split() {
            return None;
        }
        let rect = self.ui.scene_viewport?;
        Some(halves_in_pixels(rect, self.pixels_per_point()))
    }

    /// The Opt split's two views, as [`Self::split_halves`]; `None` outside the
    /// Opt split layout.
    pub(crate) fn opt_split_halves(&self) -> Option<[(Vec2, Vec2); 2]> {
        (self.ui.mode == WorkspaceMode::Opt)
            .then(|| self.split_halves())
            .flatten()
    }

    /// The Aud split's two halves (the model, then its UV layout), as
    /// [`Self::split_halves`]; `None` when Aud is not split.
    pub(crate) fn aud_split_halves(&self) -> Option<[(Vec2, Vec2); 2]> {
        (self.ui.mode == WorkspaceMode::Aud)
            .then(|| self.split_halves())
            .flatten()
    }

    /// How many physical pixels one egui point covers: the factor the chrome was
    /// last laid out at, and so the one a size it measured in points converts by.
    ///
    /// egui's own, not the window's scale factor. The two differ as soon as egui's
    /// Ctrl +/- zoom (on by default) has been used, and the renderer places the
    /// split with egui's (`frame.rs`); a pointer judged by the window's would land
    /// in the wrong half after a zoom.
    pub(crate) fn pixels_per_point(&self) -> f32 {
        match (self.egui_ctx.as_ref(), self.window.as_ref()) {
            (Some(ctx), _) => ctx.pixels_per_point(),
            // Before egui exists nothing has been measured in points anyway.
            (None, Some(window)) => window.scale_factor() as f32,
            (None, None) => 1.0,
        }
    }

    /// A scroll event, unless egui claimed it: a wheel zooms the active (2D UV or 3D)
    /// camera, and two fingers on a trackpad pan it (`docs/ARCHITECTURE.md`, Platform
    /// decisions D16). A wheel's line deltas and a smooth-scrolling one's pixel deltas
    /// are normalized to one zoom step. `size` is the window's.
    pub(crate) fn handle_mouse_wheel(
        &mut self,
        delta: MouseScrollDelta,
        phase: TouchPhase,
        egui_consumed: bool,
        size: PhysicalSize<u32>,
    ) {
        let fingers = self.pointer.scrolled_by_fingers(delta, phase);
        // The Tex canvas pans and zooms inside egui, which keeps the difference to
        // itself.
        self.ui.texture_view.finger_scroll = fingers;
        if egui_consumed {
            return;
        }
        let amount = match delta {
            MouseScrollDelta::LineDelta(_, y) => y * WHEEL_LINE_ZOOM_STEP,
            MouseScrollDelta::PixelDelta(pos) => pos.y as f32 / WHEEL_PIXELS_PER_ZOOM_STEP,
        };
        // While the look drag is up the wheel sets how fast the flycam moves
        // rather than dollying the camera — where both Unity and Unreal put it.
        if self.adjust_fly_speed(amount) {
            return;
        }
        if fingers && let MouseScrollDelta::PixelDelta(moved) = delta {
            // Already signed as the content should move, by the system's own
            // scroll-direction setting, which is also how a pan drag is.
            let moved = Vec2::new(moved.x as f32, moved.y as f32);
            if let Some(camera) = self.camera_at(self.pointer.position) {
                let mode = DragMode::Pan;
                let window = Vec2::new(size.width as f32, size.height as f32);
                self.move_camera(Drag { mode, camera }, moved, window);
            }
            return;
        }
        self.zoom_active_camera(amount);
    }

    /// A trackpad pinch: zoom the active camera, exactly as the wheel does
    /// (`docs/ARCHITECTURE.md`, Platform decisions D16). macOS only in practice —
    /// winit reports `PinchGesture` nowhere else — but routed unconditionally,
    /// because which gestures a platform sends is winit's business and not
    /// something to `cfg` on here.
    ///
    /// `delta` is a *scale fraction* per event (roughly ±0.01–0.05 as the fingers
    /// move), not a pixel count, so it gets its own sensitivity rather than the
    /// wheel's. It is filtered for finiteness before it reaches the camera: a NaN
    /// would propagate straight into the orbit distance and leave the model
    /// permanently gone with nothing to show why.
    pub(crate) fn handle_pinch_gesture(&mut self, delta: f64, egui_consumed: bool) {
        if egui_consumed || !delta.is_finite() {
            return;
        }
        self.zoom_active_camera(delta as f32 * PINCH_ZOOM_STEP);
    }

    /// Apply `amount` zoom steps to the camera under the pointer. Shared by the wheel
    /// and the pinch, which (like a two-finger pan) have no press to anchor them to a
    /// view as a drag does: hovering is the natural way to say which one you mean.
    fn zoom_active_camera(&mut self, amount: f32) {
        if let Some(camera) = self.camera_at(self.pointer.position) {
            self.zoom_camera(camera, amount);
        }
    }
}

/// Where framing puts the model, from the chrome as a frame's egui pass laid it
/// out: `screen` is the whole window and `viewport` the part of it no chrome
/// covers, both in egui points.
///
/// A single view is drawn across the whole window with the toolbar, status bar
/// and side panels painted over its edges, so the model goes in the part they
/// leave. Width used to be left unconstrained, which is what put a wide model's
/// sides under the Outliner and Inspector. A split draws each view into its own
/// half of `viewport` (the renderer's `SceneViewport`) — nothing covers it, but
/// it is half as wide, and a fit at the window's shape overflowed both sides.
pub(crate) fn framing_area(screen: egui::Rect, viewport: egui::Rect, split: bool) -> FramingArea {
    if split {
        let (left, _) = review_ui::split_halves(viewport);
        return FramingArea::whole(left.width() / left.height().max(1.0));
    }
    let size = screen.size().max(egui::vec2(1.0, 1.0));
    let fraction = |point: egui::Pos2| {
        Vec2::new(
            (point.x - screen.left()) / size.x,
            (point.y - screen.top()) / size.y,
        )
    };
    FramingArea {
        aspect_ratio: size.x / size.y,
        visible_min: fraction(viewport.min),
        visible_max: fraction(viewport.max),
    }
}

/// `ui`'s [`review_ui::split_halves`] of `rect` (egui points), each half as
/// `(top-left, size)` in physical pixels at `pixels_per_point`.
fn halves_in_pixels(rect: egui::Rect, pixels_per_point: f32) -> [(Vec2, Vec2); 2] {
    let physical = |half: egui::Rect| {
        (
            Vec2::new(half.left(), half.top()) * pixels_per_point,
            Vec2::new(half.width(), half.height()) * pixels_per_point,
        )
    };
    let (left, right) = review_ui::split_halves(rect);
    [physical(left), physical(right)]
}

/// [`framing_area`] for the startup view, framed before egui's first pass has
/// measured anything. The toolbar and status bar are fixed tokens and can be
/// kept clear already; the side panels are measured once drawn, and the first
/// frame replaces this.
///
/// The window is converted to points to match the tokens: the chrome is a fixed
/// number of points, so it takes a *larger* share of a HiDPI window, which has
/// fewer points for the same pixels. That is the whole point — the bands stay one
/// apparent size on screen.
pub(crate) fn startup_framing_area(size: PhysicalSize<u32>, scale_factor: f32) -> FramingArea {
    // A degenerate scale (a window that reports 0, or worse) means "unknown", not
    // "infinitely dense": fall back to 1:1 rather than dividing the size up.
    let scale = if scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let screen = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(size.width as f32, size.height as f32) / scale,
    );
    let viewport = egui::Rect::from_x_y_ranges(
        screen.x_range(),
        size::TOOLBAR_HEIGHT..=screen.bottom() - size::STATUS_BAR_HEIGHT,
    );
    // A window shorter than its own chrome has no band left to frame into.
    let viewport = if viewport.height() > 0.0 {
        viewport
    } else {
        screen
    };
    framing_area(screen, viewport, false)
}

#[cfg(test)]
mod tests {
    use glam::Vec2;
    use review_ui::theme::size;
    use review_ui::{OptLayout, WorkspaceMode};
    use winit::dpi::{PhysicalPosition, PhysicalSize};
    use winit::event::{ElementState, MouseButton};

    use super::{framing_area, halves_in_pixels, startup_framing_area};
    use crate::App;
    use crate::pointer::ViewCamera;
    use crate::test_scene::viewer;

    /// Move the pointer to `x`, in a window 1600 wide, and say how far that turned
    /// the camera.
    fn turned_by_moving_to(app: &mut App, x: f64) -> f32 {
        let yaw = |app: &App| app.renderer.as_ref().expect("a renderer").camera.yaw;
        let before = yaw(app);
        app.handle_cursor_moved(
            PhysicalPosition::new(x, 450.0),
            PhysicalSize::new(1600, 900),
        );
        yaw(app) - before
    }

    /// A viewer with the left button pressed on the viewport and held.
    fn dragging() -> App {
        let mut app = viewer();
        turned_by_moving_to(&mut app, 1500.0);
        app.handle_mouse_input(ElementState::Pressed, MouseButton::Left, false);
        app.settle_pending_drag(&egui::Context::default());
        app
    }

    /// The pointer of a drag may cross the window's edge, on its way back in or to be
    /// let go of out there.
    #[test]
    fn a_drag_goes_on_outside_the_window() {
        let mut app = dragging();
        app.handle_pointer_left();
        assert_ne!(turned_by_moving_to(&mut app, 1700.0), 0.0);
        app.handle_mouse_input(ElementState::Released, MouseButton::Left, false);
        assert_eq!(turned_by_moving_to(&mut app, 1800.0), 0.0);
    }

    /// Alt+Tab, say: another window hears the button come up.
    #[test]
    fn a_drag_ends_when_another_window_takes_over() {
        let mut app = dragging();
        app.handle_pointer_left();
        app.end_drag();
        assert_eq!(turned_by_moving_to(&mut app, 1400.0), 0.0);
    }

    /// With no button down there is no pointer until it comes back.
    #[test]
    fn a_pointer_that_left_is_nowhere() {
        let mut app = viewer();
        turned_by_moving_to(&mut app, 1500.0);
        app.handle_pointer_left();
        assert_eq!(app.pointer.position, None);
    }

    /// A viewer in the Opt workspace, its two views side by side below `x` 800 and
    /// from there on.
    fn split() -> App {
        let mut app = viewer();
        app.ui.mode = WorkspaceMode::Opt;
        app.ui.opt.layout = OptLayout::Split;
        app.ui.scene_viewport = Some(rect(0.0, 0.0, 1600.0, 900.0));
        app
    }

    /// A gesture moves the camera that draws what is under the pointer.
    #[test]
    fn a_gesture_moves_the_view_it_is_made_in() {
        let mut app = split();
        let (left, right) = (Some(Vec2::new(10.0, 10.0)), Some(Vec2::new(1500.0, 10.0)));
        app.ui.opt.camera_sync = false;
        assert_eq!(app.camera_at(left), Some(ViewCamera::Scene));
        assert_eq!(app.camera_at(right), Some(ViewCamera::OptRight));
        app.ui.opt.camera_sync = true;
        assert_eq!(app.camera_at(right), Some(ViewCamera::Scene));
        app.ui.opt.layout = OptLayout::Uv;
        assert_eq!(app.camera_at(left), Some(ViewCamera::Scene));
        assert_eq!(app.camera_at(right), Some(ViewCamera::OptUv));
        app.ui.opt.layout = OptLayout::Overlay;
        assert_eq!(app.camera_at(right), Some(ViewCamera::Scene));

        for (mode, camera) in [
            (WorkspaceMode::ThreeD, Some(ViewCamera::Scene)),
            (WorkspaceMode::Uv, Some(ViewCamera::Uv)),
            (WorkspaceMode::Texture, None),
        ] {
            app.ui.mode = mode;
            assert_eq!(app.camera_at(right), camera, "{mode:?}");
        }
    }

    /// A drag that wanders over the divider goes on turning the view it began in.
    #[test]
    fn a_drag_keeps_the_camera_it_began_with() {
        let mut app = split();
        app.ui.opt.camera_sync = false;
        turned_by_moving_to(&mut app, 1500.0);
        app.handle_mouse_input(ElementState::Pressed, MouseButton::Left, false);
        app.settle_pending_drag(&egui::Context::default());
        let yaw = |app: &App| app.renderer.as_ref().expect("a renderer").opt_camera.yaw;
        let before = yaw(&app);
        turned_by_moving_to(&mut app, 700.0);
        let crossed = yaw(&app);
        assert_ne!(crossed, before);
        assert_eq!(turned_by_moving_to(&mut app, 100.0), 0.0, "the left view");
        assert_ne!(yaw(&app), crossed);
    }

    fn rect(left: f32, top: f32, right: f32, bottom: f32) -> egui::Rect {
        egui::Rect::from_min_max(egui::pos2(left, top), egui::pos2(right, bottom))
    }

    /// The halves a pointer is tested against scale by the factor the rect was
    /// measured at — egui's, zoom included — so they move with the chrome when
    /// it is zoomed rather than staying where the window's scale would put them.
    #[test]
    fn split_halves_follow_the_chrome_zoom() {
        let viewport = rect(100.0, 20.0, 500.0, 300.0);
        let [left, right] = halves_in_pixels(viewport, 1.0);
        let [zoomed_left, zoomed_right] = halves_in_pixels(viewport, 1.5);
        assert_eq!(zoomed_left.0, left.0 * 1.5);
        assert_eq!(zoomed_right.0, right.0 * 1.5);
        assert_eq!(zoomed_right.1, right.1 * 1.5);
        assert!(right.0.x > left.0.x, "the second half is the right one");
    }

    /// A single view keeps the model out from under every panel, and the
    /// uncovered part need not be centred in the window: closing the Inspector
    /// alone moves it right.
    #[test]
    fn a_single_view_frames_into_what_the_panels_leave() {
        let screen = rect(0.0, 0.0, 1600.0, 900.0);
        let area = framing_area(screen, rect(300.0, 48.0, 1600.0, 858.0), false);
        assert_eq!(area.aspect_ratio, 1600.0 / 900.0);
        assert_eq!(area.visible_min, Vec2::new(300.0 / 1600.0, 48.0 / 900.0));
        assert_eq!(area.visible_max, Vec2::new(1.0, 858.0 / 900.0));
    }

    /// Each half of a split is an image of its own, uncovered and half as wide
    /// as the area it divides — not the window's shape.
    #[test]
    fn a_split_frames_into_one_half_at_its_own_shape() {
        let screen = rect(0.0, 0.0, 1600.0, 900.0);
        let area = framing_area(screen, rect(300.0, 48.0, 1300.0, 858.0), true);
        assert_eq!(area.aspect_ratio, 500.0 / 810.0);
        assert_eq!(area.visible_min, Vec2::ZERO);
        assert_eq!(area.visible_max, Vec2::ONE);
    }

    /// The chrome is a fixed number of *points*, so it reserves a bigger fraction
    /// of a HiDPI window: the same 1000 physical pixels are 1000 points at 100%
    /// but only 500 at 200%, and a band that keeps one apparent size on screen has
    /// to eat twice the share of them. Derived from the tokens rather than written
    /// out, so retuning a band can't silently invalidate the expectation.
    #[test]
    fn the_startup_area_keeps_the_bands_clear_in_points() {
        let unscaled = startup_framing_area(PhysicalSize::new(1600, 1000), 1.0);
        let scaled = startup_framing_area(PhysicalSize::new(1600, 1000), 2.0);
        assert!((unscaled.visible_min.y - size::TOOLBAR_HEIGHT / 1000.0).abs() < 1e-6);
        assert!((unscaled.visible_max.y - (1.0 - size::STATUS_BAR_HEIGHT / 1000.0)).abs() < 1e-6);
        assert!((scaled.visible_min.y - size::TOOLBAR_HEIGHT / 500.0).abs() < 1e-6);
        assert_eq!((unscaled.visible_min.x, unscaled.visible_max.x), (0.0, 1.0));
        assert_eq!(unscaled.aspect_ratio, 1.6);
    }

    /// A window shorter than its own chrome has no band left to frame into, so it
    /// frames against the whole window rather than an empty or inverted one. A
    /// degenerate scale factor falls back to 1:1 rather than inflating the size.
    #[test]
    fn a_window_shorter_than_the_chrome_frames_whole() {
        let short = review_ui::theme::chrome_height() as u32 - 1;
        for scale in [1.0, 0.0] {
            let area = startup_framing_area(PhysicalSize::new(800, short), scale);
            assert_eq!(
                (area.visible_min, area.visible_max),
                (Vec2::ZERO, Vec2::ONE)
            );
        }
    }
}
