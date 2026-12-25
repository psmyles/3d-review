//! Semantic color tokens. Names describe the *role* a color plays, not its hue,
//! so a re-theme only touches this block.
//!
//! The colours of the 3D scene's own overlays and ramps are the renderer's
//! ([`scene_colors`]), because the render engine and the file-browser previews draw
//! in them too and have no theme. Their tokens here refer to those.

use egui::Color32;
use review_render::scene_colors;

/// The token of a colour the renderer defines.
const fn scene([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

// ── Surfaces ────────────────────────────────────────────────────────────
/// Toolbar and status-bar background.
pub const CHROME_BG: Color32 = Color32::from_rgb(40, 39, 38);
/// Recessed background for toolbar button groups and idle icon tiles.
pub const GROUP_BG: Color32 = Color32::from_rgb(18, 19, 22);
/// Fill behind the stats cards and the other cards over the viewport. All but
/// opaque: the viewport's background may be white, and more of it showing through
/// would leave the text on the card nothing to stand out from.
pub const STATS_OVERLAY_BG: Color32 = Color32::from_rgba_premultiplied(20, 22, 25, 240);
/// Translucent fill behind the axis gizmo while hovered / dragged.
pub const GIZMO_BG: Color32 = Color32::from_rgba_premultiplied(8, 12, 16, 90);
/// Pill behind a bounding-box dimension label. It keeps the readout legible over
/// both the dark viewport and a light model surface; the text itself is tinted by
/// the axis it measures (`DIMENSION_LABEL_{X,Y,Z}`) so the readout reads like the
/// axis gizmo.
pub const DIMENSION_LABEL_BG: Color32 = Color32::from_rgba_premultiplied(18, 20, 23, 240);
pub const DIMENSION_LABEL_X: Color32 = Color32::from_rgb(246, 109, 120);
pub const DIMENSION_LABEL_Y: Color32 = Color32::from_rgb(120, 226, 96);
pub const DIMENSION_LABEL_Z: Color32 = Color32::from_rgb(96, 178, 244);

// ── Accent / selection ──────────────────────────────────────────────────
/// Selected / active control fill (toolbar toggles, mode segments).
pub const ACCENT: Color32 = Color32::from_rgb(66, 103, 163);
/// Outline on a selected swatch / selection stroke.
pub const SELECTION_STROKE: Color32 = Color32::from_rgb(88, 135, 217);
/// Viewport selection highlight: the fill over the Outliner-selected node /
/// material in the 3D scene, and the tint of a selected bone.
pub const SELECTION_OUTLINE: Color32 = scene(scene_colors::SELECTION);
/// How opaque the viewport's selection fill is. The highlight persists for as
/// long as something is selected, so this is the level it holds throughout.
///
/// Pitched to be unmistakable rather than tasteful: the fill has to answer
/// "which part is selected" from across a crowded scene, on a model whose own
/// colours are arbitrary and often already warm. A gentler wash looked right on
/// a grey test mesh and all but vanished on a textured one. The surface's
/// shading and wireframe still read through it, which is what keeps this a
/// highlight rather than a repaint.
pub const SELECTION_FILL_OPACITY: f32 = 0.45;
/// Viewport hover highlight: the tint over whatever a click would select while
/// the Select tool is active.
pub const HOVER_HIGHLIGHT: Color32 = scene(scene_colors::HOVER);
/// How opaque the hover tint is: clearly under [`SELECTION_FILL_OPACITY`], so a
/// preview is also visibly lighter than a selection.
pub const HOVER_FILL_OPACITY: f32 = scene_colors::HOVER_FILL_OPACITY;
/// Hover fill for custom-painted tiles (icon tiles, mode segments).
pub const HOVER_BG: Color32 = Color32::from_rgb(54, 56, 61);
/// Gradient line drawn along the top of a hovered toolbar/status-bar icon tile
/// that carries a right-click options panel — a quiet affordance hint that the
/// button has more behind it. Opaque at the center, faded to transparent at
/// both ends.
pub const OPTIONS_HINT: Color32 = Color32::from_rgb(120, 226, 96);

// ── Text ────────────────────────────────────────────────────────────────
/// Brightest text (active labels, hovered glyphs).
pub const TEXT_PRIMARY: Color32 = Color32::WHITE;
/// Default body text.
pub const TEXT_BODY: Color32 = Color32::from_rgb(216, 219, 224);
/// Stats value column.
pub const TEXT_VALUE: Color32 = Color32::from_gray(232);
/// Unselected mode-segment label.
pub const TEXT_SEGMENT_IDLE: Color32 = Color32::from_rgb(198, 207, 218);
/// Idle icon-tile tint.
pub const ICON_IDLE: Color32 = Color32::from_gray(230);
/// How opaque a tile is drawn while another view on screen overrides it
/// (`state::view_rules`): dim enough to read as not in effect, legible enough to
/// find its options.
pub const OVERRIDDEN_TILE_OPACITY: f32 = 0.4;
/// The line an overridden tile's tooltip leads with, saying what overrides it.
pub const TIP_OVERRIDDEN: Color32 = Color32::from_rgb(242, 183, 64);
/// Labels, tooltips and explanations: whatever names or explains a control. egui's
/// default text colour is set to it (`apply_visuals`).
pub const TEXT_MUTED: Color32 = Color32::from_gray(178);
/// Quiet text that still has to be read: what to do in an empty panel, a search
/// field's prompt, a caption. egui's weak text is set to it (`apply_visuals`); its
/// own is too dim to read on a panel.
pub const TEXT_HINT: Color32 = Color32::from_gray(144);
/// Text that says something went wrong. egui's pure red is hard to read on dark.
pub const TEXT_ERROR: Color32 = SEVERITY_ERROR;
/// The Opt stats card's change column. Every figure it annotates is one where
/// lower is better — fewer triangles and vertices, fewer cache misses, less
/// overdraw, fewer bytes fetched — so a fall reads green and a rise red.
/// Desaturated enough to sit beside the value column without shouting.
pub const STATS_DELTA_BETTER: Color32 = Color32::from_rgb(126, 202, 122);
pub const STATS_DELTA_WORSE: Color32 = Color32::from_rgb(226, 122, 118);
/// The one notice-card header tint that isn't already in egui's palette.
///
/// Every other kind takes a native colour — `error_fg_color`, `warn_fg_color`,
/// `hyperlink_color`, `strong_text_color` — so it follows any restyle of the
/// chrome. egui has no green, and "this worked" is the one thing a viewer says
/// often enough to be worth a colour of its own. Pitched to match the weight of
/// egui's own warn/error tints beside it.
pub const NOTICE_SUCCESS: Color32 = Color32::from_rgb(126, 202, 122);

// ── Aud workspace ─────────────────────────────────────────────────────
// Severity is also told by glyph shape (● ▲ ○) and by text, never by colour
// alone.
/// An Error finding: the list glyph, the toolbar count, the viewport tint.
pub const SEVERITY_ERROR: Color32 = Color32::from_rgb(235, 87, 87);
/// A Warning finding.
pub const SEVERITY_WARNING: Color32 = Color32::from_rgb(242, 183, 64);
/// An Info finding: a fact worth knowing, not a problem — so a cool, quiet hue.
pub const SEVERITY_INFO: Color32 = Color32::from_rgb(120, 168, 222);
/// A check that passed, in the list's "Show passed" view.
pub const AUDIT_PASSED: Color32 = Color32::from_rgb(126, 202, 122);
/// A check that did not run (switched off, or nothing to check).
pub const AUDIT_SKIPPED: Color32 = TEXT_HINT;
/// How opaque the Aud viewport's tint over an offending face is.
pub const AUDIT_FILL_OPACITY: f32 = 0.65;
/// How strongly an offending edge or dot shows where the surface hides it.
pub const AUDIT_HIDDEN_OPACITY: f32 = 0.3;
/// The heat maps' three ramp stops, for the legend: below the target, on it,
/// above it.
pub const HEAT_LOW: Color32 = scene(scene_colors::HEAT_LOW);
pub const HEAT_TARGET: Color32 = scene(scene_colors::HEAT_TARGET);
pub const HEAT_HIGH: Color32 = scene(scene_colors::HEAT_HIGH);
/// The overdraw views' four ramp stops, for the legend, low to high.
pub const OVERDRAW_1: Color32 = scene(scene_colors::OVERDRAW_1);
pub const OVERDRAW_2: Color32 = scene(scene_colors::OVERDRAW_2);
pub const OVERDRAW_3: Color32 = scene(scene_colors::OVERDRAW_3);
pub const OVERDRAW_4: Color32 = scene(scene_colors::OVERDRAW_4);
/// The digits on the toolbar's findings-count pill, dark on the bright pill.
pub const AUDIT_BUBBLE_TEXT: Color32 = Color32::from_rgb(20, 20, 22);
/// A scene-tree row the type filter is hiding, kept visible only because a
/// shown node lives beneath it. Dim enough to read as structure, not content.
pub const OUTLINER_FILTERED: Color32 = TEXT_HINT;
/// Selected option text in a compact combo (stands out by brightness).
pub const TEXT_COMBO_SELECTED: Color32 = Color32::from_gray(238);
/// Dimmed unselected option text in a compact combo.
pub const TEXT_COMBO_DIM: Color32 = Color32::from_gray(150);

// ── Outliner rows ───────────────────────────────────────────────────────
/// Per-[`review_model::NodeKind`] row-glyph tints, so a node's type reads by
/// color before its name is parsed. Mesh blue, bone green, light yellow,
/// camera purple; the two type-less kinds stay neutral.
pub const NODE_MESH: Color32 = Color32::from_rgb(110, 178, 240);
pub const NODE_BONE: Color32 = Color32::from_rgb(140, 214, 130);
pub const NODE_LIGHT: Color32 = Color32::from_rgb(235, 205, 100);
pub const NODE_CAMERA: Color32 = Color32::from_rgb(188, 140, 235);
pub const NODE_EMPTY: Color32 = Color32::from_gray(225);
pub const NODE_OTHER: Color32 = Color32::from_gray(150);
/// Wash on every other Outliner row, so a long list reads as scannable bands.
/// Translucent: it tints whatever surface the panel sits on rather than
/// pinning the stripe to one background color. (White at alpha 6.)
pub const OUTLINER_ROW_ALT_BG: Color32 = Color32::from_rgba_premultiplied(6, 6, 6, 6);
/// Full-row selection fill: [`ACCENT`] at alpha 150, so the stripe and the
/// tree guide lines still read through a selected row.
pub const OUTLINER_ROW_SELECTED_BG: Color32 = Color32::from_rgba_premultiplied(39, 61, 96, 150);
/// Scene-tree indent guides — the verticals and elbows tying a child row back
/// to its parent. Dim enough to structure the list without competing with it.
pub const OUTLINER_GUIDE: Color32 = Color32::from_gray(72);
/// The stretch of guide running from the selected row up through its
/// ancestors, lit so the selection's place in a deep hierarchy is legible
/// without scrolling to find it.
pub const OUTLINER_GUIDE_SELECTED: Color32 = Color32::from_gray(160);
/// Closed-eye tint on a hidden mesh row: dimmer than the open eye, so a hidden
/// row reads as switched off at a glance.
pub const OUTLINER_EYE_HIDDEN: Color32 = Color32::from_gray(112);

// ── Strokes / dividers ──────────────────────────────────────────────────
/// Toolbar bottom divider and window stroke.
pub const DIVIDER: Color32 = Color32::from_gray(58);
/// Status-bar top border.
pub const STATUS_BORDER: Color32 = Color32::from_gray(72);
/// Stats-overlay border.
pub const STATS_BORDER: Color32 = Color32::from_gray(52);
/// Idle (unselected) swatch outline.
pub const SWATCH_BORDER: Color32 = Color32::from_gray(28);

/// The Opt overlay's ghost mesh — a cool translucent blue, deliberately
/// unlike the selection flash's warm orange so the two never read as the same
/// thing. Owned here rather than in the renderer (invariant 8) and handed to
/// it with the frame, so the viewport's ghost and the legend's swatch cannot
/// drift apart. The renderer supplies the alpha, which differs by ghost style.
pub const GHOST_XRAY: Color32 = Color32::from_rgb(89, 158, 255);

// ── Axis gizmo ──────────────────────────────────────────────────────────
/// Gizmo axis ball colors.
pub const GIZMO_AXIS_X: Color32 = Color32::from_rgb(242, 81, 93);
pub const GIZMO_AXIS_Y: Color32 = Color32::from_rgb(78, 238, 57);
pub const GIZMO_AXIS_Z: Color32 = Color32::from_rgb(63, 166, 239);
/// Label glyph painted on a solid gizmo ball.
pub const GIZMO_LABEL: Color32 = Color32::from_rgb(16, 21, 27);
/// Reset-view button tint: dim at rest, brightened on hover.
pub const GIZMO_RESET_IDLE: Color32 = Color32::from_gray(120);
pub const GIZMO_RESET_HOVERED: Color32 = Color32::from_gray(225);

// ── Debug-view defaults ─────────────────────────────────────────────────
// Each default is also a member of its tool's swatch palette below, so a
// reset lands on a swatch that stays highlighted (the swatch row marks the
// entry exactly equal to the selected color).
/// Default face-normal line color.
pub const FACE_NORMAL_DEFAULT: Color32 = scene(scene_colors::FACE_NORMAL);
/// Default vertex-normal line color.
pub const VERTEX_NORMAL_DEFAULT: Color32 = scene(scene_colors::VERTEX_NORMAL);
/// Default wireframe line color.
pub const WIREFRAME_DEFAULT: Color32 = scene(scene_colors::WIREFRAME);
/// Default bounding-box edge color.
pub const BOUNDING_BOX_DEFAULT: Color32 = scene(scene_colors::BOUNDING_BOX);
/// Default UV-seam edge color.
pub const UV_SEAM_DEFAULT: Color32 = scene(scene_colors::UV_SEAM);

/// Default skeleton-overlay bone color.
pub const SKELETON_DEFAULT: Color32 = scene(scene_colors::SKELETON);

/// Swatch palette offered for the skeleton bone color row: the default,
/// white, black, amber, magenta, green.
pub const SKELETON_SWATCHES: [Color32; 6] = [
    SKELETON_DEFAULT,
    Color32::WHITE,
    Color32::BLACK,
    Color32::from_rgb(255, 205, 64),
    Color32::from_rgb(255, 96, 216),
    Color32::from_rgb(29, 255, 27),
];

/// Swatch palette offered for the normal-line color rows. Includes both
/// normal-view defaults so either can be restored by reset.
pub const NORMAL_SWATCHES: [Color32; 5] = [
    Color32::WHITE,
    Color32::BLACK,
    VERTEX_NORMAL_DEFAULT,
    Color32::from_rgb(29, 255, 27),
    FACE_NORMAL_DEFAULT,
];

/// Swatch palette offered for the UV-seam color row: green (default), white,
/// black, magenta, amber, cyan. The default leads so reset stays highlighted
/// on its swatch.
pub const UV_SEAM_SWATCHES: [Color32; 6] = [
    UV_SEAM_DEFAULT,
    Color32::WHITE,
    Color32::BLACK,
    Color32::from_rgb(255, 96, 216),
    Color32::from_rgb(255, 205, 64),
    Color32::from_rgb(32, 224, 232),
];

/// Default color of collision meshes' edges.
pub const COLLIDER_DEFAULT: Color32 = scene(scene_colors::COLLIDER);

/// Swatch palette offered for the collider color row: green (default), cyan,
/// amber, magenta, white.
pub const COLLIDER_SWATCHES: [Color32; 5] = [
    COLLIDER_DEFAULT,
    Color32::from_rgb(32, 224, 232),
    Color32::from_rgb(255, 176, 32),
    Color32::from_rgb(232, 64, 232),
    Color32::WHITE,
];

/// Swatch palette offered for the wireframe color row: grey (default), black,
/// red, cyan, green, white.
pub const WIREFRAME_SWATCHES: [Color32; 6] = [
    WIREFRAME_DEFAULT,
    Color32::BLACK,
    Color32::from_rgb(255, 27, 27),
    Color32::from_rgb(32, 224, 232),
    Color32::from_rgb(29, 255, 27),
    Color32::WHITE,
];

/// Swatch palette offered for the bounding-box color row: amber (default),
/// white, black, red, cyan, green. The default leads so reset stays
/// highlighted on its swatch.
pub const BOUNDING_BOX_SWATCHES: [Color32; 6] = [
    BOUNDING_BOX_DEFAULT,
    Color32::WHITE,
    Color32::BLACK,
    Color32::from_rgb(255, 27, 27),
    Color32::from_rgb(32, 224, 232),
    Color32::from_rgb(29, 255, 27),
];
