//! The toolbar's Colliders tile: there only for a model with collision meshes,
//! as the skeleton's is only for a rigged one. A click shows or hides them, and
//! a right-click opens the Colliders panel, where their options are - which the
//! menu opens too, for a model whose collision meshes no name matches yet.

use egui::{Event, PointerButton};

mod common;
use common::Harness;

/// The texture name the Colliders tile's icon is loaded under (`assets.rs`).
const COLLIDERS_ICON: &str = "icon_colliders";

#[test]
fn the_tile_is_only_there_for_a_model_with_collision_meshes() {
    let mut harness = Harness::new();
    harness.pass(Vec::new());
    assert_eq!(
        harness.icon(COLLIDERS_ICON),
        None,
        "a model with no collision meshes has no Colliders tile",
    );

    harness.state.has_colliders = true;
    harness.pass(Vec::new());
    assert!(harness.icon(COLLIDERS_ICON).is_some());
}

/// With the skeleton's tile as well, the view group is at its widest: six
/// tiles. Every icon on the bar still has a place of its own on the screen.
#[test]
fn the_widest_view_group_still_fits_the_bar() {
    let mut harness = Harness::new();
    harness.state.has_bones = true;
    harness.state.has_colliders = true;
    harness.pass(Vec::new());

    let screen = harness.screen();
    for (name, rect) in &harness.icons {
        assert!(
            screen.contains_rect(*rect),
            "{name} is drawn off the window"
        );
    }
    for (index, (name, rect)) in harness.icons.iter().enumerate() {
        for (other_name, other) in &harness.icons[index + 1..] {
            assert!(
                !rect.intersects(*other),
                "{name} and {other_name} are drawn over each other",
            );
        }
    }
    let tile = harness
        .icon(COLLIDERS_ICON)
        .expect("the Colliders tile is drawn");
    let rightmost_view_tile = harness
        .icons
        .iter()
        .filter(|(name, _)| name == "icon_grid" || name == "icon_node_bone")
        .map(|&(_, rect)| rect.max.x)
        .fold(f32::MIN, f32::max);
    assert!(
        tile.min.x > rightmost_view_tile,
        "the Colliders tile ends the view group",
    );
}

#[test]
fn a_click_hides_the_collision_meshes_and_another_shows_them() {
    let mut harness = Harness::new();
    harness.state.has_colliders = true;
    harness.pass(Vec::new());
    assert!(harness.state.show_colliders, "they are shown to start with");

    harness.click_icon(COLLIDERS_ICON, PointerButton::Primary);
    assert!(!harness.state.show_colliders);
    harness.click_icon(COLLIDERS_ICON, PointerButton::Primary);
    assert!(harness.state.show_colliders);
}

#[test]
fn a_right_click_opens_the_panel_holding_their_options() {
    let mut harness = Harness::new();
    harness.state.has_colliders = true;
    harness.pass(Vec::new());
    assert!(!harness.painted("Collider names"));

    harness.click_icon(COLLIDERS_ICON, PointerButton::Secondary);
    assert!(
        harness.painted("Collider names"),
        "the Colliders panel, with the collider names, is open",
    );
    assert!(
        harness.state.show_colliders,
        "a right-click leaves them shown"
    );
}

/// With no collision mesh matched there is no tile to right-click, so the
/// menu's Preferences is the way to the names that would make one appear.
#[test]
fn the_menu_opens_the_panel_when_there_is_no_tile() {
    let mut harness = Harness::new();
    harness.pass(Vec::new());
    assert_eq!(harness.icon(COLLIDERS_ICON), None);

    open_from_preferences(&mut harness, "Colliders...");
    assert!(
        harness.painted("Collider names"),
        "the Colliders panel is open",
    );
}

/// The name rows are edited through the real fields: one typed into the field
/// at the end is added, and a row's `X` takes it out again.
#[test]
fn a_name_is_added_at_the_end_and_crossed_out_by_its_x() {
    let mut harness = Harness::new();
    harness.state.colliders.names = vec!["*_box".into(), "*_hull".into()];
    open_from_preferences(&mut harness, "Colliders...");

    harness.click_text("Add new");
    harness.pass(vec![Event::Text("COL_*".into())]);
    harness.press(egui::Key::Enter);
    assert_eq!(harness.state.colliders.names, ["*_box", "*_hull", "COL_*"]);
    assert!(harness.painted("COL_*"), "the new name has a row");

    // The `X` on the first name's row.
    let row = harness.text("*_box").expect("the first name has a row");
    let cross = harness
        .texts
        .iter()
        .filter(|(text, rect)| text == "X" && (rect.center().y - row.center().y).abs() < 4.0)
        .map(|&(_, rect)| rect.center())
        .next()
        .expect("the first name's row has its X");
    harness.click_at(cross, PointerButton::Primary);
    assert_eq!(harness.state.colliders.names, ["*_hull", "COL_*"]);
}

/// Pick `entry` from the menu's Preferences: the menu tile, Preferences, then the
/// entry, a click each.
fn open_from_preferences(harness: &mut Harness, entry: &str) {
    harness.pass(Vec::new());
    harness.click_icon("icon_menu", PointerButton::Primary);
    harness.click_text("Preferences");
    harness.click_text(entry);
}
