//! The small clean-up operations' settings: Weld Vertices, Prune Components and the
//! overdraw order.

use review_optimize::{OpKind, WeldParams};

use crate::docs::Page;
use crate::keys;
use crate::state::range::{
    OVERDRAW_THRESHOLD_MAX, OVERDRAW_THRESHOLD_MIN, PRUNE_THRESHOLD_MAX, PRUNE_THRESHOLD_MIN,
    WELD_TOLERANCE_MAX, WELD_TOLERANCE_MIN,
};
use crate::theme::{color, size};
use crate::widgets::{Tip, labeled_checkbox, labeled_slider_with_value, panel_grid};

/// Returns the edited parameters only when they actually changed.
pub(super) fn weld(ui: &mut egui::Ui, params: WeldParams) -> Option<WeldParams> {
    let mut edited = params;
    panel_grid(ui, "opt_weld", |ui| {
        labeled_slider_with_value(
            ui,
            Tip::new(keys::ui_opt::TOLERANCE)
                .describe(keys::ui_opt::TOLERANCE_DESCRIPTION)
                .page(Page::OptOperations),
            &mut edited.attribute_tolerance,
            WELD_TOLERANCE_MIN..=WELD_TOLERANCE_MAX,
            4,
        );
        labeled_checkbox(
            ui,
            Tip::new(keys::ui_opt::COMPARE_NORMALS).page(Page::OptOperations),
            &mut edited.compare_normals,
        );
        labeled_checkbox(
            ui,
            Tip::new(keys::ui_opt::COMPARE_UVS).page(Page::OptOperations),
            &mut edited.compare_uvs,
        );
        labeled_checkbox(
            ui,
            Tip::new(keys::ui_opt::COMPARE_COLORS).page(Page::OptOperations),
            &mut edited.compare_colors,
        );
    });

    ui.add_space(size::PANEL_ROW_GAP);
    ui.label(egui::RichText::from(keys::ui_opt::WELD_EXPLAINED).color(color::TEXT_MUTED));

    (edited != params).then_some(edited)
}

pub(super) fn prune(ui: &mut egui::Ui, error: f32) -> Option<OpKind> {
    let mut edited = error;
    panel_grid(ui, "opt_prune", |ui| {
        labeled_slider_with_value(
            ui,
            Tip::new(keys::ui_opt::SIZE_THRESHOLD)
                .describe(keys::ui_opt::SIZE_THRESHOLD_DESCRIPTION)
                .page(Page::OptOperations),
            &mut edited,
            PRUNE_THRESHOLD_MIN..=PRUNE_THRESHOLD_MAX,
            3,
        );
    });
    ui.add_space(size::PANEL_ROW_GAP);
    ui.label(egui::RichText::from(keys::ui_opt::PRUNE_EXPLAINED).color(color::TEXT_MUTED));

    (edited != error).then_some(OpKind::PruneComponents { error: edited })
}

pub(super) fn overdraw(ui: &mut egui::Ui, threshold: f32) -> Option<OpKind> {
    let mut edited = threshold;
    panel_grid(ui, "opt_overdraw", |ui| {
        labeled_slider_with_value(
            ui,
            Tip::new(keys::ui_opt::CACHE_TOLERANCE)
                .describe(keys::ui_opt::CACHE_TOLERANCE_DESCRIPTION)
                .page(Page::OptOperations),
            &mut edited,
            OVERDRAW_THRESHOLD_MIN..=OVERDRAW_THRESHOLD_MAX,
            2,
        );
    });
    ui.add_space(size::PANEL_ROW_GAP);
    ui.label(egui::RichText::from(keys::ui_opt::OVERDRAW_EXPLAINED).color(color::TEXT_MUTED));

    (edited - threshold)
        .abs()
        .gt(&f32::EPSILON)
        .then_some(OpKind::Overdraw { threshold: edited })
}
