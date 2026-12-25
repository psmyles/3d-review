//! Central semantic theme for the UI crate (invariant 8).
//!
//! Every color, size, spacing, font size and opacity used by the overlay
//! lives here under a **semantic** name (`panel_bg`, `selection`, `gizmo_ball`),
//! never a literal at the call site. The only values allowed to stay inline are
//! ones computed at runtime from state (e.g. a per-axis gizmo alpha derived from
//! its view-space depth).
//!
//! Tweak the app's look here: changing a token re-skins every place that reads
//! it. Tokens are grouped into [`color`], [`size`], [`font`] and [`motion`] (how
//! long a transient state lasts, how fast a gesture drives its value) so a change
//! of one kind doesn't have to scroll past the others.
//!
//! ## Layout
//!
//! The four token groups are one file each — [`color`], [`size`], [`font`],
//! [`motion`] — and the functions that install and convert them are here.

use egui::Color32;

pub mod color;
pub mod font;
pub mod motion;
pub mod size;

/// Install the app's fonts and visuals onto `ctx`. Called **once** at startup
/// (the visuals are derived only from these constant tokens, never per-frame
/// state, so there's nothing to re-sync each frame — and a per-frame `set_style`
/// would needlessly nudge the on-demand redraw loop, invariant 6).
pub fn init_style(ctx: &egui::Context) {
    crate::assets::install_fonts(ctx);
    apply_visuals(ctx);
}

/// Apply the app's egui style onto `ctx`.
///
/// Essentially **egui's `Visuals::dark()`** — no surface/accent/spacing
/// overrides. The egui chrome (toolbar / status bar / option panels / side
/// panels / native widgets) uses egui's stock dark theme so every control,
/// visual and layout reads exactly like the egui demo. The app's *own* fonts are
/// still installed separately ([`init_style`] → [`crate::assets::install_fonts`]);
/// the only deliberate divergences from stock egui are the bundled fonts, a
/// slightly smaller `TextStyle::Heading` ([`font::PANEL_HEADING`]), the
/// rectangular slider grab ([`size::SLIDER_HANDLE_ASPECT_RATIO`], matching the
/// egui.rs demo rather than the library default circle), and the text colours,
/// which are lighter so that every text reads at 4.5:1 or better.
///
/// Note: the hand-painted overlays (axis gizmo, stats, dimension labels) and
/// the toolbar / status-bar chrome paint with explicit theme tokens in
/// their own draw code, *not* through this style — so they are unaffected by it
/// and invariant 8 still holds for them.
pub fn apply_visuals(ctx: &egui::Context) {
    let mut style = egui::Style {
        visuals: egui::Visuals::dark(),
        ..Default::default()
    };
    if let Some(heading) = style.text_styles.get_mut(&egui::TextStyle::Heading) {
        *heading = egui::FontId::proportional(font::PANEL_HEADING);
    }
    // Match the egui.rs demo's slim rectangular slider grab (the library default
    // is a `Circle`); the value box keeps our own fixed-width monospace styling.
    style.visuals.handle_shape = egui::style::HandleShape::Rect {
        aspect_ratio: size::SLIDER_HANDLE_ASPECT_RATIO,
    };
    style.visuals.widgets.noninteractive.fg_stroke.color = color::TEXT_MUTED;
    style.visuals.weak_text_color = Some(color::TEXT_HINT);
    style.visuals.error_fg_color = color::TEXT_ERROR;
    // A tooltip here is where a control explains itself (`widgets::tooltip`), so
    // it is worth reaching sooner than egui's stock half-second.
    style.interaction.tooltip_delay = motion::TOOLTIP_DELAY_SECS;
    // `all_styles_mut` rather than a single-theme setter: the viewer is dark-only,
    // but installing the style under both themes keeps it correct if the OS theme
    // flips mid-session.
    ctx.all_styles_mut(|slot| *slot = style.clone());
}

/// Combined height of the toolbar and status-bar bands in egui points — the
/// chrome that overlays the full-window 3D scene, and so the band `app` keeps a
/// framed model clear of.
///
/// Scale-free, because every token is already in points: egui multiplies by
/// `pixels_per_point` when it rasterizes, so a point is the DPI-independent unit
/// and there is nothing left for us to convert. Ask this rather than adding
/// [`size::TOOLBAR_HEIGHT`] and [`size::STATUS_BAR_HEIGHT`] up at the call site.
pub fn chrome_height() -> f32 {
    size::TOOLBAR_HEIGHT + size::STATUS_BAR_HEIGHT
}

/// `[r, g, b, a]` in 0..1 from an egui `Color32` — a plain `/255` scale of the
/// sRGB-encoded bytes, with **no** sRGB→linear decode. Used to hand UI-chosen
/// colors to the renderer's debug options, whose overlay shader path consumes
/// them as-is.
pub fn color32_to_rgba(color: Color32) -> [f32; 4] {
    [
        color.r() as f32 / 255.0,
        color.g() as f32 / 255.0,
        color.b() as f32 / 255.0,
        color.a() as f32 / 255.0,
    ]
}

/// Return `color` with its alpha set to `opacity` (0..=1) of fully opaque,
/// regardless of the input alpha. Fades a color without dimming its hue.
pub fn with_opacity(color: Color32, opacity: f32) -> Color32 {
    let alpha = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

/// The "remove this" mark, on the Opt stack's row buttons, the LOD list's and the
/// Inspector's texture rows.
///
/// A capital X, not a multiplication sign: it is a mark either way, so it reads
/// the same in every language and needs no catalog entry, but the bundled Inter
/// has no glyph for U+2715 and it came out as a tofu box. Written once here so
/// the buttons cannot end up with different glyphs.
pub const REMOVE_GLYPH: &str = "X";

#[cfg(test)]
mod tests {
    use super::*;

    /// The contrast text needs to be read without effort (WCAG 2, level AA).
    const READABLE: f32 = 4.5;

    /// What `fill` looks like over an opaque `backdrop`, blended in sRGB as the
    /// interface is.
    fn over(fill: Color32, backdrop: Color32) -> Color32 {
        let through = 1.0 - f32::from(fill.a()) / 255.0;
        let channel = |fill: u8, backdrop: u8| {
            (f32::from(fill) + f32::from(backdrop) * through).round() as u8
        };
        Color32::from_rgb(
            channel(fill.r(), backdrop.r()),
            channel(fill.g(), backdrop.g()),
            channel(fill.b(), backdrop.b()),
        )
    }

    /// WCAG 2's contrast ratio of two opaque colours.
    fn contrast(text: Color32, surface: Color32) -> f32 {
        let luminance = |color: Color32| {
            let [r, g, b, _] = egui::Rgba::from(color).to_array();
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let (text, surface) = (luminance(text) + 0.05, luminance(surface) + 0.05);
        text.max(surface) / text.min(surface)
    }

    /// Assert that every one of `texts` can be read on `surface`.
    fn readable(place: &str, surface: Color32, texts: &[(&str, Color32)]) {
        for (name, text) in texts {
            let ratio = contrast(over(*text, surface), surface);
            assert!(ratio >= READABLE, "{name} on {place}: {ratio:.2}:1");
        }
    }

    /// The two ends the ratio is defined by.
    #[test]
    fn contrast_is_measured_as_the_guideline_does() {
        assert!((contrast(Color32::WHITE, Color32::BLACK) - 21.0).abs() < 0.01);
        assert!((contrast(Color32::BLACK, Color32::BLACK) - 1.0).abs() < 0.01);
        // The guideline's own borderline grey on white.
        assert!((contrast(Color32::from_gray(118), Color32::WHITE) - 4.54).abs() < 0.01);
    }

    /// The viewport's background goes from black to white, and a model can put
    /// either behind a card.
    #[test]
    fn cards_over_the_viewport_are_readable_on_any_background() {
        for (backdrop, name) in [(Color32::BLACK, "black"), (Color32::WHITE, "white")] {
            readable(
                &format!("a stats card over {name}"),
                over(color::STATS_OVERLAY_BG, backdrop),
                &[
                    ("a label", color::TEXT_MUTED),
                    ("a value", color::TEXT_VALUE),
                    ("a legend's line", color::TEXT_BODY),
                    ("a better figure", color::STATS_DELTA_BETTER),
                    ("a worse figure", color::STATS_DELTA_WORSE),
                ],
            );
            readable(
                &format!("a dimension label over {name}"),
                over(color::DIMENSION_LABEL_BG, backdrop),
                &[
                    ("X", color::DIMENSION_LABEL_X),
                    ("Y", color::DIMENSION_LABEL_Y),
                    ("Z", color::DIMENSION_LABEL_Z),
                ],
            );
        }
    }

    /// Panels, windows, tooltips and cards, and the field text is typed into.
    #[test]
    fn text_in_the_panels_is_readable() {
        let ctx = egui::Context::default();
        apply_visuals(&ctx);
        let visuals = ctx.global_style().visuals.clone();
        for (place, surface) in [
            ("a panel", visuals.panel_fill),
            ("a window", visuals.window_fill),
            ("a field", visuals.text_edit_bg_color()),
            (
                "a striped row",
                over(visuals.faint_bg_color, visuals.panel_fill),
            ),
        ] {
            readable(
                place,
                surface,
                &[
                    ("a label", visuals.text_color()),
                    ("a hint", visuals.weak_text_color()),
                    ("a title", visuals.strong_text_color()),
                    ("a link", visuals.hyperlink_color),
                    ("a warning", visuals.warn_fg_color),
                    ("an error", visuals.error_fg_color),
                    ("a success", color::NOTICE_SUCCESS),
                    ("a row", color::TEXT_BODY),
                    ("a filtered row", color::OUTLINER_FILTERED),
                    ("a check that did not run", color::AUDIT_SKIPPED),
                ],
            );
        }
    }
}
