//! What the pointer is doing in the viewport: where it is, the button held there,
//! and whether that is a click, a double-click or a drag.
//!
//! Which camera a drag moves is decided when the button goes down and kept in the
//! [`Drag`], so one that wanders over a split's divider goes on moving the camera
//! it began with. The moves themselves are in `input.rs`, and what a click picks is
//! in `pick.rs`.

use std::time::{Duration, Instant};

use glam::Vec2;
use winit::event::{MouseButton, MouseScrollDelta, TouchPhase};
use winit::keyboard::ModifiersState;

/// How far the pointer may move between press and release and still count as a
/// click rather than a drag. Generous enough to absorb the shake of clicking a
/// mouse, tight enough that a deliberate orbit never selects anything.
const CLICK_MAX_DISTANCE_PX: f32 = 4.0;

/// A second primary click counts as a double-click only within this interval…
const DOUBLE_CLICK_MAX_INTERVAL: Duration = Duration::from_millis(450);
/// …and only if the pointer stayed within this many physical pixels of the first.
const DOUBLE_CLICK_MAX_DISTANCE_PX: f32 = 6.0;

/// What a drag does to its camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DragMode {
    Orbit,
    /// Turn the camera in place (the right-button drag Unity and Unreal bind).
    /// Also what arms the WASD/QE flycam — see `flycam.rs`.
    Look,
    Pan,
    Zoom,
}

impl DragMode {
    /// What dragging `button` does, over a 2D view (`flat`) or the 3D scene.
    ///
    /// A 2D view is pan and zoom only: LMB pans, RMB zooms (down = in). In 3D the
    /// LMB orbits, the MMB pans, and the RMB looks around — which, while it is held,
    /// arms the flycam, the gesture Unity and Unreal both bind. Alt+RMB zooms, and
    /// Shift+RMB pans, because the middle button is not one every pointing device
    /// has (a Mac trackpad has none).
    pub(crate) fn of(button: MouseButton, modifiers: ModifiersState, flat: bool) -> Option<Self> {
        match button {
            MouseButton::Left if flat => Some(Self::Pan),
            MouseButton::Left => Some(Self::Orbit),
            MouseButton::Right if flat || modifiers.alt_key() => Some(Self::Zoom),
            MouseButton::Right if modifiers.shift_key() => Some(Self::Pan),
            MouseButton::Right => Some(Self::Look),
            MouseButton::Middle => Some(Self::Pan),
            _ => None,
        }
    }
}

/// The cameras a gesture in the viewport can move, one for each view it can be
/// made in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewCamera {
    /// The 3D scene's: a single view's, and the left half's of a split.
    Scene,
    /// The right half's of an Opt split whose cameras are not synced.
    OptRight,
    /// The UV layout's in the Opt UV view.
    OptUv,
    /// The UV layout's in the Aud split.
    AudUv,
    /// The UV workspace's.
    Uv,
}

impl ViewCamera {
    /// Whether it looks at a flat layout, which is panned and zoomed but never
    /// turned.
    pub(crate) fn is_flat(self) -> bool {
        matches!(self, Self::OptUv | Self::AudUv | Self::Uv)
    }
}

/// A button held in the viewport: what moving the pointer does, and to which camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Drag {
    pub(crate) mode: DragMode,
    pub(crate) camera: ViewCamera,
}

/// The left button down in the viewport, while a click could still come of it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Press {
    pub(crate) position: Vec2,
    /// Whether it is the second of a double-click.
    pub(crate) double: bool,
}

/// The pointer, as the window's events have it so far. Positions are physical
/// pixels from the window's top left corner.
#[derive(Debug, Default)]
pub(crate) struct Pointer {
    /// Where it is, or `None` while it is outside the window with no button down.
    pub(crate) position: Option<Vec2>,
    /// The drag moving a camera.
    pub(crate) drag: Option<Drag>,
    /// A press that has not yet been confirmed as the viewer's to act on.
    ///
    /// `egui_winit` answers "did egui claim this press?" from the layout of the
    /// *previous* frame, and a resize handle is precisely where that answer is
    /// wrong — see `App::settle_pending_drag`, which turns one of these into
    /// [`Self::drag`] a frame later, or drops it.
    pub(crate) proposed: Option<Drag>,
    /// Where the left button went down, while a click could still come of it.
    /// Dropped as soon as the pointer moves far enough to be a drag, which is what
    /// lets the same button orbit and select without either taking the other's
    /// gesture.
    pub(crate) press: Option<Press>,
    /// When and where the left button last went down, unless that finished a
    /// double-click: a third press starts over.
    last_press: Option<(Instant, Vec2)>,
    /// A position whose hover has not been resolved yet. `CursorMoved` can fire many
    /// times between frames and only the last position matters, so the cast is
    /// deferred to once per event batch.
    pub(crate) hover: Option<Vec2>,
    /// Whether a two-finger scroll is under way on a trackpad, or still gliding
    /// after the fingers left it. See [`Self::scrolled_by_fingers`].
    finger_scroll: bool,
}

impl Pointer {
    /// Whether a button the viewer took is down.
    pub(crate) fn is_held(&self) -> bool {
        self.drag.is_some() || self.proposed.is_some()
    }

    /// The left button went down at `position`. Answers whether that is the second
    /// press of a double-click.
    pub(crate) fn pressed(&mut self, position: Vec2, now: Instant) -> bool {
        let double = self.last_press.is_some_and(|(at, first)| {
            now.duration_since(at) <= DOUBLE_CLICK_MAX_INTERVAL
                && position.distance(first) <= DOUBLE_CLICK_MAX_DISTANCE_PX
        });
        self.last_press = (!double).then_some((now, position));
        self.press = Some(Press { position, double });
        double
    }

    /// Move to `position`, and answer where it was. Past a few pixels a press is a
    /// drag, not a click: the camera keeps it, and nothing is selected when the
    /// button comes up. That is what lets one button do both without a modifier.
    pub(crate) fn move_to(&mut self, position: Vec2) -> Option<Vec2> {
        self.press
            .take_if(|press| press.position.distance(position) > CLICK_MAX_DISTANCE_PX);
        self.position.replace(position)
    }

    /// It left the window, with nothing under it any more, and a press it took along
    /// is not a click. A drag goes on: the system gives the pointer to the window
    /// it was pressed in until the button comes up.
    pub(crate) fn leave(&mut self) {
        self.press = None;
        self.hover = None;
        if !self.is_held() {
            self.position = None;
        }
    }

    /// Whether a scroll event is two fingers moving on a trackpad rather than a
    /// wheel turning. Every scroll event has to come through here, whoever ends up
    /// using it: only the first of a gesture says that one has begun.
    ///
    /// Pixel deltas alone do not tell the two apart, because macOS sends them for a
    /// smooth-scrolling mouse wheel as well. Only fingers begin and end, though: a
    /// wheel's events are all `Moved`.
    pub(crate) fn scrolled_by_fingers(
        &mut self,
        delta: MouseScrollDelta,
        phase: TouchPhase,
    ) -> bool {
        let under_way = self.finger_scroll;
        self.finger_scroll = match phase {
            TouchPhase::Started => true,
            TouchPhase::Moved => under_way,
            TouchPhase::Ended | TouchPhase::Cancelled => false,
        };
        matches!(delta, MouseScrollDelta::PixelDelta(_)) && (under_way || self.finger_scroll)
    }

    /// Let go of the camera.
    pub(crate) fn end_drag(&mut self) {
        self.drag = None;
        self.proposed = None;
    }
}

#[cfg(test)]
mod tests {
    use winit::dpi::PhysicalPosition;

    use super::*;

    const HERE: Vec2 = Vec2::new(400.0, 300.0);

    /// The whole of what lets one button both turn the camera and select: a hand's
    /// shake is still a click, and moving away and back again no longer is.
    #[test]
    fn a_press_stays_a_click_until_the_pointer_moves_off() {
        let mut pointer = Pointer::default();
        pointer.pressed(HERE, Instant::now());
        pointer.move_to(HERE + Vec2::new(CLICK_MAX_DISTANCE_PX, 0.0));
        assert!(pointer.press.is_some());
        pointer.move_to(HERE + Vec2::new(40.0, 0.0));
        pointer.move_to(HERE);
        assert!(pointer.press.is_none());
    }

    /// Two presses in one place, close together.
    #[test]
    fn a_double_click_is_quick_and_in_one_place() {
        let first = Instant::now();
        let soon = first + DOUBLE_CLICK_MAX_INTERVAL / 2;
        let second = |position, at| {
            let mut pointer = Pointer::default();
            assert!(!pointer.pressed(HERE, first), "nothing was pressed yet");
            pointer.pressed(position, at)
        };
        assert!(second(HERE, soon));
        assert!(!second(HERE, first + 2 * DOUBLE_CLICK_MAX_INTERVAL));
        assert!(!second(HERE + Vec2::new(20.0, 0.0), soon));
    }

    /// Three quick presses are a double-click and one more, not two double-clicks,
    /// which would frame twice.
    #[test]
    fn a_third_press_starts_over() {
        let mut pointer = Pointer::default();
        let now = Instant::now();
        assert!(!pointer.pressed(HERE, now));
        assert!(pointer.pressed(HERE, now));
        assert!(!pointer.pressed(HERE, now));
        assert!(pointer.pressed(HERE, now));
    }

    /// Fingers begin and end a scroll, momentum included; a wheel does neither, and a
    /// smooth-scrolling one must go on zooming though it too reports pixels.
    #[test]
    fn a_trackpad_scroll_is_told_from_a_wheel() {
        let pixels = MouseScrollDelta::PixelDelta(PhysicalPosition::new(3.0, -8.0));
        let notch = MouseScrollDelta::LineDelta(0.0, 1.0);
        let mut pointer = Pointer::default();
        assert!(!pointer.scrolled_by_fingers(notch, TouchPhase::Moved));
        assert!(!pointer.scrolled_by_fingers(pixels, TouchPhase::Moved));

        for _fingers_then_momentum in 0..2 {
            assert!(pointer.scrolled_by_fingers(pixels, TouchPhase::Started));
            assert!(pointer.scrolled_by_fingers(pixels, TouchPhase::Moved));
            assert!(pointer.scrolled_by_fingers(pixels, TouchPhase::Ended));
        }
        assert!(!pointer.scrolled_by_fingers(pixels, TouchPhase::Moved));
    }

    /// A 2D layout has nothing to turn, so its two buttons pan and zoom; in the scene
    /// the right button carries three gestures.
    #[test]
    fn the_buttons_do_what_their_view_can() {
        let (none, alt, shift) = (
            ModifiersState::empty(),
            ModifiersState::ALT,
            ModifiersState::SHIFT,
        );
        let mode = |button, modifiers, flat| DragMode::of(button, modifiers, flat);
        assert_eq!(mode(MouseButton::Left, none, true), Some(DragMode::Pan));
        assert_eq!(mode(MouseButton::Right, none, true), Some(DragMode::Zoom));
        assert_eq!(mode(MouseButton::Left, none, false), Some(DragMode::Orbit));
        assert_eq!(mode(MouseButton::Right, none, false), Some(DragMode::Look));
        assert_eq!(mode(MouseButton::Right, alt, false), Some(DragMode::Zoom));
        assert_eq!(mode(MouseButton::Right, shift, false), Some(DragMode::Pan));
        assert_eq!(mode(MouseButton::Middle, none, false), Some(DragMode::Pan));
        assert_eq!(mode(MouseButton::Back, none, false), None);
    }
}
