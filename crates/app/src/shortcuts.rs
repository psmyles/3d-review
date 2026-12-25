//! Keyboard-shortcut dispatch: the viewport key bindings `window_event` routes to.
//!
//! Split out of `main.rs` beside `input.rs` (the pointer gestures), with the same
//! shape — one `impl App` block of shallow, named handlers — so the
//! `ApplicationHandler::window_event` match stays a thin dispatcher. Data still
//! flows one way: these mutate `App`'s UI / camera state and request redraws, never
//! the renderer's internals beyond its public camera API (invariant 2).

use review_model::Bounds;
use review_render::{ShadingMode, selection_bounds};
use review_ui::{KeyboardUse, Selection, TexViewRequest, ViewControl, WorkspaceMode, shortcut};
use winit::event::{ElementState, KeyEvent};
use winit::keyboard::{Key, ModifiersState, NamedKey};

use crate::App;
use crate::flycam::FlyDirection;

/// Whether the **primary** modifier — the one file and edit commands chord with —
/// is held: `Ctrl` on Windows and Linux, `Cmd` on macOS (`docs/ARCHITECTURE.md`,
/// Platform decisions D10).
///
/// Ctrl is not an acceptable file-command modifier on a Mac, where `Ctrl`+click is
/// a *secondary* click and `Cmd`+O is what every application binds. The bare-key
/// camera shortcuts below are unaffected — they fire only with no modifier at all,
/// on either OS — and the `Alt`+RMB zoom drag in [`crate::input`] stays `Alt`
/// (`Option` on a Mac), which is the DCC convention rather than an OS one.
///
/// The user-facing name for this key in the chrome is `review_ui`'s
/// `primary_modifier`.
pub(crate) fn primary_held(modifiers: ModifiersState) -> bool {
    if cfg!(target_os = "macos") {
        modifiers.super_key()
    } else {
        modifiers.control_key()
    }
}

/// Whether the OS's key repeat may fire the shortcut on `key` (lower-cased)
/// again while it is held; `primary` says whether it is chorded with the
/// primary modifier.
///
/// Only the commands that move one step per press repeat — undo, redo, and the
/// selected clip's frame steps — which a held key walks through as it does in
/// every editor. Everything else is a toggle or a one-shot: held, a toggle
/// would flicker at the repeat rate (and end up wherever the release happened
/// to fall), `F` would alternate its framing, `R` would restart the home
/// transition every repeat so it never got there, and `Ctrl+O` would ask for a
/// second dialog with the first still up. The flycam's movement keys are held
/// by design and read the key state, not its repeats.
fn repeats(key: &str, primary: bool) -> bool {
    if primary {
        matches!(key, "z" | "y")
    } else {
        matches!(key, shortcut::PREVIOUS_FRAME | shortcut::NEXT_FRAME)
    }
}

/// Whether `key` puts a flat view back to showing all of its picture, as both of
/// the camera's own keys do in the UV and Tex workspaces.
fn refits(key: &str) -> bool {
    matches!(key, shortcut::FRAME | shortcut::RESET_VIEW)
}

/// The workspace `key` switches to while the primary modifier is held.
fn workspace_for(key: &str) -> Option<WorkspaceMode> {
    WorkspaceMode::numbered(key.parse().ok()?)
}

/// Whether a press of `key` is the interface's rather than a shortcut, given
/// what the interface is using the keyboard for.
fn is_the_interfaces(key: &Key, keyboard: KeyboardUse) -> bool {
    match keyboard {
        KeyboardUse::Free => false,
        KeyboardUse::Control => matches!(
            key,
            Key::Named(NamedKey::Space | NamedKey::Enter | NamedKey::Escape)
        ),
        KeyboardUse::Taken => true,
    }
}

impl App {
    /// Dispatch a viewport keyboard shortcut. Keys modified by the primary
    /// modifier ([`primary_held`]) are file commands; the bare keys are view /
    /// camera shortcuts and only fire when no modifier is held (so every
    /// combination stays free). Everything here acts on key-down except the six
    /// flycam movement keys, which are *held* rather than pressed, and only the
    /// bindings [`repeats`] names act on the OS's key repeat as well.
    pub(crate) fn handle_keyboard_shortcut(&mut self, event: &KeyEvent) {
        // Presses only. A release is always the viewer's too: it is what stops a
        // held flight key, wherever the keyboard has gone since the press.
        let keyboard = self
            .egui_ctx
            .as_ref()
            .map_or(KeyboardUse::Free, review_ui::keyboard_use);
        if event.state == ElementState::Pressed && is_the_interfaces(&event.logical_key, keyboard) {
            return;
        }

        // Escape lets go of whatever is picked, wherever it was picked: the
        // whole selection, an audit finding, the texture behind the UV layout.
        // It's a Named key, so handle it before the Character extraction below.
        // None of the three Named keys repeats: Space would flicker playback on
        // and off, and the other two have done their whole job on the press.
        if event.state == ElementState::Pressed
            && matches!(&event.logical_key, Key::Named(NamedKey::Escape))
        {
            if event.repeat {
                return;
            }
            if self.ui.let_go() {
                self.redraw.requested = true;
            }
            return;
        }

        // Space plays / pauses the selected clip. A Named key like Escape, so it
        // is handled before the Character extraction; bare (no modifiers), 3D
        // workspace only, and only while a clip is selected — otherwise it stays
        // unbound.
        if event.state == ElementState::Pressed
            && matches!(&event.logical_key, Key::Named(NamedKey::Space))
        {
            if !event.repeat
                && self.modifiers.is_empty()
                && self.ui.mode.shows_pose()
                && self.ui.animation.selected_clip.is_some()
            {
                self.toggle_playback();
                self.redraw.requested = true;
            }
            return;
        }

        // F1 opens the manual, at the page for whatever the pointer is over: an
        // open options panel's own page, or the current workspace's. Named like
        // Escape and Space, so it comes before the Character extraction.
        if event.state == ElementState::Pressed
            && matches!(&event.logical_key, Key::Named(NamedKey::F1))
        {
            if !event.repeat {
                self.open_context_help();
            }
            return;
        }

        let Key::Character(character) = &event.logical_key else {
            return;
        };
        // Matched case-insensitively: winit's `ModifiersState` carries no Caps
        // Lock bit, so no guard below can see it — with Caps Lock on the key
        // arrives as "G" and an exact match would leave every shortcut dead.
        let key = character.to_ascii_lowercase();

        if primary_held(self.modifiers) {
            // File commands fire on key-down only.
            if event.state != ElementState::Pressed || (event.repeat && !repeats(&key, true)) {
                return;
            }
            match key.as_str() {
                "n" => self.reset_to_start_state(),
                "o" => self.open_model_from_dialog(),
                // The viewer has one window, so closing it is quitting — the
                // menu's Exit, carried out in `about_to_wait`.
                "w" => self.exit_requested = true,
                // Primary+Z undoes; Primary+Shift+Z redoes (the common alt-redo
                // chord, and the only redo chord on a Mac).
                "z" if self.modifiers.shift_key() => self.redo(),
                "z" => self.undo(),
                "y" => self.redo(),
                key => {
                    if let Some(workspace) = workspace_for(key) {
                        self.ui.mode = workspace;
                        self.redraw.requested = true;
                    }
                }
            }
            return;
        }

        // The flycam's six movement keys (`flycam.rs`) are *held*, not pressed:
        // they only set a direction bit here, and `step_flycam` moves the camera
        // once per frame while the right button is down. None of them is bound to
        // anything else, so an unarmed press is simply inert.
        //
        // A release is honoured whatever modifiers are down and whatever
        // workspace is up: pressing a modifier (or switching view) mid-flight
        // must not leave a direction stuck on with no key left to clear it.
        if let Some(direction) = FlyDirection::from_key(&key)
            && self.fly_key_applies(event.state == ElementState::Pressed)
        {
            let pressed = event.state == ElementState::Pressed;
            if pressed && (!self.modifiers.is_empty() || !self.ui.mode.is_scene()) {
                return;
            }
            self.set_fly_key(direction, pressed);
            self.redraw.requested = true;
            return;
        }

        if !self.modifiers.is_empty() || (event.repeat && !repeats(&key, false)) {
            return;
        }

        // In the UV workspace the 3D display shortcuts (shading / grid) don't
        // apply; only F / R, which reframe the 2D UV view.
        if self.ui.mode == WorkspaceMode::Uv {
            if event.state == ElementState::Pressed && refits(&key) {
                self.frame_view();
            }
            return;
        }

        // The Tex workspace is a pure-egui 2D viewer; only F / R apply, refitting
        // the image.
        if self.ui.mode == WorkspaceMode::Texture {
            if event.state == ElementState::Pressed && refits(&key) {
                self.frame_view();
            }
            return;
        }

        // Every remaining shortcut is an instant toggle / command on key-down.
        if event.state != ElementState::Pressed {
            return;
        }
        // A view shortcut does what its tile does, so it does nothing while the
        // view on screen overrides the tile — the tile is greyed out then, and
        // flipping the setting would change nothing the user could see.
        let control = match key.as_str() {
            shortcut::WIREFRAME_OVERLAY => Some(ViewControl::WireframeOverlay),
            shortcut::WIREFRAME_ONLY => Some(ViewControl::WireframeShading),
            shortcut::UNLIT => Some(ViewControl::UnlitShading),
            shortcut::SHADED => Some(ViewControl::ShadedShading),
            shortcut::GRID => Some(ViewControl::Grid),
            _ => None,
        };
        if control.is_some_and(|control| self.ui.overridden(control).is_some()) {
            return;
        }
        match key.as_str() {
            shortcut::WIREFRAME_OVERLAY => {
                self.ui.debug.wireframe_overlay = !self.ui.debug.wireframe_overlay;
            }
            shortcut::WIREFRAME_ONLY => self.ui.shading_mode = ShadingMode::Wireframe,
            shortcut::UNLIT => self.ui.shading_mode = ShadingMode::Unlit,
            shortcut::SHADED => self.ui.shading_mode = ShadingMode::Shaded,
            shortcut::MODEL_STATS => self.ui.show_stats = !self.ui.show_stats,
            shortcut::GRID => self.ui.show_grid = !self.ui.show_grid,
            // Opt's A/B swap. Flipping which mesh is solid in place is the most
            // reliable way to spot where a simplification moved the silhouette.
            // Only the overlay has a solid mesh to flip: the split draws both,
            // and its stats cards name which side is which, so swapping the
            // halves there would leave them describing the wrong view.
            shortcut::SWAP_SIDES => {
                if self.ui.mode != WorkspaceMode::Opt
                    || !self.ui.opt.has_result()
                    || self.ui.opt.layout != review_ui::OptLayout::Overlay
                {
                    return;
                }
                self.ui.opt.side = self.ui.opt.side.swapped();
            }
            // Switches the left button between turning the camera and picking.
            // `Q` is also the flycam's "down", but only while the right button
            // is held, which is what `fly_key_applies` above separates.
            shortcut::SELECT_TOOL => {
                if !self.ui.mode.is_scene() {
                    return;
                }
                self.ui.tool = self.ui.tool.toggled();
                // Nothing is under the pointer as far as View mode is
                // concerned, and a stale highlight would outlive the tool.
                if self.ui.tool == review_ui::ViewportTool::View {
                    self.set_hover(None);
                }
            }
            shortcut::FRAME => self.frame_view(),
            // Single-frame stepping through the selected clip (pauses playback).
            shortcut::PREVIOUS_FRAME | shortcut::NEXT_FRAME => {
                if !self.ui.mode.shows_pose() || self.ui.animation.selected_clip.is_none() {
                    return;
                }
                let back = key == shortcut::PREVIOUS_FRAME;
                self.step_frame(if back { -1 } else { 1 });
            }
            shortcut::RESET_VIEW => {
                if let Some(renderer) = self.renderer.as_mut() {
                    renderer.animate_camera_to_home();
                }
            }
            _ => return,
        }

        self.redraw.requested = true;
    }

    /// The frame command: `F`, and a double-click on an empty spot. What it frames
    /// is the workspace's own.
    pub(crate) fn frame_view(&mut self) {
        match self.ui.mode {
            WorkspaceMode::Uv => {
                if let Some(renderer) = self.renderer.as_mut() {
                    renderer.reset_uv_camera();
                }
            }
            // The request makes the texture view ease to the fitted view on its next
            // paint (the animated counterpart of the zoom-readout toggle).
            WorkspaceMode::Texture => {
                self.ui.texture_view.request = Some(TexViewRequest::Fit);
            }
            WorkspaceMode::ThreeD | WorkspaceMode::Opt | WorkspaceMode::Aud => {
                // In Aud with a finding focused, its offenders are framed.
                let framed = self.ui.mode == WorkspaceMode::Aud
                    && !self.audit.highlight.is_empty()
                    && self.frame_audit_focus();
                if !framed {
                    self.frame_scene();
                }
            }
        }
        self.redraw.requested = true;
    }

    /// Frame the scene's camera on the selected parts or the whole model.
    fn frame_scene(&mut self) {
        let target = self.next_framing();
        if let (Some(renderer), Some(bounds)) = (self.renderer.as_mut(), target) {
            renderer.animate_camera_to_bounds(bounds);
        }
    }

    /// What the next frame command frames. With a mesh part (a node) selected,
    /// successive ones alternate between just that part and the whole model;
    /// otherwise (nothing, or a material, selected) it is always the whole model.
    fn next_framing(&mut self) -> Option<Bounds> {
        // `ui.bounds` is the selected clip's motion envelope while a clip is
        // selected, else the model's own bounds — so F frames the whole motion
        // rather than a single pose.
        let whole = self.ui.bounds.or(self.scene.model.bounds);
        let part = match self.ui.selection {
            // The whole selected set, so framing wraps everything highlighted
            // rather than only the last part clicked.
            Selection::Node(_) => selection_bounds(
                &self.scene.model,
                self.ui.selection,
                &self.ui.selected_node_set(),
            ),
            _ => None,
        };
        let Some(part) = part else {
            return whole;
        };
        self.frame_showing_selection = !self.frame_showing_selection;
        if self.frame_showing_selection {
            Some(part)
        } else {
            whole.or(Some(part))
        }
    }

    /// Open the manual at whatever the pointer is over.
    ///
    /// An open options panel wins: the pointer resting on one is a specific
    /// question, and `OptionPanel::window_id` gives every panel window a stable
    /// egui layer id to match against. Otherwise the workspace's own page, which
    /// is the general question F1 is usually asking.
    fn open_context_help(&mut self) {
        let panel = self.egui_ctx.as_ref().and_then(|ctx| {
            let pointer = ctx.input(|input| input.pointer.hover_pos())?;
            let layer = ctx.layer_id_at(pointer)?;
            review_ui::option_panel_at(layer)
        });
        let page = panel.unwrap_or_else(|| review_ui::workspace_help_page(self.ui.mode));
        self.ui.help.open_page(page);
        self.redraw.requested = true;
    }
}

#[cfg(test)]
mod tests {
    use review_model::Bounds;
    use review_ui::{KeyboardUse, Selection, WorkspaceMode};
    use winit::keyboard::{Key, NamedKey};

    use super::{is_the_interfaces, repeats, workspace_for};
    use crate::App;
    use crate::scene::Scene;

    /// `F` steps between the selected part and everything, and everything is the
    /// whole of the selected clip's motion, as it is with nothing selected.
    #[test]
    fn framing_steps_between_the_part_and_the_whole_clip() {
        let mut app = App {
            scene: Scene::showing(review_model::demo_cube_model()),
            ..App::default()
        };
        let cube = app.scene.model.bounds.expect("the cube has a size");
        let motion = Bounds {
            min: cube.min * 4.0,
            max: cube.max * 4.0,
        };
        app.ui.bounds = Some(motion);
        assert_eq!(app.next_framing(), Some(motion), "nothing is selected");

        app.ui.selection = Selection::Node(0);
        assert_eq!(app.next_framing(), Some(cube), "the part");
        assert_eq!(app.next_framing(), Some(motion), "then everything");
        assert_eq!(app.next_framing(), Some(cube), "and the part again");
    }

    /// Holding a step command walks through its steps, as in every editor.
    #[test]
    fn the_step_commands_repeat_while_held() {
        assert!(repeats("z", true), "undo");
        assert!(repeats("y", true), "redo");
        assert!(repeats(",", false), "a frame back");
        assert!(repeats(".", false), "a frame on");
    }

    /// A held toggle must not flicker at the repeat rate, and a held one-shot
    /// must not fire again — `Ctrl+O` would ask for a second dialog.
    #[test]
    fn toggles_and_one_shots_fire_once_per_press() {
        for key in ["`", "1", "2", "3", "g", "i", "x", "q", "f", "r"] {
            assert!(!repeats(key, false), "{key} must not repeat");
        }
        for chord in ["n", "o", "w", "1", "5"] {
            assert!(!repeats(chord, true), "primary+{chord} must not repeat");
        }
        // The frame steps are bare keys; chorded, they are not bound at all.
        assert!(!repeats(".", true));
    }

    /// A control with the focus takes the keys that work it. The rest stay
    /// shortcuts until something is being typed.
    #[test]
    fn a_shortcut_is_held_back_only_from_whoever_uses_the_key() {
        let named = |key: NamedKey| Key::Named(key);
        for key in [NamedKey::Space, NamedKey::Enter, NamedKey::Escape] {
            assert!(!is_the_interfaces(&named(key), KeyboardUse::Free));
            assert!(is_the_interfaces(&named(key), KeyboardUse::Control));
        }
        for key in [named(NamedKey::F1), Key::Character("f".into())] {
            assert!(!is_the_interfaces(&key, KeyboardUse::Free));
            assert!(!is_the_interfaces(&key, KeyboardUse::Control), "{key:?}");
            assert!(is_the_interfaces(&key, KeyboardUse::Taken), "{key:?}");
        }
    }

    #[test]
    fn the_number_keys_pick_the_workspaces_in_the_toolbars_order() {
        let picked = ["1", "2", "3", "4", "5"].map(workspace_for);
        assert_eq!(picked, WorkspaceMode::ALL.map(Some));
        for key in ["0", "6", "n", "", "12"] {
            assert_eq!(workspace_for(key), None, "{key}");
        }
    }
}
