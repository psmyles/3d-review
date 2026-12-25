//! UV Seams tool options: the edge color, and — for multi-UV-set models — which
//! UV set the seam test reads.
//!
//! There is deliberately no thickness control: the scene's line pipeline draws at
//! a fixed 1px hardware width, so the color is the whole of what separates a seam
//! from the wireframe edge underneath it.

use super::uv_set_row;
use crate::docs::Page;
use crate::keys;
use crate::state::{UiState, UvSeamPanelState};
use crate::theme::color;
use crate::widgets::{Tip, color_swatch_row, panel_footer, panel_grid};

/// This panel's page in the manual, opened by its footer's `?`.
const PAGE: Page = Page::PanelsUvSeams;

pub(super) fn body(ui: &mut egui::Ui, state: &mut UiState) {
    panel_grid(ui, "uv_seams", |ui| {
        color_swatch_row(
            ui,
            Tip::new(keys::ui_panels::LINE_COLOR)
                .describe(keys::ui_panels::LINE_COLOR_DESCRIPTION)
                .page(PAGE),
            &mut state.uv_seams.color,
            &color::UV_SEAM_SWATCHES,
        );
        uv_set_row(
            ui,
            PAGE,
            "uv_seam_channel",
            &mut state.uv_seams.uv_channel,
            &state.uv_sets,
        );
    });
    ui.separator();
    if panel_footer(ui, PAGE).clicked() {
        state.uv_seams = UvSeamPanelState::default();
    }
}
