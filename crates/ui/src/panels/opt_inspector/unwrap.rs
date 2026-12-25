//! Unwrap UVs' settings.

use review_model::ModelData;
use review_optimize::{ExistingSeams, Flattening, SeamSource, UnwrapParams, UvLayout};

use crate::docs::Page;
use crate::keys;
use crate::labels;
use crate::state::range::{
    UNWRAP_CREASE_MAX, UNWRAP_CREASE_MIN, UNWRAP_DENSITY_MAX, UNWRAP_DENSITY_MIN,
    UNWRAP_MAX_STRETCH_MAX, UNWRAP_MAX_STRETCH_MIN, UNWRAP_PADDING_MAX, UNWRAP_RESOLUTION_MAX,
    UNWRAP_RESOLUTION_MIN, UV_SET_MAX,
};
use crate::theme::size;
use crate::widgets::{
    Tip, labeled_checkbox, labeled_choice, labeled_combo, labeled_log_slider_with_value,
    labeled_slider_with_value, panel_grid,
};

/// The Unwrap operation's settings, in the order an unwrap runs and the way
/// Blender's and Maya's unwrap options read: which UV set to write and which
/// existing UVs to learn from, then where to cut (**Seams**), how to flatten
/// (**Unfold**) and where the islands go (**Layout**). The attribute choice
/// lists what `model` carries — its custom attributes and its UV sets — plus
/// whatever the settings name that it does not (a preset made for another
/// model).
pub(super) fn settings(
    ui: &mut egui::Ui,
    params: &UnwrapParams,
    model: &ModelData,
) -> Option<UnwrapParams> {
    let mut edited = params.clone();
    let uv_sets = model.stats.uv_set_count as u32;
    let mut seams: Vec<SeamSource> = vec![SeamSource::None];
    seams.extend(
        model
            .custom_attributes
            .iter()
            .map(|attribute| SeamSource::Attribute(attribute.name.clone())),
    );
    seams.extend((0..uv_sets).map(SeamSource::UvSetU));
    if !seams.contains(&edited.seams) {
        seams.push(edited.seams.clone());
    }

    panel_grid(ui, "opt_unwrap", |ui| {
        uv_set_row(
            ui,
            Tip::new(keys::ui_opt::UNWRAP_TARGET_SET)
                .describe(keys::ui_opt::UNWRAP_TARGET_SET_DESCRIPTION)
                .page(Page::OptUnwrap),
            "opt_unwrap_target_set",
            &mut edited.target_set,
            model,
            true,
        );
        existing_uvs_row(ui, &mut edited.reference_set, model);
    });
    let existing = edited.reference_set.is_some();

    section(
        ui,
        keys::ui_opt::UNWRAP_SECTION_SEAMS,
        "opt_unwrap_seams_section",
        |ui| {
            panel_grid(ui, "opt_unwrap_seams", |ui| {
                if existing {
                    labeled_choice(
                        ui,
                        Tip::new(keys::ui_opt::UNWRAP_EXISTING_SEAMS)
                            .describe(keys::ui_opt::UNWRAP_EXISTING_SEAMS_DESCRIPTION)
                            .page(Page::OptUnwrap),
                        "opt_unwrap_existing_seams",
                        &mut edited.existing_seams,
                        ExistingSeams::ALL,
                        labels::existing_seams,
                    );
                }
                labeled_checkbox(
                    ui,
                    Tip::new(keys::ui_opt::UNWRAP_SHARP_EDGES)
                        .describe(keys::ui_opt::UNWRAP_SHARP_EDGES_DESCRIPTION)
                        .page(Page::OptUnwrap),
                    &mut edited.split_at_creases,
                );
                if edited.split_at_creases {
                    labeled_slider_with_value(
                        ui,
                        Tip::new(keys::ui_opt::UNWRAP_SHARP_ANGLE)
                            .describe(keys::ui_opt::UNWRAP_SHARP_ANGLE_DESCRIPTION)
                            .page(Page::OptUnwrap),
                        &mut edited.crease_angle,
                        UNWRAP_CREASE_MIN..=UNWRAP_CREASE_MAX,
                        0,
                    );
                }
                labeled_combo(
                    ui,
                    Tip::new(keys::ui_opt::UNWRAP_ATTRIBUTE)
                        .describe(keys::ui_opt::UNWRAP_ATTRIBUTE_DESCRIPTION)
                        .page(Page::OptUnwrap),
                    "opt_unwrap_seams",
                    labels::seam_source(&edited.seams),
                    |ui| {
                        for seam in &seams {
                            ui.selectable_value(
                                &mut edited.seams,
                                seam.clone(),
                                labels::seam_source(seam),
                            );
                        }
                    },
                );
                labeled_slider_with_value(
                    ui,
                    Tip::new(keys::ui_opt::UNWRAP_MAX_STRETCH)
                        .describe(keys::ui_opt::UNWRAP_MAX_STRETCH_DESCRIPTION)
                        .page(Page::OptUnwrap),
                    &mut edited.max_stretch,
                    UNWRAP_MAX_STRETCH_MIN..=UNWRAP_MAX_STRETCH_MAX,
                    2,
                );
            });
        },
    );

    section(
        ui,
        keys::ui_opt::UNWRAP_SECTION_UNFOLD,
        "opt_unwrap_unfold_section",
        |ui| {
            panel_grid(ui, "opt_unwrap_unfold", |ui| {
                labeled_choice(
                    ui,
                    Tip::new(keys::ui_opt::UNWRAP_METHOD)
                        .describe(keys::ui_opt::UNWRAP_METHOD_DESCRIPTION)
                        .page(Page::OptUnwrap),
                    "opt_unwrap_flattening",
                    &mut edited.flattening,
                    Flattening::ALL,
                    labels::flattening,
                );
            });
        },
    );

    section(
        ui,
        keys::ui_opt::UNWRAP_SECTION_LAYOUT,
        "opt_unwrap_layout_section",
        |ui| {
            panel_grid(ui, "opt_unwrap_layout", |ui| {
                labeled_choice(
                    ui,
                    Tip::new(keys::ui_opt::UNWRAP_LAYOUT)
                        .describe(keys::ui_opt::UNWRAP_LAYOUT_DESCRIPTION)
                        .page(Page::OptUnwrap),
                    "opt_unwrap_layout",
                    &mut edited.layout,
                    UvLayout::ALL,
                    labels::uv_layout,
                );
                match edited.layout {
                    UvLayout::Atlas => {
                        labeled_log_slider_with_value(
                            ui,
                            Tip::new(keys::ui_opt::UNWRAP_TEXTURE_SIZE)
                                .describe(keys::ui_opt::UNWRAP_TEXTURE_SIZE_DESCRIPTION)
                                .page(Page::OptUnwrap),
                            &mut edited.resolution,
                            UNWRAP_RESOLUTION_MIN..=UNWRAP_RESOLUTION_MAX,
                            0,
                        );
                        labeled_slider_with_value(
                            ui,
                            Tip::new(keys::ui_opt::UNWRAP_PADDING)
                                .describe(keys::ui_opt::UNWRAP_PADDING_DESCRIPTION)
                                .page(Page::OptUnwrap),
                            &mut edited.padding,
                            0..=UNWRAP_PADDING_MAX,
                            0,
                        );
                        rotate_row(ui, &mut edited.rotate);
                    }
                    UvLayout::Tiled => {
                        labeled_log_slider_with_value(
                            ui,
                            Tip::new(keys::ui_opt::UNWRAP_DENSITY)
                                .describe(keys::ui_opt::UNWRAP_DENSITY_DESCRIPTION)
                                .page(Page::OptUnwrap),
                            &mut edited.density,
                            UNWRAP_DENSITY_MIN..=UNWRAP_DENSITY_MAX,
                            3,
                        );
                        if existing {
                            labeled_checkbox(
                                ui,
                                Tip::new(keys::ui_opt::UNWRAP_ALIGN)
                                    .describe(keys::ui_opt::UNWRAP_ALIGN_DESCRIPTION)
                                    .page(Page::OptUnwrap),
                                &mut edited.align_to_reference,
                            );
                        }
                        if existing && edited.align_to_reference {
                            labeled_checkbox(
                                ui,
                                Tip::new(keys::ui_opt::UNWRAP_KEEP_BETTER)
                                    .describe(keys::ui_opt::UNWRAP_KEEP_BETTER_DESCRIPTION)
                                    .page(Page::OptUnwrap),
                                &mut edited.keep_better,
                            );
                        } else {
                            rotate_row(ui, &mut edited.rotate);
                        }
                    }
                }
            });
        },
    );
    (edited != *params).then_some(edited)
}

/// One of the Unwrap's sections: a header that folds, open to start with.
fn section(
    ui: &mut egui::Ui,
    title: review_localization::Key,
    salt: &str,
    contents: impl FnOnce(&mut egui::Ui),
) {
    ui.add_space(size::PANEL_ROW_GAP);
    egui::CollapsingHeader::new(title)
        .id_salt(salt)
        .default_open(true)
        .show(ui, contents);
}

fn rotate_row(ui: &mut egui::Ui, rotate: &mut bool) {
    labeled_checkbox(
        ui,
        Tip::new(keys::ui_opt::UNWRAP_ROTATE)
            .describe(keys::ui_opt::UNWRAP_ROTATE_DESCRIPTION)
            .page(Page::OptUnwrap),
        rotate,
    );
}

/// The existing UVs the unwrap learns from: none, or one of the model's sets
/// (or one the stack names that the model lacks, so the dropdown never hides
/// what the operation will do).
fn existing_uvs_row(ui: &mut egui::Ui, reference: &mut Option<u32>, model: &ModelData) {
    let count = (model.stats.uv_set_count as u32).min(UV_SET_MAX + 1);
    let name = |set: Option<u32>| -> String {
        match set {
            None => review_localization::tr(keys::ui_opt::UNWRAP_EXISTING_NONE).into_owned(),
            Some(set) => labels::uv_set(set, Some(&model.uv_set_label(set as usize))),
        }
    };
    let mut choices: Vec<Option<u32>> = std::iter::once(None).chain((0..count).map(Some)).collect();
    if !choices.contains(reference) {
        choices.push(*reference);
    }
    labeled_choice(
        ui,
        Tip::new(keys::ui_opt::UNWRAP_EXISTING)
            .describe(keys::ui_opt::UNWRAP_EXISTING_DESCRIPTION)
            .page(Page::OptUnwrap),
        "opt_unwrap_reference_set",
        reference,
        choices,
        name,
    );
}

/// A UV set dropdown: each of the model's sets by its name, and, where a set
/// can be written, a new one after its last. A set the stack names that the
/// model does not have (a preset made for another model) is listed too, so
/// the dropdown never hides what the operation will do.
fn uv_set_row(
    ui: &mut egui::Ui,
    label: Tip,
    id: &str,
    set: &mut u32,
    model: &ModelData,
    offer_new: bool,
) {
    let count = (model.stats.uv_set_count as u32).min(UV_SET_MAX + 1);
    let name = |set: u32| -> String {
        let name = (set < count).then(|| model.uv_set_label(set as usize));
        labels::uv_set(set, name.as_deref())
    };
    let mut choices: Vec<u32> = (0..count).collect();
    if offer_new && count <= UV_SET_MAX {
        choices.push(count);
    }
    if !choices.contains(set) {
        choices.push(*set);
    }
    labeled_choice(ui, label, id, set, choices, name);
}
