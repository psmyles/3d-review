//! The keyboard, shared between the interface and the viewer's shortcuts: `Tab`
//! moves it from control to control, each control shows when it has it, and the
//! shortcuts give way only where the interface needs the key.

use std::sync::Arc;

use egui::{Event, Id, Key, PointerButton, Rect};
use review_audit::RuleId;
use review_model::{AnimationClip, ClipId, NodeKind, SceneNode, demo_cube_model};
use review_render::DecodedImage;
use review_ui::{
    AuditFocus, KeyboardUse, Selection, TexturePoolEntry, UiState, WorkspaceMode, keyboard_use,
};

mod common;
use common::Harness;

/// A two-part scene with a clip and a texture in `mode`, drawn until its panels
/// have settled.
fn scene(mode: WorkspaceMode) -> Harness {
    let mut harness = Harness::new();
    harness.model = demo_cube_model();
    harness.model.nodes.push(SceneNode {
        name: "handle".into(),
        parent: Some(0),
        kind: NodeKind::Empty,
        ..Default::default()
    });
    harness.model.animations.push(AnimationClip {
        name: "walk".into(),
        time_end: 1.0,
        frame_rate: 30.0,
        ..Default::default()
    });
    harness.state.animation.has_clips = true;
    harness.state.animation.selected_clip = Some(ClipId { file: 0, clip: 0 });
    harness.state.texture_pool.push(TexturePoolEntry {
        path: "brick.png".into(),
        image: Arc::new(DecodedImage {
            width: 4,
            height: 4,
            rgba: vec![255; 64],
            rgba_linear: None,
            source_channels: 4,
            source_bit_depth: 8,
            source_format: "PNG",
            mips: Default::default(),
        }),
        file_size: 64,
    });
    harness.state.mode = mode;
    settle(&mut harness);
    harness
}

fn settle(harness: &mut Harness) {
    for _ in 0..40 {
        harness.pass(Vec::new());
    }
}

fn focused(harness: &Harness) -> Option<Id> {
    harness.ctx.memory(|memory| memory.focused())
}

/// What the last pass painted on `rect`.
fn painted_on(harness: &Harness, rect: Rect) -> Vec<egui::Shape> {
    let rect = rect.expand(3.0);
    harness
        .shapes
        .iter()
        .filter(|clipped| clipped.shape.visual_bounding_rect().intersects(rect))
        .map(|clipped| clipped.shape.clone())
        .collect()
}

/// Whether a stop is one egui makes of its own chrome and draws nothing for: a
/// side panel's edge, or a window's title bar.
fn is_eguis_own(stop: &egui::Response) -> bool {
    let panel_edge = stop.rect.size().min_elem() < 10.0 && stop.rect.size().max_elem() > 200.0;
    panel_edge || stop.id == stop.layer_id.id.with("__title_click")
}

/// Press `Tab` all the way round, and at every stop compare the control with the
/// focus on it and with the focus off it. The stops that look the same either way.
fn unmarked_stops(harness: &mut Harness) -> (usize, Vec<Rect>) {
    let mut seen = Vec::new();
    let mut unmarked = Vec::new();
    loop {
        harness.press(Key::Tab);
        let Some(id) = focused(harness) else { continue };
        if seen.contains(&id) {
            return (seen.len(), unmarked);
        }
        seen.push(id);
        let Some(stop) = harness.ctx.read_response(id) else {
            panic!("the control with the focus is on screen");
        };
        let marked = painted_on(harness, stop.rect);
        harness.ctx.memory_mut(|memory| memory.surrender_focus(id));
        harness.pass(Vec::new());
        if painted_on(harness, stop.rect) == marked && !is_eguis_own(&stop) {
            unmarked.push(stop.rect);
        }
        harness.ctx.memory_mut(|memory| memory.request_focus(id));
        harness.pass(Vec::new());
    }
}

fn assert_every_stop_is_marked(what: &str, harness: &mut Harness) {
    let (stops, unmarked) = unmarked_stops(harness);
    assert!(stops > 10, "{what}: Tab went to only {stops} controls");
    assert!(
        unmarked.is_empty(),
        "{what}: {} of {stops} controls look the same with the keyboard: {unmarked:?}",
        unmarked.len()
    );
}

#[test]
fn whatever_has_the_keyboard_shows_it() {
    for mode in WorkspaceMode::ALL {
        let mut harness = scene(mode);
        harness.state.selection = Selection::Node(0);
        assert_every_stop_is_marked(&format!("{mode:?}"), &mut harness);
    }
}

#[test]
fn a_finding_and_the_profile_show_which_control_has_the_keyboard() {
    let mut harness = scene(WorkspaceMode::Aud);
    harness.state.aud.report = Some(common::failing(&[RuleId::Ngons, RuleId::DuplicateVertices]));
    harness
        .state
        .select_audit_focus(Some(AuditFocus::Rule(RuleId::Ngons)));
    settle(&mut harness);
    assert_every_stop_is_marked("a finding", &mut harness);

    harness.state.select_audit_focus(None);
    harness.state.aud.profile_open = true;
    settle(&mut harness);
    assert_every_stop_is_marked("the profile", &mut harness);
}

/// Every options panel there is a tile for, all open at once.
#[test]
fn the_options_panels_show_which_control_has_the_keyboard() {
    let mut harness = scene(WorkspaceMode::ThreeD);
    for (icon, _) in harness.icons.clone() {
        if harness
            .icon(&icon)
            .is_some_and(|rect| in_a_bar(&harness, rect))
        {
            harness.click_icon(&icon, PointerButton::Secondary);
        }
    }
    harness.pass(vec![Event::PointerGone]);
    settle(&mut harness);
    assert!(harness.painted("Wireframe"), "{:?}", harness.texts);
    assert_every_stop_is_marked("the options panels", &mut harness);
}

/// Whether `rect` is in the toolbar or the status bar.
fn in_a_bar(harness: &Harness, rect: Rect) -> bool {
    rect.bottom() < review_ui::theme::size::TOOLBAR_HEIGHT
        || rect.top() > harness.window.y - review_ui::theme::size::STATUS_BAR_HEIGHT
}

/// The rule the viewer's shortcuts go by.
#[test]
fn the_shortcuts_give_way_only_where_the_interface_needs_the_key() {
    let mut harness = scene(WorkspaceMode::ThreeD);
    let using = |harness: &Harness| keyboard_use(&harness.ctx);
    assert_eq!(using(&harness), KeyboardUse::Free);

    harness.press(Key::Tab);
    assert!(focused(&harness).is_some());
    assert_eq!(using(&harness), KeyboardUse::Control, "a button");
    harness.press(Key::Escape);
    assert_eq!(using(&harness), KeyboardUse::Free, "Esc lets go of it");

    harness.click_text("Search");
    assert_eq!(using(&harness), KeyboardUse::Taken, "the search box");
    harness.press(Key::Escape);
    assert_eq!(using(&harness), KeyboardUse::Free);

    harness.click_icon("icon_menu", PointerButton::Primary);
    assert!(harness.painted("File"));
    assert_eq!(using(&harness), KeyboardUse::Control, "an open menu");
    harness.press(Key::Escape);
    assert_eq!(using(&harness), KeyboardUse::Free, "Esc closes it");

    harness.state.about.open = true;
    harness.pass(Vec::new());
    harness.pass(Vec::new());
    assert_eq!(using(&harness), KeyboardUse::Taken, "a box over the window");
}

#[test]
fn esc_lets_go_of_a_finding_as_it_does_of_a_selection() {
    let mut state = UiState::default();
    assert!(!state.let_go(), "nothing is picked");

    state.select_audit_focus(Some(AuditFocus::Rule(RuleId::Ngons)));
    assert!(state.let_go());
    assert_eq!(state.aud.focus, None);

    state.selected_bones = vec![3];
    assert!(state.let_go());
    assert!(state.selected_bones.is_empty());

    state.uv_texture = Some("brick.png".into());
    assert!(!state.let_go(), "the texture is behind the UV layout only");
    state.mode = WorkspaceMode::Uv;
    assert!(state.let_go());
    assert_eq!(state.uv_texture, None);
}
