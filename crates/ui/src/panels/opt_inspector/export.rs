//! The export settings, what they will write, and the Export button.

use review_optimize::{
    ExportFileType, ExportOptions, FbxFormat, GlbTangents, HierarchyMode, LodPackaging,
};

use crate::docs::Page;
use crate::keys;
use crate::labels;
use crate::opt_state::OptIntent;
use crate::state::UiState;
use crate::theme::{color, size};
use crate::widgets::{Tip, labeled_checkbox, labeled_choice, panel_grid, tip_body, wide_button};

/// The export settings and the Export action.
pub(super) fn body(ui: &mut egui::Ui, state: &mut UiState) -> Option<OptIntent> {
    ui.heading(keys::ui_opt::EXPORT_SETTINGS);
    ui.add_space(size::PANEL_ROW_GAP);
    ui.label(egui::RichText::from(keys::ui_opt::EXPORT_EXPLAINED).color(color::TEXT_MUTED));
    ui.add_space(size::PANEL_ROW_GAP);
    ui.separator();

    let current = state.opt.stack.export;
    let mut edited = current;

    panel_grid(ui, "opt_export", |ui| {
        labeled_choice(
            ui,
            Tip::new(keys::ui_opt::EXPORT_FILE_TYPE).page(Page::OptOperations),
            "opt_export_file_type",
            &mut edited.file_type,
            ExportFileType::ALL,
            labels::export_file_type,
        );
        labeled_choice(
            ui,
            Tip::new(keys::ui_opt::EXPORT_PACKAGING).page(Page::OptOperations),
            "opt_export_packaging",
            &mut edited.packaging,
            LodPackaging::ALL,
            labels::lod_packaging,
        );
        labeled_choice(
            ui,
            Tip::new(keys::ui_opt::EXPORT_HIERARCHY).page(Page::OptOperations),
            "opt_export_hierarchy",
            &mut edited.hierarchy,
            HierarchyMode::ALL,
            labels::hierarchy_mode,
        );
        // Each file type's own settings: FBX's encoding; glb's custom attributes.
        match edited.file_type {
            ExportFileType::Fbx => labeled_choice(
                ui,
                Tip::new(keys::ui_opt::EXPORT_FORMAT).page(Page::OptOperations),
                "opt_export_format",
                &mut edited.format,
                FbxFormat::ALL,
                labels::fbx_format,
            ),
            ExportFileType::Glb => {
                labeled_choice(
                    ui,
                    Tip::new(keys::ui_opt::EXPORT_TANGENTS)
                        .describe(keys::ui_opt::EXPORT_TANGENTS_DESCRIPTION)
                        .page(Page::OptOperations),
                    "opt_export_tangents",
                    &mut edited.glb_tangents,
                    GlbTangents::ALL,
                    labels::glb_tangents,
                );
                let mut keep = !edited.strip_custom_attributes;
                labeled_checkbox(
                    ui,
                    Tip::new(keys::ui_opt::EXPORT_KEEP_CUSTOM)
                        .describe(keys::ui_opt::EXPORT_KEEP_CUSTOM_DESCRIPTION)
                        .page(Page::OptOperations),
                    &mut keep,
                );
                edited.strip_custom_attributes = !keep;
            }
        }
    });

    if edited != current {
        state.opt.edit_stack(|stack| stack.export = edited);
    }

    ui.add_space(size::PANEL_ROW_GAP);
    describe_export(ui, edited, state.opt.level_count());

    ui.add_space(size::PANEL_ROW_GAP);
    ui.separator();
    ui.add_space(size::PANEL_ROW_GAP);

    let ready = state.opt.has_result() && !state.opt.processing;
    let response = ui.add_enabled(
        ready,
        wide_button(keys::ui_opt::EXPORT_BUTTON, ui.available_width()),
    );
    let response = if state.opt.processing {
        response.on_disabled_hover_text(keys::ui_opt::EXPORT_WAITING)
    } else if !state.opt.has_result() {
        response.on_disabled_hover_ui(|ui| {
            tip_body(
                ui,
                keys::ui_opt::EXPORT_NOTHING,
                keys::ui_opt::EXPORT_NOTHING_DESCRIPTION,
            );
        })
    } else {
        response
    };
    response.clicked().then_some(OptIntent::Export)
}

/// Spell out what the chosen settings will actually produce, so the choice is
/// checkable before a file dialog opens rather than after.
fn describe_export(ui: &mut egui::Ui, options: ExportOptions, levels: usize) {
    let levels = levels.max(1);
    // With no LOD chain there is only the processed mesh, which stands in for the
    // source asset — so neither packaging has anything to suffix, and naming a
    // "_LOD0" would describe a file the export does not write.
    let packaging = match options.packaging {
        _ if levels == 1 => {
            review_localization::tr(keys::ui_opt::PACKAGING_SINGLE_ONE_LEVEL).into_owned()
        }
        LodPackaging::SingleFileSuffixed => {
            keys::ui_opt::packaging_single_explained((levels - 1) as f64)
        }
        LodPackaging::FilePerLod => keys::ui_opt::packaging_file_per_lod_explained(levels as f64),
    };
    let hierarchy = match options.hierarchy {
        HierarchyMode::Rebuild => keys::ui_opt::HIERARCHY_REBUILD_EXPLAINED,
        HierarchyMode::FlatBaked => keys::ui_opt::HIERARCHY_FLAT_EXPLAINED,
    };
    ui.label(egui::RichText::new(packaging).color(color::TEXT_MUTED));
    ui.label(egui::RichText::from(hierarchy).color(color::TEXT_MUTED));
}
