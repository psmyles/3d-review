//! The settings of the operations that make a surface anew - Remesh, Shrinkwrap and
//! Convex Hull - and of its normals, which a rebuild can generate as Recalculate
//! Normals does.

use review_optimize::{
    HullParams, NormalMode, NormalParams, NormalWeighting, RemeshDensity, RemeshParams,
    RemeshTopology, ShellTarget, ShrinkwrapMethod, ShrinkwrapParams,
};

use crate::docs::Page;
use crate::keys;
use crate::labels;
use crate::state::range::{
    NORMAL_CREASE_MAX, NORMAL_CREASE_MIN, NORMAL_SMOOTHING_MAX, NORMAL_SMOOTHING_MIN,
    REMESH_ADAPTIVE_MAX, REMESH_ADAPTIVE_MIN, REMESH_CREASE_MAX, REMESH_CREASE_MIN,
    REMESH_FACES_MAX, REMESH_FACES_MIN, REMESH_RATIO_MAX, REMESH_RATIO_MIN, REMESH_SMOOTH_MAX,
    SHRINKWRAP_OFFSET_MAX, SHRINKWRAP_OFFSET_MIN, SHRINKWRAP_RESOLUTION_MAX,
    SHRINKWRAP_RESOLUTION_MIN, SHRINKWRAP_TARGET_RATIO_MAX, SHRINKWRAP_TARGET_RATIO_MIN,
    SHRINKWRAP_TARGET_TRIANGLES_MAX, SHRINKWRAP_TARGET_TRIANGLES_MIN,
    SHRINKWRAP_VOXEL_RESOLUTION_MAX, SHRINKWRAP_VOXEL_RESOLUTION_MIN,
};
use crate::theme::{color, size};
use crate::widgets::{
    Tip, grid_control, grid_label_tip, labeled_checkbox, labeled_choice, labeled_slider_with_value,
    panel_grid, parse_patterns, pattern_field,
};

/// Returns the edited parameters only when they actually changed.
///
/// Two rows are conditional rather than always present: the density row shows a
/// ratio *or* a face count (they are alternatives, and showing both would invite
/// setting one and reading the other), and the crease angle only appears with
/// sharp-edge detection on, which is the only thing that reads it.
pub(super) fn remesh(ui: &mut egui::Ui, params: RemeshParams) -> Option<RemeshParams> {
    let mut edited = params;
    panel_grid(ui, "opt_remesh", |ui| {
        labeled_choice(
            ui,
            Tip::new(keys::ui_opt::REMESH_TOPOLOGY)
                .describe(keys::ui_opt::REMESH_TOPOLOGY_DESCRIPTION)
                .page(Page::OptRemesh),
            "opt_remesh_topology",
            &mut edited.topology,
            RemeshTopology::ALL,
            labels::remesh_topology,
        );
        labeled_choice(
            ui,
            Tip::new(keys::ui_opt::REMESH_DENSITY)
                .describe(keys::ui_opt::REMESH_DENSITY_DESCRIPTION)
                .page(Page::OptRemesh),
            "opt_remesh_density",
            &mut edited.density,
            RemeshDensity::ALL,
            labels::remesh_density,
        );
        match edited.density {
            RemeshDensity::Ratio => {
                labeled_slider_with_value(
                    ui,
                    Tip::new(keys::ui_opt::REMESH_RATIO)
                        .describe(keys::ui_opt::REMESH_RATIO_DESCRIPTION)
                        .page(Page::OptRemesh),
                    &mut edited.ratio,
                    REMESH_RATIO_MIN..=REMESH_RATIO_MAX,
                    2,
                );
            }
            RemeshDensity::Absolute => {
                labeled_slider_with_value(
                    ui,
                    Tip::new(keys::ui_opt::REMESH_FACES)
                        .describe(keys::ui_opt::REMESH_FACES_DESCRIPTION)
                        .page(Page::OptRemesh),
                    &mut edited.faces,
                    REMESH_FACES_MIN..=REMESH_FACES_MAX,
                    0,
                );
            }
        }
        labeled_checkbox(
            ui,
            Tip::new(keys::ui_opt::REMESH_SHARP_EDGES)
                .describe(keys::ui_opt::REMESH_SHARP_EDGES_DESCRIPTION)
                .page(Page::OptRemesh),
            &mut edited.sharp_edges,
        );
        if edited.sharp_edges {
            labeled_slider_with_value(
                ui,
                Tip::new(keys::ui_opt::REMESH_CREASE_ANGLE)
                    .describe(keys::ui_opt::REMESH_CREASE_ANGLE_DESCRIPTION)
                    .page(Page::OptRemesh),
                &mut edited.crease_angle,
                REMESH_CREASE_MIN..=REMESH_CREASE_MAX,
                0,
            );
        }
        labeled_checkbox(
            ui,
            Tip::new(keys::ui_opt::REMESH_ALIGN_BOUNDARIES)
                .describe(keys::ui_opt::REMESH_ALIGN_BOUNDARIES_DESCRIPTION)
                .page(Page::OptRemesh),
            &mut edited.align_to_boundaries,
        );
        labeled_slider_with_value(
            ui,
            Tip::new(keys::ui_opt::REMESH_SMOOTHING)
                .describe(keys::ui_opt::REMESH_SMOOTHING_DESCRIPTION)
                .page(Page::OptRemesh),
            &mut edited.smooth_iterations,
            0..=REMESH_SMOOTH_MAX,
            0,
        );
        labeled_slider_with_value(
            ui,
            Tip::new(keys::ui_opt::REMESH_ADAPTIVE)
                .describe(keys::ui_opt::REMESH_ADAPTIVE_DESCRIPTION)
                .page(Page::OptRemesh),
            &mut edited.adaptive_strength,
            REMESH_ADAPTIVE_MIN..=REMESH_ADAPTIVE_MAX,
            2,
        );
        normal_source_rows(
            ui,
            "opt_remesh_normals",
            &mut edited.normals,
            &mut edited.normal_params,
        );
    });

    ui.add_space(size::PANEL_ROW_GAP);
    ui.label(egui::RichText::from(keys::ui_opt::REMESH_EXPLAINED).color(color::TEXT_MUTED));

    (edited != params).then_some(edited)
}

/// Returns the edited parameters only when they actually changed.
///
/// The rows follow the method: each extraction reads its own settings, and
/// showing the other's would invite setting one and wondering why nothing
/// changed. Changing method goes through [`ShrinkwrapParams::set_method`], which
/// also resets the normals to that method's default.
pub(super) fn shrinkwrap(ui: &mut egui::Ui, params: ShrinkwrapParams) -> Option<ShrinkwrapParams> {
    let mut edited = params;
    panel_grid(ui, "opt_shrinkwrap", |ui| {
        let mut method = edited.method;
        labeled_choice(
            ui,
            Tip::new(keys::ui_opt::SHRINKWRAP_METHOD)
                .describe(keys::ui_opt::SHRINKWRAP_METHOD_DESCRIPTION)
                .page(Page::OptShrinkwrap),
            "opt_shrinkwrap_method",
            &mut method,
            ShrinkwrapMethod::ALL,
            labels::shrinkwrap_method,
        );
        edited.set_method(method);

        match edited.method {
            ShrinkwrapMethod::Winding => {
                labeled_slider_with_value(
                    ui,
                    Tip::new(keys::ui_opt::SHRINKWRAP_RESOLUTION)
                        .describe(keys::ui_opt::SHRINKWRAP_RESOLUTION_DESCRIPTION)
                        .page(Page::OptShrinkwrap),
                    &mut edited.resolution,
                    SHRINKWRAP_RESOLUTION_MIN..=SHRINKWRAP_RESOLUTION_MAX,
                    0,
                );
                labeled_slider_with_value(
                    ui,
                    Tip::new(keys::ui_opt::SHRINKWRAP_OFFSET)
                        .describe(keys::ui_opt::SHRINKWRAP_OFFSET_DESCRIPTION)
                        .page(Page::OptShrinkwrap),
                    &mut edited.offset,
                    SHRINKWRAP_OFFSET_MIN..=SHRINKWRAP_OFFSET_MAX,
                    3,
                );
            }
            ShrinkwrapMethod::Voxel => voxel_rows(ui, &mut edited),
        }
        shell_target_rows(ui, &mut edited);
        labeled_checkbox(
            ui,
            Tip::new(keys::ui_opt::SHRINKWRAP_LARGEST_SHELL)
                .describe(keys::ui_opt::SHRINKWRAP_LARGEST_SHELL_DESCRIPTION)
                .page(Page::OptShrinkwrap),
            &mut edited.keep_largest_shell,
        );
        normal_source_rows(
            ui,
            "opt_shrinkwrap_normals",
            &mut edited.normals,
            &mut edited.normal_params,
        );
    });

    ui.add_space(size::PANEL_ROW_GAP);
    ui.label(egui::RichText::from(keys::ui_opt::SHRINKWRAP_EXPLAINED).color(color::TEXT_MUTED));

    (edited != params).then_some(edited)
}

/// The voxel method's own rows, inside the Shrinkwrap grid.
fn voxel_rows(ui: &mut egui::Ui, edited: &mut ShrinkwrapParams) {
    labeled_slider_with_value(
        ui,
        Tip::new(keys::ui_opt::SHRINKWRAP_VOXEL_RESOLUTION)
            .describe(keys::ui_opt::SHRINKWRAP_VOXEL_RESOLUTION_DESCRIPTION)
            .page(Page::OptShrinkwrap),
        &mut edited.voxel_resolution,
        SHRINKWRAP_VOXEL_RESOLUTION_MIN..=SHRINKWRAP_VOXEL_RESOLUTION_MAX,
        0,
    );
    labeled_checkbox(
        ui,
        Tip::new(keys::ui_opt::SHRINKWRAP_FIT_SURFACE)
            .describe(keys::ui_opt::SHRINKWRAP_FIT_SURFACE_DESCRIPTION)
            .page(Page::OptShrinkwrap),
        &mut edited.voxel_solve,
    );
    labeled_checkbox(
        ui,
        Tip::new(keys::ui_opt::SHRINKWRAP_TWO_SIDED)
            .describe(keys::ui_opt::SHRINKWRAP_TWO_SIDED_DESCRIPTION)
            .page(Page::OptShrinkwrap),
        &mut edited.voxel_shell,
    );
}

/// How far the current method's shell is reduced, inside the Shrinkwrap grid.
/// The amount row shows a ratio *or* a count, never both, as Remesh's density
/// does.
fn shell_target_rows(ui: &mut egui::Ui, edited: &mut ShrinkwrapParams) {
    let target = edited.target_mut();
    labeled_choice(
        ui,
        Tip::new(keys::ui_opt::SHRINKWRAP_TARGET)
            .describe(keys::ui_opt::SHRINKWRAP_TARGET_DESCRIPTION)
            .page(Page::OptShrinkwrap),
        "opt_shrinkwrap_target",
        target,
        ShellTarget::ALL,
        labels::shell_target,
    );
    match edited.target() {
        ShellTarget::Keep => return,
        ShellTarget::Ratio => {
            labeled_slider_with_value(
                ui,
                Tip::new(keys::ui_opt::SHRINKWRAP_TARGET_RATIO)
                    .describe(keys::ui_opt::SHRINKWRAP_TARGET_RATIO_DESCRIPTION)
                    .page(Page::OptShrinkwrap),
                &mut edited.target_ratio,
                SHRINKWRAP_TARGET_RATIO_MIN..=SHRINKWRAP_TARGET_RATIO_MAX,
                2,
            );
        }
        ShellTarget::Triangles => {
            labeled_slider_with_value(
                ui,
                Tip::new(keys::ui_opt::SHRINKWRAP_TARGET_TRIANGLES)
                    .describe(keys::ui_opt::SHRINKWRAP_TARGET_TRIANGLES_DESCRIPTION)
                    .page(Page::OptShrinkwrap),
                &mut edited.target_triangles,
                SHRINKWRAP_TARGET_TRIANGLES_MIN..=SHRINKWRAP_TARGET_TRIANGLES_MAX,
                0,
            );
        }
    }
    labeled_checkbox(
        ui,
        Tip::new(keys::ui_opt::SHRINKWRAP_EVEN_TRIANGLES)
            .describe(keys::ui_opt::SHRINKWRAP_EVEN_TRIANGLES_DESCRIPTION)
            .page(Page::OptShrinkwrap),
        &mut edited.regularize,
    );
}

pub(super) fn hull(ui: &mut egui::Ui, params: &HullParams) -> Option<HullParams> {
    let mut edited = params.clone();
    panel_grid(ui, "opt_hull", |ui| {
        grid_label_tip(
            ui,
            Tip::new(keys::ui_opt::HULL_OBJECTS)
                .describe(keys::ui_opt::HULL_OBJECTS_DESCRIPTION)
                .page(Page::OptHull),
        );
        grid_control(ui, |ui| {
            let id = egui::Id::new("opt_hull_objects");
            let hint = Some(keys::ui_audit::PATTERN_HINT);
            if let Some(text) = pattern_field(ui, id, &edited.objects.join(", "), hint) {
                edited.objects = parse_patterns(&text);
            }
        });
        ui.end_row();
        labeled_slider_with_value(
            ui,
            Tip::new(keys::ui_opt::HULL_MAX_VERTICES)
                .describe(keys::ui_opt::HULL_MAX_VERTICES_DESCRIPTION)
                .page(Page::OptHull),
            &mut edited.max_vertices,
            review_optimize::stack::HULL_VERTICES_MIN..=review_optimize::stack::HULL_VERTICES_MAX,
            0,
        );
    });
    (edited != *params).then_some(edited)
}

/// Returns the edited parameters only when they actually changed.
pub(super) fn normals(ui: &mut egui::Ui, params: NormalParams) -> Option<NormalParams> {
    let mut edited = params;
    panel_grid(ui, "opt_recalculate_normals", |ui| {
        normal_params_rows(ui, &mut edited);
    });
    ui.add_space(size::PANEL_ROW_GAP);
    ui.label(
        egui::RichText::from(keys::ui_opt::RECALCULATE_NORMALS_EXPLAINED).color(color::TEXT_MUTED),
    );
    (edited != params).then_some(edited)
}

/// The "Normals" choice a rebuilding operation offers — projected off the
/// original, or generated from the new surface — with the generation rows
/// shown only when they are what the choice reads.
fn normal_source_rows(
    ui: &mut egui::Ui,
    id: &str,
    mode: &mut NormalMode,
    params: &mut NormalParams,
) {
    labeled_choice(
        ui,
        Tip::new(keys::ui_opt::NORMAL_SOURCE)
            .describe(keys::ui_opt::NORMAL_SOURCE_DESCRIPTION)
            .page(Page::OptNormals),
        id,
        mode,
        NormalMode::ALL,
        labels::normal_mode,
    );
    if *mode == NormalMode::Generate {
        normal_params_rows(ui, params);
    }
}

/// The crease angle and smoothing rows, inside the caller's grid: shared by
/// Recalculate Normals and by every rebuild told to generate its normals, so the
/// same two numbers read the same wherever they appear.
fn normal_params_rows(ui: &mut egui::Ui, params: &mut NormalParams) {
    labeled_choice(
        ui,
        Tip::new(keys::ui_opt::NORMAL_WEIGHTING)
            .describe(keys::ui_opt::NORMAL_WEIGHTING_DESCRIPTION)
            .page(Page::OptNormals),
        "opt_normal_weighting",
        &mut params.weighting,
        NormalWeighting::ALL,
        labels::normal_weighting,
    );
    labeled_slider_with_value(
        ui,
        Tip::new(keys::ui_opt::NORMAL_CREASE_ANGLE)
            .describe(keys::ui_opt::NORMAL_CREASE_ANGLE_DESCRIPTION)
            .page(Page::OptNormals),
        &mut params.crease_angle,
        NORMAL_CREASE_MIN..=NORMAL_CREASE_MAX,
        0,
    );
    // Smoothing is meshoptimizer's, which only the default weighting uses.
    if params.weighting == NormalWeighting::AngleAndEdges {
        labeled_slider_with_value(
            ui,
            Tip::new(keys::ui_opt::NORMAL_SMOOTHING)
                .describe(keys::ui_opt::NORMAL_SMOOTHING_DESCRIPTION)
                .page(Page::OptNormals),
            &mut params.smoothing,
            NORMAL_SMOOTHING_MIN..=NORMAL_SMOOTHING_MAX,
            1,
        );
    }
}
