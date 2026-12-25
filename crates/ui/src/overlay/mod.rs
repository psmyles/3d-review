//! Top-level overlay orchestration: lays the egui chrome (toolbar, side panels,
//! option windows, gizmo, stats, status bar) out each frame over the scene the
//! renderer has already drawn into it, and returns the [`UiOutput`] intents for
//! `app` to apply. The docked side panels, the views the dimension labels are drawn
//! in and the legends under the toolbar are each a file of their own.

mod dimension_views;
mod legends;
mod side_panels;

use review_model::{ModelData, SceneBvh};
use review_render::OrbitCamera;

use self::dimension_views::dimension_views;
use self::legends::{draw_heat_legend, draw_overlay_legend};
use self::side_panels::draw_side_panels;
use crate::opt_state::OptLayout;
use crate::state::{ChromeInsets, OptionPanel, ScopedStats, UiOutput, UiState, WorkspaceMode};
use crate::theme::{color, size};
use crate::{dimensions, gizmo, panels, stats, status_bar, texture_view, toolbar};

/// The Opt workspace's second view, as the overlay needs to see it. `app` supplies
/// this whenever that workspace is active; every other workspace passes `None`.
///
/// It exists for the dimension labels. The split draws two meshes through two
/// cameras, so a readout describing what is actually on screen needs both —
/// measuring the source's box beside the processed mesh would report every LOD as
/// unchanged. Plain borrowed values, per invariant 2 — and `Copy`, like the camera
/// beside it, so `app` can hand it to egui's `FnMut` frame closure.
#[derive(Clone, Copy)]
pub struct OptOverlayView<'a> {
    /// The camera the second view is drawn through. Meaningful even before a run
    /// produces a level: the split draws the *source* through it into the right half
    /// until one lands, so the half is laid out the same either way.
    pub camera: OrbitCamera,
    /// The processed level, once a run has produced one. `None` leaves both halves
    /// of the split showing the source, which is exactly what the renderer draws.
    pub level: Option<OptOverlayLevel<'a>>,
}

/// One processed LOD level the overlay measures and occludes against.
#[derive(Clone, Copy)]
pub struct OptOverlayLevel<'a> {
    pub model: &'a ModelData,
    /// Occlusion structure over `model`; `None` until `app` has built it (lazily,
    /// the first frame the labels need it for this level).
    pub bvh: Option<&'a SceneBvh>,
    /// Identifies `model`, so the measured box can be cached across frames and
    /// re-measured when a reprocess replaces the mesh.
    pub revision: u64,
}

/// Draw the full egui overlay and return the intents emitted this frame. `model`
/// is the shared scene geometry and `bvh` an acceleration structure over it, both
/// read only for the bounding-box dimension labels' occlusion test (invariant 1:
/// borrowed, never copied). `bvh` is `None` until `app` has built it for the
/// current model (lazily, the first time the labels need it). `opt` carries the
/// same three things for the Opt workspace's processed level; see
/// [`OptOverlayView`].
pub fn draw_overlay(
    root: &mut egui::Ui,
    state: &mut UiState,
    camera: OrbitCamera,
    model: &ModelData,
    bvh: Option<&SceneBvh>,
    opt: Option<OptOverlayView<'_>>,
) -> UiOutput {
    let _z = crate::prof::zone!("Draw Overlay");
    // egui shows panels into a `Ui` rather than onto the `Context`, so the frame's
    // root `Ui` is what carves the chrome bands and the side panels out of the
    // window. Everything that floats — `Window`, `Area`, the layer painters — still
    // addresses the `Context` directly.
    let ctx = &root.ctx().clone();
    // Visuals + fonts are installed once at startup (`theme::init_style`); the
    // style is derived only from constant tokens, so there is nothing to re-apply
    // here each frame.
    let mut output = UiOutput::default();
    // Zero unless a workspace docks panels below; the notice column reads this
    // back through `app`, and a stale value from a previous workspace would
    // shove it off-centre in the ones that dock nothing.
    state.chrome_insets = ChromeInsets::default();

    let toolbar_height = size::TOOLBAR_HEIGHT;
    let status_bar_height = size::STATUS_BAR_HEIGHT;

    // Native chrome panels first: the top toolbar and bottom status bar carve their
    // bands, then the dockable side panels fill the middle — declared in this order
    // so the side panels sit *between* the bars, not under them.
    toolbar::draw(root, state, &mut output);
    status_bar::draw(root, state, model);

    // Re-scoped before the panels rather than after: the Inspector's multi-part
    // summary states these same sums, and measuring them after it had drawn
    // would leave it one frame behind the selection it describes. The call is
    // cached against the selection + hidden set, so it is a lookup on every
    // frame the two have not moved (invariant 6 — nothing O(mesh) per frame).
    // `None` until the per-draw-group table has landed.
    let scoped = state.scoped_stats(model);

    // Outliner (left) + Inspector (right) dockable side panels, in every
    // workspace — each shows its own tabs (`OutlinerTab::available`). They paint
    // over the full-window background scene (exactly as the toolbar / status bar
    // already do); their live widths inset the floating viewport chrome below so
    // the gizmo / stats never land on top of a panel, and the Tex canvas is laid
    // out in what they leave. The Inspector emits material-edit intents for `app`
    // to apply (invariant 2).
    let side = draw_side_panels(root, state, model);
    state.chrome_insets = ChromeInsets {
        left: side.left_inset,
        right: side.right_inset,
    };
    output.material_edit = side.inspector.material_edit;
    output.texture = side.inspector.texture;
    output.material_edit_active = side.inspector.material_edit_active;
    output.opt = side.opt.intent;
    output.opt_edit_active = side.opt.edit_active;
    output.audit = side.aud.intent;
    output.aud_edit_active = side.aud.edit_active;

    // The free viewport: the screen minus the chrome bands (toolbar top, status
    // bar bottom) and the open side panels (left/right). Floating chrome — the
    // dimension labels, the option windows, the manual and the log — is kept
    // inside this rect so it never overlaps the toolbar icons or a side panel.
    let screen = ctx.content_rect();
    let viewport = egui::Rect::from_min_max(
        egui::pos2(
            screen.left() + side.left_inset,
            screen.top() + toolbar_height,
        ),
        egui::pos2(
            screen.right() - side.right_inset,
            screen.bottom() - status_bar_height,
        ),
    );

    // The option panels, axis gizmo and stats overlay are all 3D-scene chrome;
    // the UV / Texture workspaces keep a clean viewport, so they draw only in the
    // scene workspaces (3D and Opt).
    if state.mode.is_scene() {
        // `app` reads this back to lay the Opt split out inside the area the user
        // can actually see (the renderer's `SceneViewport`).
        state.scene_viewport = Some(viewport);

        // A pointing hand over anything the Select tool could pick, so the
        // viewport says it is clickable the way every other control does. Only
        // over the free viewport: egui owns the cursor wherever its own chrome
        // is under the pointer, and overriding that would fight a panel's
        // resize handle for it.
        if state.hover.is_some() && !ctx.is_pointer_over_egui() {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        draw_split_divider(ctx, state, viewport);

        // Bounding-box dimension labels sit on the viewport (under the chrome).
        // Each measured box is resolved here (cached per scope, and per level for
        // the processed one) so the overlay never redoes an O(triangle) bounds walk
        // per frame.
        let views = dimension_views(state, camera, model, bvh, opt, screen, viewport);
        dimensions::draw_dimension_labels(ctx, state, &views);

        draw_option_panels(ctx, state, viewport);

        // A `?`, a tooltip's "Learn more" link, or F1 parks its request in egui's
        // own store rather than reaching into `HelpState` from deep inside a
        // widget; this is where it is collected and applied, one frame later.
        if let Some(page) = crate::help::take_requested(ctx) {
            state.help.open_page(page);
        }
        crate::help::draw(ctx, &mut state.help, viewport);
        crate::log_window::draw(ctx, &mut state.log, viewport);

        if state.show_axis_gizmo {
            let gizmo_response = egui::Area::new(egui::Id::new("axis_gizmo"))
                .fade_in(false)
                .anchor(
                    egui::Align2::RIGHT_TOP,
                    egui::vec2(
                        -(size::GIZMO_INSET + side.right_inset),
                        toolbar_height + size::GIZMO_INSET,
                    ),
                )
                .show(ctx, |ui| {
                    gizmo::draw_axis_gizmo(ui, ctx, camera, state.projection_mode.into())
                });
            output.axis_gizmo_action = gizmo_response.inner;
        }

        draw_stats_overlay(
            ctx,
            state,
            scoped,
            status_bar_height,
            side.left_inset,
            side.right_inset,
        );
        // Both legends are centred under the toolbar; in Opt's overlay layout
        // with a diagnostic view on, both are up, so the view's key stacks under
        // the solid/ghost one rather than over it.
        let legend_bottom = draw_overlay_legend(
            ctx,
            state,
            toolbar_height,
            side.left_inset,
            side.right_inset,
        );
        draw_heat_legend(
            ctx,
            state,
            legend_bottom.map_or(toolbar_height, |bottom| bottom - screen.top()),
            side.left_inset,
            side.right_inset,
        );
    } else {
        if state.mode == WorkspaceMode::Texture {
            // The Tex workspace paints a 2D image viewer (channel-isolated,
            // pan/zoom) over a chosen background fill, in the central area the
            // side panels leave. The image itself is drawn by the renderer into
            // the same frame, behind the chrome; this lays out the canvas +
            // interaction + background fill only.
            texture_view::draw(root, state);
        }

        // The manual and the log can be opened from the menu in any workspace, so
        // outside the scene ones — which draw them above — they get the same free
        // viewport.
        if let Some(page) = crate::help::take_requested(ctx) {
            state.help.open_page(page);
        }
        crate::help::draw(ctx, &mut state.help, viewport);
        crate::log_window::draw(ctx, &mut state.log, viewport);
    }

    // How to begin, until a model is open; over the line between two split views,
    // which shares its layer. The Tex canvas has its own, about textures.
    if model.is_empty() && state.mode != WorkspaceMode::Texture {
        crate::widgets::viewport_hint(
            &ctx.layer_painter(egui::LayerId::background()),
            viewport,
            crate::keys::ui_viewport::EMPTY_HINT,
        );
    }

    // Last, so a modal's backdrop covers every other piece of chrome.
    crate::panels::aud_inspector::draw_engine_question(ctx, &mut state.aud);
    crate::about::draw(ctx, &mut state.about);

    output
}

/// The line between a split's two views — Opt's source and processed meshes, or
/// Aud's model and its UV layout. Drawn on egui's background layer
/// (so the stats cards and option windows still float over it) in the same
/// hairline the chrome panels are edged with, so the divider reads as part of
/// the frame rather than as something in the scene.
fn draw_split_divider(ctx: &egui::Context, state: &UiState, viewport: egui::Rect) {
    let opt_split = state.mode == WorkspaceMode::Opt
        && matches!(state.opt.layout, OptLayout::Split | OptLayout::Uv);
    let aud_split = state.mode == WorkspaceMode::Aud && state.aud.split();
    if !opt_split && !aud_split {
        return;
    }
    let (left, _) = split_halves(viewport);
    ctx.layer_painter(egui::LayerId::background()).line_segment(
        [
            egui::pos2(left.right(), viewport.top()),
            egui::pos2(left.right(), viewport.bottom()),
        ],
        egui::Stroke::new(size::HAIRLINE, color::DIVIDER),
    );
}

/// The two rects a split lays its views out in — the Opt split's two meshes, or the
/// Aud split's model and UV layout. The renderer halves the same
/// rect the same way (`SceneViewport`), so these are where its two composites
/// actually land — which is what lets the divider sit on the seam, the dimension
/// labels project into the half they belong to, and `app` route the pointer and
/// the pick to the view under it. Every one of those asks here.
pub fn split_halves(viewport: egui::Rect) -> (egui::Rect, egui::Rect) {
    let x = viewport.center().x;
    (
        egui::Rect::from_min_max(viewport.min, egui::pos2(x, viewport.max.y)),
        egui::Rect::from_min_max(egui::pos2(x, viewport.min.y), viewport.max),
    )
}

/// The frame every option window shares. Extracted from [`draw_option_panels`] so
/// the size test below measures the window the overlay actually builds — a test
/// that rebuilt this by hand would keep passing after this lost a call.
///
/// Position and the open-flag stay with the caller: they are per-window, and
/// `open` borrows.
fn option_window<'open>(panel: OptionPanel, style: &egui::Style) -> egui::Window<'open> {
    egui::Window::new(panel.title())
        .id(egui::Id::new(panel.window_id()))
        // The option panels have compact, fixed content (a two-column table), so
        // they aren't resizable — which also drops egui's bottom-right resize
        // grip. The body pins a consistent width (see `draw_panel_body`).
        .resizable(false)
        // …and the *window* has to be told to take that width. `resizable(false)`
        // alone leaves egui's own default window size in force — 340pt wide, wider
        // than the body — so the frame sat 70pt wider than its content, as a band
        // of dead space down the right of every panel. The width is the body plus
        // the window frame's own margins and stroke, which is what egui subtracts
        // back off before laying the title bar and body out. Height stays
        // content-driven: a non-resizable window takes its content's height.
        //
        // Not `auto_sized`, which also hugs the body: a collapsed auto-sized
        // window lays its title bar out at zero width, so egui paints the window
        // frame round nothing — a sliver of fill and stroke down the left edge of
        // the title bar.
        .default_width(panels::body_width() + egui::Frame::window(style).total_margin().sum().x)
        .collapsible(true)
        // Persistent chrome, not a transient popup: skip egui's fade so an
        // always-present window never spins the on-demand redraw loop
        // (invariant 6).
        .fade_in(false)
        .fade_out(false)
}

/// Draw every open tool option panel as its own native `egui::Window`
/// (collapsible, closable, drop-shadowed, and sized by its body rather than
/// resizable — see [`option_window`]). egui owns each window's position and
/// collapsed state in memory, constrained to `viewport` so they stay inside the
/// free scene area, and several can be open at once. A window's title-bar X
/// clears it from [`UiState::panels_open`].
fn draw_option_panels(ctx: &egui::Context, state: &mut UiState, viewport: egui::Rect) {
    let style = ctx.global_style();
    for (slot, panel) in OptionPanel::ALL.into_iter().enumerate() {
        if !state.panels_open.is_open(panel) {
            continue;
        }
        // Cascade fresh windows down-right from the viewport's top-left so several
        // opened at once don't land exactly atop each other. egui only honors this
        // the first time a given window id appears; afterwards the user's dragged
        // position (kept in egui memory) wins.
        let step = size::PANEL_CASCADE_STEP * slot as f32;
        let margin = size::OVERLAY_MARGIN;
        let default_pos = egui::pos2(
            viewport.left() + margin + step,
            viewport.top() + margin + step,
        );
        // egui's `.open(&mut bool)` paints the title-bar X and flips this false
        // when it's clicked; mirror that back into the open-set after the window.
        let mut open = true;
        option_window(panel, &style)
            .open(&mut open)
            .default_pos(default_pos)
            // Keep the window inside the free viewport so it can never be dragged
            // over the toolbar, the status bar or a side panel.
            .constrain_to(viewport)
            .show(ctx, |ui| panels::draw_panel_body(ui, state, panel));
        if !open {
            state.panels_open.set(panel, false);
        }
    }
}

fn draw_stats_overlay(
    ctx: &egui::Context,
    state: &UiState,
    scoped: Option<ScopedStats>,
    status_bar_height: f32,
    left_inset: f32,
    right_inset: f32,
) {
    if !state.show_stats {
        return;
    }
    crate::widgets::stats_overlay_card(
        ctx,
        "stats_overlay",
        left_inset,
        status_bar_height,
        size::STATS_PANEL_WIDTH,
        |ui| stats::stats_grid(ui, state, scoped),
    );

    // Opt shows a second card on the opposite edge, so the two sets of counts
    // read as a comparison. It is up as soon as the workspace has measured
    // anything — before an operation is added it carries the source's own cache
    // and overdraw figures, which is what a user reads to decide what to add.
    if state.mode == WorkspaceMode::Opt && state.opt.result.is_some() {
        crate::widgets::stats_overlay_card_at(
            ctx,
            "opt_processed_stats_overlay",
            crate::widgets::StatsCardSide::Right,
            right_inset,
            status_bar_height,
            size::OPT_STATS_PANEL_WIDTH,
            |ui| stats::processed_stats_grid(ui, state),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::body_width;

    /// Lay `panel` out in a headless context, expanded or collapsed, and return
    /// its window's outer width plus the width of its title text.
    fn measured_width(panel: OptionPanel, expanded: bool) -> (f32, f32) {
        let ctx = egui::Context::default();
        crate::theme::init_style(&ctx);
        let mut state = UiState::default();
        let mut width = 0.0;
        let mut title_width = 0.0;
        // Three passes: egui's `Grid` learns its column widths from the previous
        // frame, so the first pass is not yet settled.
        for _ in 0..3 {
            ctx.begin_pass(Default::default());
            let style = ctx.global_style();
            let mut open = true;
            if let Some(response) = option_window(panel, &style)
                .default_open(expanded)
                .open(&mut open)
                .show(&ctx, |ui| panels::draw_panel_body(ui, &mut state, panel))
            {
                width = response.response.rect.width();
            }
            let font = egui::TextStyle::Heading.resolve(&style);
            let title = review_localization::tr(panel.title()).to_string();
            title_width = ctx.fonts_mut(|fonts| {
                fonts
                    .layout_no_wrap(title, font, egui::Color32::WHITE)
                    .size()
                    .x
            });
            let mut output = ctx.end_pass();
            output.textures_delta.clear();
        }
        (width, title_width)
    }

    /// A collapsed option window's frame must surround its title bar.
    ///
    /// An `auto_sized` window lays a collapsed title bar out at zero width, so
    /// egui painted the window frame round nothing: a sliver of fill and stroke
    /// down the left edge of the title bar, under the full-width header.
    #[test]
    fn collapsed_option_windows_frame_their_title() {
        for panel in OptionPanel::ALL {
            let (width, title) = measured_width(panel, false);
            assert!(
                width > title,
                "{}: collapsed window is {width}pt wide, narrower than its {title}pt \
                 title — the frame is painted round a zero-width title bar",
                review_localization::tr(panel.title())
            );
        }
    }

    /// Every option window must hug the width its body pins, and they must all
    /// come out the same width.
    ///
    /// `egui::Window` defaults to 340pt wide and keeps that unless it is told to
    /// size itself to its contents — `resizable(false)` alone does not do it. The
    /// panels went out for a while with 70pt of dead space down their right-hand
    /// side because of exactly that, so this pins the frame to the body.
    #[test]
    fn option_windows_hug_their_body() {
        // The frame's own margins and stroke, which the window is allowed to add
        // on top of the body. Generous: the point is to catch egui's 340pt default
        // (84pt of slack), not to pin the exact frame thickness.
        const MAX_FRAME: f32 = 32.0;

        let body = body_width();
        let mut widths = Vec::new();
        for panel in OptionPanel::ALL {
            let (width, _) = measured_width(panel, true);
            assert!(
                width >= body,
                "{}: window {width} is narrower than its {body}pt body",
                review_localization::tr(panel.title())
            );
            assert!(
                width - body <= MAX_FRAME,
                "{}: window {width} is {:.0}pt wider than its {body}pt body — \
                 dead space on the right (is `default_width` still set?)",
                review_localization::tr(panel.title()),
                width - body,
            );
            widths.push(width);
        }
        assert!(
            widths.windows(2).all(|w| (w[0] - w[1]).abs() < 0.01),
            "option windows must all be the same width, got {widths:?}"
        );
    }
}
