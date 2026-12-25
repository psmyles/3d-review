//! The mark on whichever hand-painted control has the keyboard.

/// Outline `rect` while `response` has the keyboard. `Tab` moves it from control
/// to control and `Space` presses the one it is on, so which one has to be seen.
/// The stroke is the one egui draws round its own buttons then: one mark,
/// wherever it goes.
///
/// Every control this crate paints itself calls this last, over its own fill.
pub(crate) fn focus_ring(
    ui: &egui::Ui,
    response: &egui::Response,
    rect: egui::Rect,
    rounding: f32,
) {
    if !response.has_focus() {
        return;
    }
    let mut painter = ui.painter().clone();
    // A dimmed tile's ring is as bright as any other's.
    painter.set_opacity(1.0);
    painter.rect_stroke(
        rect,
        rounding,
        ui.visuals().widgets.active.bg_stroke,
        egui::StrokeKind::Inside,
    );
}
