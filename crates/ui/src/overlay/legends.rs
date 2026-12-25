//! The cards under the toolbar that say how to read the viewport: which mesh is the
//! ghost in Opt's overlay, and what a diagnostic view's colours stand for.

use crate::opt_state::OptLayout;
use crate::state::{UiState, WorkspaceMode};
use crate::theme::{self, color, size};

/// The overlay layout's legend: which mesh is the shaded one and which is the
/// ghost drawn over it.
///
/// Without it the view is two meshes in one space with nothing saying which is
/// which — and the `X` swap silently exchanges them, so a reader who looked away
/// has no way back to the answer. Centred between the two stats cards, and drawn
/// only for the overlay, since the split labels its halves by their own cards.
///
/// An overdraw view draws the solid mesh's count in place of the scene, ghost
/// included, so then the legend names only the mesh being counted.
///
/// Returns the card's bottom edge, for anything stacked beneath it.
pub(super) fn draw_overlay_legend(
    ctx: &egui::Context,
    state: &UiState,
    toolbar_height: f32,
    left_inset: f32,
    right_inset: f32,
) -> Option<f32> {
    if state.mode != WorkspaceMode::Opt
        || state.opt.layout != OptLayout::Overlay
        || !state.opt.has_result()
    {
        return None;
    }
    let ghost_drawn = !state.replaces_scene();

    // The solid mesh is the one the A/B swap is *not* showing as the ghost.
    let solid = state.opt.side;
    let ghost = solid.swapped();
    // The legend names the ghost's style with the same words the status-bar
    // control uses, so the two read as the same setting.
    let ghost_style = review_localization::tr(crate::labels::ghost_style(state.opt.ghost_style));

    // The card is centred in the free viewport, so the panels' insets shift it by
    // half their difference rather than by either one.
    let offset = (left_inset - right_inset) * 0.5;
    let card = crate::widgets::stats_overlay_card_at(
        ctx,
        "opt_overlay_legend",
        crate::widgets::StatsCardSide::TopCenter,
        offset,
        toolbar_height,
        size::OPT_LEGEND_WIDTH,
        |ui| {
            ui.spacing_mut().item_spacing.y = size::STATS_ROW_SPACING;
            legend_row(
                ui,
                color::TEXT_VALUE,
                &crate::keys::ui_opt::legend_solid(
                    review_localization::tr(solid.label()).into_owned(),
                ),
            );
            if ghost_drawn {
                legend_row(
                    ui,
                    color::GHOST_XRAY,
                    &crate::keys::ui_opt::LegendGhost {
                        side: review_localization::tr(ghost.label()).into_owned(),
                        style: ghost_style.into_owned(),
                    }
                    .text(),
                );
            }
        },
    );
    Some(card.bottom())
}

/// The diagnostic views' key (Aud and Opt): the colour ramp and what its ends
/// and middle mean, in the profile's own numbers. Centred like the overlay
/// legend, `top` below the window's top edge.
pub(super) fn draw_heat_legend(
    ctx: &egui::Context,
    state: &UiState,
    top: f32,
    left_inset: f32,
    right_inset: f32,
) {
    use review_audit::{DiagnosticView, Measured, RuleId};
    // The view actually drawn, not merely chosen: a density map Wireframe Only
    // shading leaves no surface for has nothing on screen to key.
    let Some(view) = state.shown_diagnostic() else {
        return;
    };
    let profile = &state.aud.profile;
    let mut ramp: &[egui::Color32] = &HEAT_RAMP;
    // The header is one title, or (texel density) a pair of facts at the
    // card's two ends; the three labels under the bar name its ends and middle.
    let ((title, title_right), low, mid, high) = match view {
        DiagnosticView::TexelDensity => {
            let rule = profile.rule(RuleId::TexelDensity);
            let size = rule.number("texture_size").unwrap_or(1024.0);
            let target = rule.number("target").unwrap_or(1024.0);
            let tolerance = rule.number("tolerance").unwrap_or(2.0).max(1.0);
            // The units are in the header; under the bar only the numbers.
            let number = |value: f64| format!("{value:.0}");
            (
                (
                    crate::keys::ui_audit::legend_texel_target(crate::audit_labels::measured(
                        &Measured::PxPerMeter(target),
                    )),
                    Some(crate::keys::ui_audit::legend_texel_size(number(size))),
                ),
                number(target / tolerance),
                number(target),
                number(target * tolerance),
            )
        }
        DiagnosticView::TriangleDensity => {
            let rule = profile.rule(RuleId::TriangleLod);
            let area = rule.number("min_pixel_area").unwrap_or(10.0);
            (
                (
                    review_localization::tr(crate::keys::ui_audit::LEGEND_TRIANGLE).into_owned(),
                    None,
                ),
                review_localization::tr(crate::keys::ui_audit::LEGEND_COARSE).into_owned(),
                crate::audit_labels::measured(&Measured::SquarePixels(area)),
                review_localization::tr(crate::keys::ui_audit::LEGEND_DENSE).into_owned(),
            )
        }
        DiagnosticView::UvStretch => {
            // The ramp is logarithmic in the stretch: its middle is the
            // limit's square root.
            let limit = f64::from(review_render::UV_STRETCH_LIMIT);
            let number = |value: f64| format!("{value:.2}");
            (
                (
                    review_localization::tr(crate::keys::ui_audit::LEGEND_UV_STRETCH).into_owned(),
                    None,
                ),
                number(1.0),
                number(limit.sqrt()),
                number(limit),
            )
        }
        DiagnosticView::Overdraw | DiagnosticView::QuadOverdraw => {
            let (title, render_view) = if view == DiagnosticView::Overdraw {
                (
                    crate::keys::ui_audit::LEGEND_OVERDRAW,
                    review_render::OverdrawView::Layered,
                )
            } else {
                (
                    crate::keys::ui_audit::LEGEND_QUAD_OVERDRAW,
                    review_render::OverdrawView::Quad,
                )
            };
            let (low, high) = render_view.range();
            // Whole counts print whole; the ramp's middle can fall on a half.
            let count = |value: f32| {
                if value.fract() == 0.0 {
                    format!("{value:.0}")
                } else {
                    format!("{value:.1}")
                }
            };
            ramp = &OVERDRAW_RAMP;
            (
                (review_localization::tr(title).into_owned(), None),
                count(low),
                count((low + high) * 0.5),
                format!("{}+", count(high)),
            )
        }
        DiagnosticView::Issues => return,
    };
    let offset = (left_inset - right_inset) * 0.5;
    crate::widgets::stats_overlay_card_at(
        ctx,
        "aud_heat_legend",
        crate::widgets::StatsCardSide::TopCenter,
        offset,
        top,
        size::AUD_LEGEND_WIDTH,
        |ui| {
            ui.spacing_mut().item_spacing.y = size::STATS_ROW_SPACING;
            let font = egui::FontId::monospace(theme::font::STATS);
            let (header, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                egui::Sense::hover(),
            );
            ui.painter().text(
                header.left_center(),
                egui::Align2::LEFT_CENTER,
                &title,
                font.clone(),
                color::TEXT_BODY,
            );
            if let Some(right) = &title_right {
                ui.painter().text(
                    header.right_center(),
                    egui::Align2::RIGHT_CENTER,
                    right,
                    font.clone(),
                    color::TEXT_BODY,
                );
            }
            let (bar, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), size::AUD_LEGEND_BAR_HEIGHT),
                egui::Sense::hover(),
            );
            paint_ramp(ui.painter(), bar, ramp);
            // Painted at the bar's two ends and its middle rather than laid out:
            // three labels of different widths in a row drift off the points of
            // the ramp they name.
            let (row, _) = ui.allocate_exact_size(
                egui::vec2(bar.width(), ui.spacing().interact_size.y),
                egui::Sense::hover(),
            );
            for (text, x, align) in [
                (low, bar.left(), egui::Align2::LEFT_CENTER),
                (mid, bar.center().x, egui::Align2::CENTER_CENTER),
                (high, bar.right(), egui::Align2::RIGHT_CENTER),
            ] {
                ui.painter().text(
                    egui::pos2(x, row.center().y),
                    align,
                    text,
                    font.clone(),
                    color::TEXT_MUTED,
                );
            }
        },
    );
}

/// The heat maps' ramp, low to high.
const HEAT_RAMP: [egui::Color32; 3] = [color::HEAT_LOW, color::HEAT_TARGET, color::HEAT_HIGH];

/// The overdraw views' ramp, low to high.
const OVERDRAW_RAMP: [egui::Color32; 4] = [
    color::OVERDRAW_1,
    color::OVERDRAW_2,
    color::OVERDRAW_3,
    color::OVERDRAW_4,
];

/// A legend bar: `stops` spread evenly across `rect`.
fn paint_ramp(painter: &egui::Painter, rect: egui::Rect, stops: &[egui::Color32]) {
    let segments = stops.len().saturating_sub(1).max(1);
    let mut mesh = egui::Mesh::default();
    for (index, stop) in stops.iter().enumerate() {
        let x = rect.left() + rect.width() * index as f32 / segments as f32;
        mesh.colored_vertex(egui::pos2(x, rect.top()), *stop);
        mesh.colored_vertex(egui::pos2(x, rect.bottom()), *stop);
    }
    for segment in 0..segments as u32 {
        let base = segment * 2;
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base + 1, base + 3, base + 2);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// One legend line: a colour swatch and what it labels.
fn legend_row(ui: &mut egui::Ui, swatch: egui::Color32, text: &str) {
    ui.horizontal(|ui| {
        let size = egui::Vec2::splat(size::OPT_LEGEND_SWATCH);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        ui.painter()
            .rect_filled(rect, size::STATS_CORNER_RADIUS, swatch);
        ui.add_space(size::OPT_LEGEND_SWATCH_GAP - ui.spacing().item_spacing.x);
        ui.label(crate::widgets::mono_label(
            text,
            theme::font::STATS,
            color::TEXT_BODY,
        ));
    });
}
