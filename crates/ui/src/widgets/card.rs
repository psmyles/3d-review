//! What is drawn over the viewport: the floating stats cards, and the line an
//! empty one has in its middle.

use crate::theme::{color, font, size};

/// A floating stats-style overlay card anchored bottom-left above the status
/// bar: the shared `Area` + framed card (translucent fill, hairline border,
/// fixed width) used by the model-stats and texture-stats panels so their look
/// can't drift apart.
pub(crate) fn stats_overlay_card(
    ctx: &egui::Context,
    id: &str,
    left_inset: f32,
    bottom_inset: f32,
    width: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    stats_overlay_card_at(
        ctx,
        id,
        StatsCardSide::Left,
        left_inset,
        bottom_inset,
        width,
        add_contents,
    );
}

/// Which viewport edge a stats card hugs. Opt shows two at once — the source
/// mesh's on the left as always, and the processed mesh's on the right — so they
/// read as the two halves of a comparison rather than a stack of cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StatsCardSide {
    Left,
    Right,
    /// Centred along the viewport's **top** edge, for a card that describes the
    /// view as a whole rather than one mesh in it — the Opt overlay's legend, the
    /// Aud views' key. The bottom centre belongs to the notifications, which
    /// would otherwise land on it. Its inset is the signed horizontal offset that
    /// keeps it centred between the side panels.
    TopCenter,
}

/// [`stats_overlay_card`] with a choice of edge. `side_inset` is measured from
/// that edge (the width of the side panel docked there), so a card never lands
/// on top of a panel. `edge_inset` is the chrome band the card sits beside: the
/// status bar's height for the bottom corners, the toolbar's for
/// [`StatsCardSide::TopCenter`] (or the bottom of a card above, to stack under
/// it). Returns the card's screen rect.
pub(crate) fn stats_overlay_card_at(
    ctx: &egui::Context,
    id: &str,
    side: StatsCardSide,
    side_inset: f32,
    edge_inset: f32,
    width: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) -> egui::Rect {
    let margin = size::STATS_OVERLAY_MARGIN;
    let bottom = -(edge_inset + margin);
    let (align, offset) = match side {
        StatsCardSide::Left => (
            egui::Align2::LEFT_BOTTOM,
            egui::vec2(side_inset + margin, bottom),
        ),
        StatsCardSide::Right => (
            egui::Align2::RIGHT_BOTTOM,
            egui::vec2(-(side_inset + margin), bottom),
        ),
        StatsCardSide::TopCenter => (
            egui::Align2::CENTER_TOP,
            egui::vec2(side_inset, edge_inset + margin),
        ),
    };
    egui::Area::new(egui::Id::new(id))
        .fade_in(false)
        .anchor(align, offset)
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(color::STATS_OVERLAY_BG)
                .stroke(egui::Stroke::new(size::HAIRLINE, color::STATS_BORDER))
                .corner_radius(size::STATS_CORNER_RADIUS)
                .inner_margin(egui::Margin::symmetric(
                    size::STATS_PANEL_PAD_X,
                    size::STATS_PANEL_PAD_Y,
                ))
                .show(ui, |ui| {
                    ui.set_width(width);
                    add_contents(ui);
                });
        })
        .response
        .rect
}

/// One quiet line in the middle of a viewport with nothing in it, saying how to
/// begin. It is on the stats cards' plate, so it reads over any background and over
/// the grid. Only painted: a double-click on it is a double-click on the viewport.
pub(crate) fn viewport_hint(
    painter: &egui::Painter,
    viewport: egui::Rect,
    hint: review_localization::Key,
) {
    let pad = egui::vec2(
        f32::from(size::STATS_PANEL_PAD_X),
        f32::from(size::STATS_PANEL_PAD_Y),
    );
    let mut job = egui::text::LayoutJob::simple(
        review_localization::tr(hint).into_owned(),
        egui::FontId::proportional(font::VIEWPORT_EMPTY_HINT),
        color::TEXT_MUTED,
        (viewport.width() - 2.0 * (size::STATS_OVERLAY_MARGIN + pad.x)).max(0.0),
    );
    job.halign = egui::Align::Center;
    let galley = painter.layout_job(job);
    let pos = viewport.center() - egui::vec2(0.0, galley.size().y * 0.5);
    painter.rect_filled(
        galley.rect.translate(pos.to_vec2()).expand2(pad),
        size::STATS_CORNER_RADIUS,
        color::STATS_OVERLAY_BG,
    );
    painter.galley(pos, galley, color::TEXT_MUTED);
}
