//! The two bakes' settings: ambient occlusion and edge wear.

use review_optimize::{AoQuality, AoTarget, BakeAoParams, BakeSource, BakeWearParams};

use crate::docs::Page;
use crate::keys;
use crate::labels;
use crate::state::range::{
    AO_BAKE_DISTANCE_MAX, AO_BAKE_DISTANCE_MIN, AO_BAKE_INTENSITY_MAX, AO_BAKE_INTENSITY_MIN,
    WEAR_ANGLE_MAX, WEAR_ANGLE_MIN, WEAR_FALLOFF_MAX, WEAR_FALLOFF_MIN,
};
use crate::theme::{color, size};
use crate::widgets::{
    Tip, labeled_checkbox, labeled_choice, labeled_slider_with_value, panel_grid,
};

pub(super) fn ao(ui: &mut egui::Ui, params: BakeAoParams) -> Option<BakeAoParams> {
    let mut edited = params;
    panel_grid(ui, "opt_bake_ao", |ui| {
        source_row(ui, "opt_bake_ao_source", &mut edited.source, Page::OptAo);
        labeled_choice(
            ui,
            Tip::new(keys::ui_opt::AO_QUALITY)
                .describe(keys::ui_opt::AO_QUALITY_DESCRIPTION)
                .page(Page::OptOperations),
            "opt_bake_ao_quality",
            &mut edited.quality,
            AoQuality::ALL,
            labels::ao_quality,
        );
        labeled_slider_with_value(
            ui,
            Tip::new(keys::ui_opt::AO_MAX_DISTANCE)
                .describe(keys::ui_opt::AO_MAX_DISTANCE_DESCRIPTION)
                .page(Page::OptOperations),
            &mut edited.max_distance,
            AO_BAKE_DISTANCE_MIN..=AO_BAKE_DISTANCE_MAX,
            2,
        );
        labeled_slider_with_value(
            ui,
            Tip::new(keys::ui_opt::AO_INTENSITY)
                .describe(keys::ui_opt::AO_INTENSITY_DESCRIPTION)
                .page(Page::OptOperations),
            &mut edited.intensity,
            AO_BAKE_INTENSITY_MIN..=AO_BAKE_INTENSITY_MAX,
            2,
        );
        labeled_choice(
            ui,
            Tip::new(keys::ui_opt::AO_WRITE_TO)
                .describe(keys::ui_opt::AO_WRITE_TO_DESCRIPTION)
                .page(Page::OptOperations),
            "opt_bake_ao_target",
            &mut edited.target,
            AoTarget::ALL,
            labels::ao_target,
        );
        if edited.target.is_rgb() {
            labeled_checkbox(
                ui,
                Tip::new(keys::ui_opt::AO_SRGB)
                    .describe(keys::ui_opt::AO_SRGB_DESCRIPTION)
                    .page(Page::OptAo),
                &mut edited.srgb,
            );
        }
    });

    ui.add_space(size::PANEL_ROW_GAP);
    ui.label(egui::RichText::from(keys::ui_opt::BAKE_AO_EXPLAINED).color(color::TEXT_MUTED));

    (edited != params).then_some(edited)
}

pub(super) fn wear(ui: &mut egui::Ui, params: BakeWearParams) -> Option<BakeWearParams> {
    let mut edited = params;
    panel_grid(ui, "opt_bake_wear", |ui| {
        source_row(
            ui,
            "opt_bake_wear_source",
            &mut edited.source,
            Page::OptWear,
        );
        labeled_slider_with_value(
            ui,
            Tip::new(keys::ui_opt::WEAR_ANGLE_START)
                .describe(keys::ui_opt::WEAR_ANGLE_START_DESCRIPTION)
                .page(Page::OptWear),
            &mut edited.angle_start,
            WEAR_ANGLE_MIN..=WEAR_ANGLE_MAX,
            0,
        );
        labeled_slider_with_value(
            ui,
            Tip::new(keys::ui_opt::WEAR_ANGLE_FULL)
                .describe(keys::ui_opt::WEAR_ANGLE_FULL_DESCRIPTION)
                .page(Page::OptWear),
            &mut edited.angle_full,
            WEAR_ANGLE_MIN..=WEAR_ANGLE_MAX,
            0,
        );
        labeled_slider_with_value(
            ui,
            Tip::new(keys::ui_opt::WEAR_FALLOFF)
                .describe(keys::ui_opt::WEAR_FALLOFF_DESCRIPTION)
                .page(Page::OptWear),
            &mut edited.falloff,
            WEAR_FALLOFF_MIN..=WEAR_FALLOFF_MAX,
            2,
        );
        labeled_checkbox(
            ui,
            Tip::new(keys::ui_opt::WEAR_CONCAVE)
                .describe(keys::ui_opt::WEAR_CONCAVE_DESCRIPTION)
                .page(Page::OptWear),
            &mut edited.concave,
        );
        labeled_choice(
            ui,
            Tip::new(keys::ui_opt::AO_WRITE_TO).page(Page::OptWear),
            "opt_bake_wear_target",
            &mut edited.target,
            AoTarget::ALL,
            labels::ao_target,
        );
        if edited.target.is_rgb() {
            labeled_checkbox(
                ui,
                Tip::new(keys::ui_opt::AO_SRGB)
                    .describe(keys::ui_opt::AO_SRGB_DESCRIPTION)
                    .page(Page::OptWear),
                &mut edited.srgb,
            );
        }
    });
    // An angle range the wrong way round wears nothing, which is never meant.
    if edited.angle_full < edited.angle_start {
        if edited.angle_full != params.angle_full {
            edited.angle_start = edited.angle_full;
        } else {
            edited.angle_full = edited.angle_start;
        }
    }
    (edited != params).then_some(edited)
}

/// Which mesh a bake measures: the level, or the model as it came in.
fn source_row(ui: &mut egui::Ui, id: &str, source: &mut BakeSource, page: Page) {
    labeled_choice(
        ui,
        Tip::new(keys::ui_opt::BAKE_SOURCE)
            .describe(keys::ui_opt::BAKE_SOURCE_DESCRIPTION)
            .page(page),
        id,
        source,
        BakeSource::ALL,
        labels::bake_source,
    );
}
