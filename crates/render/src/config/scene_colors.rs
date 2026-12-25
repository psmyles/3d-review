//! The colours of the scene's overlays and diagnostic ramps, defined once for
//! every host. Display bytes, as a colour picker shows them.
//!
//! These are [`SceneDebugOptions`](super::SceneDebugOptions)'s defaults, and the
//! ramps the diagnostic views always draw with. The viewer's theme tokens refer to
//! them, so its swatches and legends show the colours on screen; the render engine
//! and the file-browser previews have no theme and draw in the same ones.

/// The heat maps' three stops: below the target, on it, above it.
pub const HEAT_LOW: [u8; 3] = [70, 130, 255];
pub const HEAT_TARGET: [u8; 3] = [80, 215, 100];
pub const HEAT_HIGH: [u8; 3] = [255, 80, 64];

/// The overdraw views' four stops, low to high (one layer or one shaded pixel, up
/// to the ramp's top), and the colour of a pixel no surface covers.
pub const OVERDRAW_1: [u8; 3] = [30, 70, 150];
pub const OVERDRAW_2: [u8; 3] = [60, 190, 110];
pub const OVERDRAW_3: [u8; 3] = [245, 205, 60];
pub const OVERDRAW_4: [u8; 3] = [255, 70, 55];
pub const OVERDRAW_EMPTY: [u8; 3] = [14, 14, 16];

/// The model wireframe: a dark grey, quiet enough to read the surface through.
pub const WIREFRAME: [u8; 3] = [100, 100, 100];
pub const FACE_NORMAL: [u8; 3] = [255, 27, 27];
pub const VERTEX_NORMAL: [u8; 3] = [32, 224, 232];
/// UV seams: the bright green a DCC tool marks texture borders in. A seam is drawn
/// over the wireframe on the same edge, so the colour is all that separates the
/// two - hence one no other overlay starts with.
pub const UV_SEAM: [u8; 3] = [29, 255, 27];
/// The bounding box: an amber that reads against the shaded model and the grid.
pub const BOUNDING_BOX: [u8; 3] = [255, 205, 64];
/// The skeleton's bones: a bright cyan-blue, apart from both skin tones and the
/// orange of a selection.
pub const SKELETON: [u8; 3] = [89, 184, 255];
/// Collision meshes' edges: a physics-debug green, apart from every other line.
pub const COLLIDER: [u8; 3] = [64, 230, 120];

/// What is selected: a punchy orange, so it reads against an arbitrary surface and
/// the grey wireframe.
pub const SELECTION: [u8; 3] = [255, 140, 35];
/// What a click would select: a pale red, deliberately across the colour wheel
/// from [`SELECTION`]'s orange rather than a lighter shade of it. The two fills sit
/// side by side the moment the pointer rests next to something already selected, and
/// a difference in lightness alone is not enough to tell "would be selected" from
/// "is selected". Equal green and blue keep it a clean red with no orange cast.
pub const HOVER: [u8; 3] = [255, 135, 135];
/// How opaque the hover fill is: firm enough to notice without looking for it, and
/// clearly under the selection's, so a preview is also visibly lighter than a
/// selection where the two meet.
pub const HOVER_FILL_OPACITY: f32 = 0.28;
/// How opaque the selection fill is. It lasts as long as something is selected, so
/// this is the level it holds throughout.
///
/// Pitched to be unmistakable rather than tasteful: the fill has to answer "which part
/// is selected" from across a crowded scene, on a model whose own colours are arbitrary
/// and often already warm. A gentler wash looked right on a grey test mesh and all but
/// vanished on a textured one. The surface's shading and wireframe still read through
/// it, which is what keeps this a highlight rather than a repaint.
pub const SELECTION_FILL_OPACITY: f32 = 0.45;

/// `color` as the shaders take an overlay colour: 0..1, still gamma-encoded.
pub(crate) const fn display_rgb(color: [u8; 3]) -> [f32; 3] {
    [
        color[0] as f32 / 255.0,
        color[1] as f32 / 255.0,
        color[2] as f32 / 255.0,
    ]
}

/// [`display_rgb`] with an opacity.
pub(crate) const fn display_rgba(color: [u8; 3], opacity: f32) -> [f32; 4] {
    let [r, g, b] = display_rgb(color);
    [r, g, b, opacity]
}
