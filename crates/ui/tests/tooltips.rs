//! What the toolbar's buttons say when the pointer rests on them. A short word or an
//! icon is all there is room for on the button itself.

use std::sync::Arc;

use review_audit::{AuditReport, AuditSummary, Severity};

mod common;
use common::Harness;

/// What the primary modifier is called here.
const PRIMARY: &str = if cfg!(target_os = "macos") {
    "Cmd"
} else {
    "Ctrl"
};

#[test]
fn each_workspace_button_says_what_it_is_for_and_which_key_it_has() {
    let mut harness = Harness::new();
    harness.pass(Vec::new());
    for (button, purpose, number) in [
        ("3D", "Look at the model itself", 1),
        ("UV", "Look at the texture layout", 2),
        ("Tex", "Look at the texture images", 3),
        ("Opt", "Make the model lighter", 4),
        ("Aud", "Check the model for problems", 5),
    ] {
        let button = harness.text(button).expect("a workspace button");
        harness.hover(button.center());
        assert!(harness.says(purpose), "{purpose}: {:?}", harness.texts);
        let shortcut = format!("Shortcut: {PRIMARY}+{number}");
        assert!(harness.painted(&shortcut), "{shortcut}");
    }
}

#[test]
fn the_audit_button_says_what_its_number_counts() {
    let mut harness = Harness::new();
    harness.pass(Vec::new());
    let aud = harness.text("Aud").expect("the Aud button").center();
    harness.hover(aud);
    assert!(
        harness.painted("Audit"),
        "nothing to count without a report"
    );

    harness.state.aud.report = Some(Arc::new(AuditReport {
        summary: AuditSummary {
            failed: [5, 9, 1],
            worst: Some(Severity::Error),
            ..Default::default()
        },
        ..Default::default()
    }));
    harness.hover(aud);
    assert!(harness.painted("10"));
    assert!(harness.painted("Audit: One error, 9 warnings"));
}

/// The button of the first of `icons` on screen says that `key` does the same.
fn assert_names_key(harness: &mut Harness, icon: &str, key: &str) {
    let button = harness.icon(icon).expect(icon).center();
    harness.hover(button);
    let shortcut = format!("Shortcut: {key}");
    assert!(
        harness.painted(&shortcut),
        "{icon}, {shortcut}: {:?}",
        harness.texts
    );
}

#[test]
fn a_button_with_a_key_of_its_own_names_it() {
    let mut harness = Harness::new();
    harness.window.x = 1600.0;
    harness.pass(Vec::new());
    for (icon, key) in [
        ("icon_shading_wire", "` (backtick)"),
        ("icon_shading_wire_only", "1"),
        ("icon_shading_unlit", "2"),
        ("icon_shading_shaded", "3"),
        ("icon_select_mouse", "Q"),
        ("icon_grid", "G"),
        ("icon_info", "I"),
    ] {
        assert_names_key(&mut harness, icon, key);
    }
    // The one in the corner of the axis gizmo is there while the pointer is.
    let gizmo = harness.text("Y").expect("the gizmo is on screen").center();
    harness.hover(gizmo);
    assert_names_key(&mut harness, "icon_reset", "R");
}

/// No button stands for bringing the model into view or for flying, so the one
/// about the camera tells of both.
#[test]
fn the_camera_button_tells_how_to_frame_and_fly() {
    let mut harness = Harness::new();
    harness.pass(Vec::new());
    let camera = harness.icon("icon_view_perspective").expect("the camera");
    harness.hover(camera.center());
    assert!(
        harness.says("Press F to bring the model"),
        "{:?}",
        harness.texts
    );
    assert!(harness.says("hold the right mouse button and use W, A, S, D"));
}

/// Right-clicking is the only way to nearly all of the options, so every button
/// that has some says so, and none that has not.
#[test]
fn a_button_says_right_click_exactly_when_there_are_options_behind_it() {
    let mut harness = Harness::new();
    harness.window.x = 1600.0;
    harness.state.has_bones = true;
    harness.state.has_skin = true;
    harness.state.has_colliders = true;
    harness.state.side_panels_open = false;
    harness.pass(Vec::new());
    let mut with_options = 0;
    for (name, rect) in harness.icons.clone() {
        harness.state.panels_open = Default::default();
        harness.click_at(rect.center(), egui::PointerButton::Secondary);
        let opened = harness.state.panels_open != Default::default();
        with_options += usize::from(opened);
        harness.state.panels_open = Default::default();
        harness.hover(egui::pos2(800.0, 400.0));
        harness.hover(rect.center());
        assert_eq!(
            harness.painted("Right-click for options."),
            opened,
            "{name}"
        );
    }
    assert_eq!(with_options, 17, "every panel but the animation curves'");
}
