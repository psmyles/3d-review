//! The settings of the two operations that simplify, Reduce and Generate LODs:
//! the simplifier they share, its limits, and the target each run is aimed at.

use review_optimize::{
    AttributeWeights, LodLevel, LodParams, ReduceParams, SimplifyAlgorithm, SimplifyFlags,
    SimplifySettings, TargetMode,
};

use crate::docs::Page;
use crate::keys;
use crate::labels;
use crate::state::range::{
    ATTRIBUTE_WEIGHT_MAX, ATTRIBUTE_WEIGHT_MIN, DISTANCE_LIMIT_MAX, DISTANCE_LIMIT_MIN,
    LOD_ERROR_MAX, LOD_ERROR_MIN, LOD_RATIO_MAX, LOD_RATIO_MIN, LOD_TRIANGLES_MAX,
    LOD_TRIANGLES_MIN, MAX_LOD_LEVELS, VOLUME_CHANGE_MAX, VOLUME_CHANGE_MIN,
};
use crate::theme;
use crate::theme::{color, size};
use crate::widgets::{
    Tip, labeled_checkbox, labeled_choice, labeled_log_slider_with_value,
    labeled_slider_with_value, panel_grid, tip,
};

/// The simplifier configuration both simplifying operations share: algorithm,
/// attribute weights and the option flags. `id` prefixes the widget ids so the
/// two operations' grids never collide.
///
/// One editor rather than two copies, matching the single [`SimplifySettings`]
/// the two parameter structs embed — a setting added there shows up in both.
fn simplify_settings(ui: &mut egui::Ui, id: &str, edited: &mut SimplifySettings) {
    panel_grid(ui, &format!("{id}_algorithm"), |ui| {
        labeled_choice(
            ui,
            Tip::new(keys::ui_opt::ALGORITHM)
                .describe(keys::ui_opt::ALGORITHM_DESCRIPTION)
                .page(Page::OptOperations),
            &format!("{id}_algo"),
            &mut edited.algorithm,
            SimplifyAlgorithm::ALL,
            labels::simplify_algorithm,
        );
    });

    if edited.algorithm == SimplifyAlgorithm::WithAttributes {
        ui.add_space(size::PANEL_ROW_GAP);
        tip(
            ui.label(keys::ui_opt::ATTRIBUTE_WEIGHTS),
            Tip::new(keys::ui_opt::ATTRIBUTE_WEIGHTS)
                .describe(keys::ui_opt::ATTRIBUTE_WEIGHTS_DESCRIPTION)
                .page(Page::OptSimplify),
        );
        panel_grid(ui, &format!("{id}_weights"), |ui| {
            let AttributeWeights {
                normal,
                uv,
                color: vertex_color,
            } = &mut edited.attribute_weights;
            labeled_slider_with_value(
                ui,
                Tip::new(keys::ui_opt::NORMALS).page(Page::OptOperations),
                normal,
                ATTRIBUTE_WEIGHT_MIN..=ATTRIBUTE_WEIGHT_MAX,
                2,
            );
            labeled_slider_with_value(
                ui,
                Tip::new(keys::ui_opt::UVS).page(Page::OptOperations),
                uv,
                ATTRIBUTE_WEIGHT_MIN..=ATTRIBUTE_WEIGHT_MAX,
                2,
            );
            labeled_slider_with_value(
                ui,
                Tip::new(keys::ui_opt::COLORS).page(Page::OptOperations),
                vertex_color,
                ATTRIBUTE_WEIGHT_MIN..=ATTRIBUTE_WEIGHT_MAX,
                2,
            );
        });
        ui.label(
            egui::RichText::from(keys::ui_opt::ATTRIBUTE_WEIGHTS_EXPLAINED)
                .color(color::TEXT_MUTED),
        );
    }

    // The sloppy simplifier ignores topology by construction, which is what most
    // of these flags exist to modulate — showing them would imply an effect they
    // do not have.
    if edited.algorithm != SimplifyAlgorithm::Sloppy {
        ui.add_space(size::PANEL_ROW_GAP);
        ui.collapsing(keys::ui_opt::SIMPLIFIER_OPTIONS, |ui| {
            let SimplifyFlags {
                lock_border,
                error_absolute,
                prune,
                regularize,
                regularize_light,
                permissive,
                preserve_folds,
                clamp_attribute_error,
            } = &mut edited.flags;
            ui.checkbox(lock_border, keys::ui_opt::LOCK_BORDER)
                .on_hover_text(keys::ui_opt::LOCK_BORDER_DESCRIPTION);
            ui.checkbox(error_absolute, keys::ui_opt::ABSOLUTE_ERROR)
                .on_hover_text(keys::ui_opt::ABSOLUTE_ERROR_DESCRIPTION);
            ui.checkbox(prune, keys::ui_opt::PRUNE_WHILE_SIMPLIFYING)
                .on_hover_text(keys::ui_opt::PRUNE_WHILE_SIMPLIFYING_DESCRIPTION);
            ui.checkbox(regularize, keys::ui_opt::REGULARIZE)
                .on_hover_text(keys::ui_opt::REGULARIZE_DESCRIPTION);
            ui.checkbox(regularize_light, keys::ui_opt::REGULARIZE_LIGHT)
                .on_hover_text(keys::ui_opt::REGULARIZE_LIGHT_DESCRIPTION);
            ui.checkbox(permissive, keys::ui_opt::COLLAPSE_ACROSS_SEAMS)
                .on_hover_text(keys::ui_opt::COLLAPSE_ACROSS_SEAMS_DESCRIPTION);
            ui.checkbox(preserve_folds, keys::ui_opt::PRESERVE_FOLDS)
                .on_hover_text(keys::ui_opt::PRESERVE_FOLDS_DESCRIPTION);
            // Clamping bounds the *attribute* error, which only the
            // attribute-aware simplifier computes; elsewhere it would do nothing.
            if edited.algorithm == SimplifyAlgorithm::WithAttributes {
                ui.checkbox(clamp_attribute_error, keys::ui_opt::CLAMP_ATTRIBUTE_ERROR)
                    .on_hover_text(keys::ui_opt::CLAMP_ATTRIBUTE_ERROR_DESCRIPTION);
            }
        });
    }

    // Limits on how much an object may change, whatever its target: off unless
    // switched on, for every algorithm.
    ui.add_space(size::PANEL_ROW_GAP);
    ui.collapsing(keys::ui_opt::QUALITY_LIMITS, |ui| {
        panel_grid(ui, &format!("{id}_limits"), |ui| {
            quality_limit(
                ui,
                Tip::new(keys::ui_opt::LIMIT_VOLUME)
                    .describe(keys::ui_opt::LIMIT_VOLUME_DESCRIPTION)
                    .page(Page::OptSimplify),
                Tip::new(keys::ui_opt::MAX_VOLUME_CHANGE)
                    .describe(keys::ui_opt::MAX_VOLUME_CHANGE_DESCRIPTION)
                    .page(Page::OptSimplify),
                &mut edited.limits.max_volume_change,
                VOLUME_CHANGE_MIN..=VOLUME_CHANGE_MAX,
                0.05,
            );
            quality_limit(
                ui,
                Tip::new(keys::ui_opt::LIMIT_DISTANCE)
                    .describe(keys::ui_opt::LIMIT_DISTANCE_DESCRIPTION)
                    .page(Page::OptSimplify),
                Tip::new(keys::ui_opt::MAX_DISTANCE)
                    .describe(keys::ui_opt::MAX_DISTANCE_DESCRIPTION)
                    .page(Page::OptSimplify),
                &mut edited.limits.max_distance,
                DISTANCE_LIMIT_MIN..=DISTANCE_LIMIT_MAX,
                0.01,
            );
        });
    });
}

/// One quality limit as the Inspector edits it: a checkbox that switches it on at
/// `default`, and while it is on, its percentage on a log rail — a limit can be a
/// hundredth of a percent or a half.
///
/// The share is written back only when the slider moved: turning it into a
/// percentage and back every frame would nudge the `f32`, and the stack would
/// count as edited — and re-run — on every frame.
fn quality_limit(
    ui: &mut egui::Ui,
    switch: Tip,
    amount: Tip,
    limit: &mut Option<f32>,
    range: std::ops::RangeInclusive<f32>,
    default: f32,
) {
    let mut on = limit.is_some();
    labeled_checkbox(ui, switch, &mut on);
    match (on, *limit) {
        (false, Some(_)) => *limit = None,
        (true, None) => *limit = Some(default),
        _ => {}
    }
    if let Some(share) = limit {
        let mut percent = *share * 100.0;
        if labeled_log_slider_with_value(
            ui,
            amount,
            &mut percent,
            range.start() * 100.0..=range.end() * 100.0,
            2,
        ) {
            *share = percent / 100.0;
        }
    }
}

/// The target / error-limit pair one simplify run is aimed at — a LOD level's
/// target, and equally the Reduce operation's single one. The target is a share or
/// a count, both kept, so switching between them gives back what each was.
fn simplify_target(ui: &mut egui::Ui, id: &str, target: &mut LodLevel) {
    panel_grid(ui, id, |ui| {
        labeled_choice(
            ui,
            Tip::new(keys::ui_opt::TARGET_MODE)
                .describe(keys::ui_opt::TARGET_MODE_DESCRIPTION)
                .page(Page::OptSimplify),
            &format!("{id}_mode"),
            &mut target.target_mode,
            TargetMode::ALL,
            labels::target_mode,
        );
        match target.target_mode {
            TargetMode::Ratio => {
                labeled_slider_with_value(
                    ui,
                    Tip::new(keys::ui_opt::TRIANGLES)
                        .describe(keys::ui_opt::TRIANGLES_DESCRIPTION)
                        .page(Page::OptOperations),
                    &mut target.target_ratio,
                    LOD_RATIO_MIN..=LOD_RATIO_MAX,
                    3,
                );
            }
            // A log rail: a budget is 300 for a bolt and 30,000 for a hero, and on a
            // linear one every small part would sit in the first pixel. The box
            // beside it takes a typed number.
            TargetMode::Triangles => {
                labeled_log_slider_with_value(
                    ui,
                    Tip::new(keys::ui_opt::TRIANGLE_COUNT)
                        .describe(keys::ui_opt::TRIANGLE_COUNT_DESCRIPTION)
                        .page(Page::OptSimplify),
                    &mut target.target_triangles,
                    LOD_TRIANGLES_MIN..=LOD_TRIANGLES_MAX,
                    0,
                );
            }
        }
        labeled_slider_with_value(
            ui,
            Tip::new(keys::ui_opt::ERROR_LIMIT)
                .describe(keys::ui_opt::ERROR_LIMIT_DESCRIPTION)
                .page(Page::OptOperations),
            &mut target.target_error,
            LOD_ERROR_MIN..=LOD_ERROR_MAX,
            4,
        );
    });
}

/// The in-place Reduce editor: the shared simplifier settings against one target.
pub(super) fn reduce(ui: &mut egui::Ui, params: ReduceParams) -> Option<ReduceParams> {
    let mut edited = params;

    simplify_settings(ui, "opt_reduce", &mut edited.simplify);

    ui.add_space(size::PANEL_ROW_GAP);
    ui.separator();
    ui.add_space(size::PANEL_ROW_GAP);
    simplify_target(ui, "opt_reduce_target", &mut edited.target);

    ui.add_space(size::PANEL_ROW_GAP);
    ui.label(egui::RichText::from(keys::ui_opt::REDUCE_EXPLAINED).color(color::TEXT_MUTED));

    (edited != params).then_some(edited)
}

/// The LOD chain editor: the shared simplifier settings, plus the per-level
/// ratio / error rows.
pub(super) fn lods(ui: &mut egui::Ui, params: LodParams) -> Option<LodParams> {
    let mut edited = params.clone();

    simplify_settings(ui, "opt_lod", &mut edited.simplify);

    ui.add_space(size::PANEL_ROW_GAP);
    ui.separator();
    ui.horizontal(|ui| {
        ui.label(keys::ui_opt::LEVELS);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled(edited.levels.len() < MAX_LOD_LEVELS, egui::Button::new("+"))
                .on_hover_text(keys::ui_opt::ADD_LEVEL)
                .clicked()
            {
                // A new level continues the halving the defaults establish, so
                // adding one lands somewhere sensible rather than at a duplicate
                // of the level above it. It keeps that level's error limit and
                // kind of target: the defaults hold one limit down the chain.
                let previous = edited.levels.last().copied().unwrap_or(LodLevel::default());
                // Halving either kind of target: the level continues the chain in
                // whichever the one above it is given in.
                edited.levels.push(LodLevel {
                    target_ratio: (previous.target_ratio * 0.5).max(LOD_RATIO_MIN),
                    target_triangles: (previous.target_triangles / 2).max(LOD_TRIANGLES_MIN),
                    ..previous
                });
            }
        });
    });

    let mut remove: Option<usize> = None;
    for (index, level) in edited.levels.iter_mut().enumerate() {
        ui.add_space(size::PANEL_ROW_GAP);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(keys::ui_opt::lod_level((index + 1) as f64))
                    .color(color::TEXT_MUTED),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(theme::REMOVE_GLYPH)
                    .on_hover_text(keys::ui_opt::REMOVE_LEVEL)
                    .clicked()
                {
                    remove = Some(index);
                }
            });
        });
        simplify_target(ui, &format!("opt_lod_level_{index}"), level);
    }
    if let Some(index) = remove {
        edited.levels.remove(index);
    }

    ui.add_space(size::PANEL_ROW_GAP);
    ui.label(egui::RichText::from(keys::ui_opt::LOD_EXPLAINED).color(color::TEXT_MUTED));

    (edited != params).then_some(edited)
}
