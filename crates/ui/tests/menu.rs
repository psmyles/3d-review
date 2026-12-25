//! The toolbar's menu, clicked through to what it asks the application for.

use egui::PointerButton;
use review_model::demo_cube_model;
use review_ui::MenuIntent;

mod common;
use common::Harness;

/// The File menu, open, with or without a model behind it.
fn file_menu(model: bool) -> Harness {
    let mut harness = Harness::new();
    if model {
        harness.model = demo_cube_model();
        harness.state.bounds = harness.model.bounds;
    }
    harness.pass(Vec::new());
    harness.click_icon("icon_menu", PointerButton::Primary);
    harness.click_text("File");
    harness
}

fn asked(harness: &Harness) -> Vec<MenuIntent> {
    let menu = harness.outputs.iter().filter_map(|output| output.menu);
    menu.collect()
}

#[test]
fn export_is_in_the_file_menu_while_a_model_is_open() {
    let mut harness = file_menu(true);
    harness.click_text("Export...");
    assert_eq!(asked(&harness), [MenuIntent::Export]);

    let mut harness = file_menu(false);
    harness.click_text("Export...");
    assert_eq!(asked(&harness), [], "there is nothing to export");
}
