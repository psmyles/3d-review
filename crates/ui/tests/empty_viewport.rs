//! A viewport with nothing in it says how to begin, in every workspace, and stops
//! saying it once a model is open.

use egui::Event;
use review_model::demo_cube_model;
use review_ui::WorkspaceMode;

mod common;
use common::Harness;

const HINT: &str = "Drop an FBX, glTF or glb file here, or double-click to open one";

const MODEL_WORKSPACES: [WorkspaceMode; 4] = [
    WorkspaceMode::ThreeD,
    WorkspaceMode::Uv,
    WorkspaceMode::Opt,
    WorkspaceMode::Aud,
];

#[test]
fn an_empty_viewport_says_how_to_begin_until_a_model_is_open() {
    for mode in MODEL_WORKSPACES {
        let mut harness = Harness::new();
        harness.state.mode = mode;
        harness.pass(Vec::new());
        let hint = harness
            .text(HINT)
            .unwrap_or_else(|| panic!("{mode:?} says how to begin"));
        assert!(
            (hint.center().x - harness.screen().center().x).abs() < 1.0,
            "{mode:?}: the hint is in the middle: {hint:?}",
        );

        harness.model = demo_cube_model();
        harness.pass(Vec::new());
        assert!(!harness.painted(HINT), "{mode:?} has a model to show");
    }

    let mut harness = Harness::new();
    harness.state.mode = WorkspaceMode::Texture;
    harness.pass(Vec::new());
    assert!(!harness.painted(HINT), "the Tex canvas asks for textures");
}

/// The hint says a double-click opens a file, so it must not be a widget that
/// takes the click itself.
#[test]
fn a_click_on_the_hint_is_a_click_on_the_viewport() {
    let mut harness = Harness::new();
    harness.pass(Vec::new());
    let hint = harness.text(HINT).expect("the hint is up").center();
    harness.pass(vec![Event::PointerMoved(hint)]);
    harness.pass(Vec::new());
    assert!(!harness.ctx.is_pointer_over_egui());
}

/// Between two wide side panels the hint wraps rather than running under them.
#[test]
fn a_narrow_viewport_keeps_the_whole_hint() {
    let mut harness = Harness::new();
    harness.window = egui::vec2(960.0, 640.0);
    harness.pass(Vec::new());
    harness.pass(Vec::new());
    let hint = harness.text(HINT).expect("the hint is up");
    let insets = harness.state.chrome_insets;
    let (left, right) = (insets.left, harness.window.x - insets.right);
    assert!(
        hint.min.x > left && hint.max.x < right,
        "{hint:?} between {left} and {right}",
    );
}
