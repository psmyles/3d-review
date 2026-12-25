//! The toolbar at every width a window can have, down to the narrowest: the five
//! workspace buttons stay in one place and clear of everything, and every tool is
//! on the bar or one click away from it.

use std::sync::Arc;

use egui::{PointerButton, Rect};
use review_audit::{AuditReport, AuditSummary, Severity};
use review_render::ActiveMaterial;
use review_ui::WorkspaceMode;
use review_ui::theme::{color, size};

mod common;
use common::Harness;

/// The narrowest window the app allows, and two sizes a laptop's screen gives it.
const WIDTHS: [f32; 3] = [960.0, 1140.0, 1280.0];

/// The names of the workspace buttons, in `WorkspaceMode::ALL`'s order.
const WORKSPACES: [&str; 5] = ["3D", "UV", "Tex", "Opt", "Aud"];

/// How far off a measurement may be: egui rounds what it places to a fraction of a
/// point, and a window is not a whole number of points wide on every display.
const ROUNDING: f32 = 0.51;

/// The icon of the button the display tools fold into.
const FOLDED_DISPLAY: &str = "icon_eye_open";

/// A model with one UV set, and a failed check so that Aud shows its count. A
/// `rigged` one has everything that adds a tile: skin weights, bones and collision
/// meshes.
fn load(harness: &mut Harness, rigged: bool) {
    harness.state.uv_sets = vec!["UVMap".into()];
    harness.state.has_skin = rigged;
    harness.state.has_bones = rigged;
    harness.state.has_colliders = rigged;
    harness.state.aud.report = Some(Arc::new(AuditReport {
        summary: AuditSummary {
            failed: [0, 9, 3],
            worst: Some(Severity::Error),
            ..Default::default()
        },
        ..Default::default()
    }));
}

/// One frame of `mode` in a window `width` wide.
fn show(harness: &mut Harness, width: f32, mode: WorkspaceMode) {
    harness.window.x = width;
    harness.state.mode = mode;
    harness.pass(Vec::new());
}

fn bar(width: f32, mode: WorkspaceMode, rigged: bool) -> Harness {
    let mut harness = Harness::new();
    load(&mut harness, rigged);
    show(&mut harness, width, mode);
    harness
}

fn on_the_bar(rect: &Rect) -> bool {
    rect.max.y <= size::TOOLBAR_HEIGHT
}

/// The boxes the toolbar's groups are drawn in, left to right.
fn groups(harness: &Harness) -> Vec<Rect> {
    let mut groups: Vec<Rect> = harness
        .fills
        .iter()
        .filter(|(fill, rect)| {
            *fill == color::GROUP_BG
                && rect.height() == size::TOOLBAR_GROUP_HEIGHT
                && on_the_bar(rect)
        })
        .map(|&(_, rect)| rect)
        .collect();
    groups.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
    groups
}

/// The icons on the toolbar, by name.
fn tiles(harness: &Harness) -> Vec<(&str, Rect)> {
    harness
        .icons
        .iter()
        .filter(|(_, rect)| on_the_bar(rect))
        .map(|(name, rect)| (name.as_str(), *rect))
        .collect()
}

fn tile_names(harness: &Harness) -> Vec<&str> {
    tiles(harness).into_iter().map(|(name, _)| name).collect()
}

/// What has to hold at any width: the groups are inside the window with their
/// usual spacing between them, and each is exactly as wide as the tiles in it.
fn check_groups(harness: &Harness, case: &str) {
    let groups = groups(harness);
    let window = harness.window.x;
    let (first, last) = (groups.first().unwrap(), groups.last().unwrap());
    assert!(
        first.min.x >= size::OVERLAY_MARGIN
            && last.max.x <= window - size::OVERLAY_MARGIN + ROUNDING,
        "{case}: the bar runs from {} to {}",
        first.min.x,
        last.max.x,
    );
    for pair in groups.windows(2) {
        let gap = pair[1].min.x - pair[0].max.x;
        assert!(
            gap >= size::TOOLBAR_GROUP_SPACING - ROUNDING,
            "{case}: {gap} pt between {:?} and {:?}",
            pair[0],
            pair[1],
        );
    }

    let mut housed = 0;
    for group in &groups {
        let count = tiles(harness)
            .iter()
            .filter(|(_, tile)| group.contains_rect(*tile))
            .count();
        housed += count;
        // The workspace buttons and the texture channels are words, not icons.
        if count == 0 {
            continue;
        }
        let needed = size::TOOLBAR_GROUP_PADDING * 2.0
            + count as f32 * size::TOOLBAR_ICON_SIZE
            + (count - 1) as f32 * size::TOOLBAR_ICON_GAP;
        assert!(
            (group.width() - needed).abs() < 0.01,
            "{case}: {count} tiles in a box {} pt wide",
            group.width(),
        );
    }
    assert_eq!(
        housed,
        tiles(harness).len(),
        "{case}: a tile outside every box"
    );
}

/// Where the workspace buttons' names are, in their order.
fn workspace_buttons(harness: &Harness) -> [Rect; 5] {
    WORKSPACES.map(|name| {
        let mut found = harness
            .texts
            .iter()
            .filter(|(text, rect)| text == name && on_the_bar(rect));
        let (_, rect) = found.next().unwrap_or_else(|| panic!("no {name} button"));
        assert!(found.next().is_none(), "two {name} buttons");
        *rect
    })
}

#[test]
fn every_tool_has_a_place_of_its_own_at_every_width() {
    let mut harness = Harness::new();
    for rigged in [false, true] {
        load(&mut harness, rigged);
        let steps = (0..).map(|step| 960.0 + step as f32 * 33.3);
        for width in WIDTHS
            .into_iter()
            .chain(steps.take_while(|&width| width < 1700.0))
        {
            for mode in WorkspaceMode::ALL {
                show(&mut harness, width, mode);
                check_groups(&harness, &format!("{mode:?} at {width}, rigged {rigged}"));
            }
        }
    }
}

#[test]
fn the_workspace_buttons_stay_where_they_are_in_every_workspace() {
    let mut harness = Harness::new();
    for rigged in [false, true] {
        load(&mut harness, rigged);
        for width in WIDTHS {
            show(&mut harness, width, WorkspaceMode::ThreeD);
            let buttons = workspace_buttons(&harness);
            for mode in WorkspaceMode::ALL {
                show(&mut harness, width, mode);
                assert_eq!(
                    workspace_buttons(&harness),
                    buttons,
                    "{mode:?} at {width}, rigged {rigged}",
                );
            }
        }
    }
}

#[test]
fn the_workspace_buttons_are_centred_when_there_is_room() {
    let harness = bar(1600.0, WorkspaceMode::ThreeD, false);
    let buttons = workspace_buttons(&harness);
    assert!((buttons[2].center().x - 800.0).abs() < 1.0, "{buttons:?}");
}

/// A folded group shows one tile for all of its own, so a bar with nothing folded
/// has the same tiles as one with room to spare.
#[test]
fn nothing_folds_in_a_window_of_1280() {
    let mut harness = Harness::new();
    for rigged in [false, true] {
        load(&mut harness, rigged);
        for mode in WorkspaceMode::ALL {
            show(&mut harness, 2400.0, mode);
            let whole: Vec<String> = tile_names(&harness).into_iter().map(Into::into).collect();
            show(&mut harness, 1280.0, mode);
            assert_eq!(tile_names(&harness), whole, "{mode:?}, rigged {rigged}");
        }
    }
}

/// The 3D workspace is where most of the time is spent, so in the narrowest window
/// it still has every tool on the bar, and one group fewer for a rigged model.
#[test]
fn the_3d_workspace_folds_the_least() {
    let folded = |rigged: bool| -> Vec<String> {
        let wide = bar(1280.0, WorkspaceMode::ThreeD, rigged);
        let narrow = bar(960.0, WorkspaceMode::ThreeD, rigged);
        tile_names(&wide)
            .into_iter()
            .filter(|name| !tile_names(&narrow).contains(name))
            .map(Into::into)
            .collect()
    };
    assert_eq!(folded(false), Vec::<String>::new());
    assert_eq!(
        folded(true),
        [
            "icon_bbox",
            "icon_node_bone",
            "icon_pivot",
            "icon_empty_axis",
            "icon_grid",
            "icon_colliders",
        ]
    );
}

#[test]
fn a_folded_group_opens_its_buttons_and_keeps_them_while_they_are_used() {
    let mut harness = bar(960.0, WorkspaceMode::ThreeD, true);
    assert_eq!(harness.icon("icon_grid"), None);

    harness.click_icon(FOLDED_DISPLAY, PointerButton::Primary);
    assert!(harness.state.show_grid);
    harness.click_icon("icon_grid", PointerButton::Primary);
    assert!(!harness.state.show_grid);
    harness.click_icon("icon_bbox", PointerButton::Secondary);
    assert!(harness.painted("Bounding Box"), "its options panel is open");
    harness.click_icon("icon_empty_axis", PointerButton::Primary);
    assert!(!harness.state.show_axis_gizmo);

    harness.click_at(egui::pos2(480.0, 560.0), PointerButton::Primary);
    assert_eq!(harness.icon("icon_grid"), None, "a click outside closes it");
}

#[test]
fn a_folded_choice_shows_what_is_picked_in_it() {
    let mut harness = bar(960.0, WorkspaceMode::Aud, false);
    assert!(tile_names(&harness).contains(&"icon_shading_texture"));
    assert!(!tile_names(&harness).contains(&"icon_vertex_colors"));

    harness.click_icon("icon_shading_texture", PointerButton::Primary);
    harness.click_icon("icon_vertex_colors", PointerButton::Primary);
    assert_eq!(
        harness.state.debug.active_material,
        ActiveMaterial::VertexColors
    );
    assert!(tile_names(&harness).contains(&"icon_vertex_colors"));
    assert!(!tile_names(&harness).contains(&"icon_shading_texture"));
}
