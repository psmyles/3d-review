//! What each [`Look`] draws: the viewer's settings it stands for.
//!
//! The looks themselves - their names, what `--help` says of them - are
//! `review_batch::render`'s, shared with the CLI that asks for them. Everything a look
//! does not name is as a freshly opened viewer draws it ([`SceneLook`]).

use review_batch::render::{Background, Drawing, Look};
use review_render::{
    ActiveMaterial, BufferView, CHECKER_SQUARES, HeatMap, IndexedColor, MaterialMode, SceneLook,
    ShadingMode, UV_STRETCH_LIMIT, VertexColorMode, ViewportBackground,
};

/// Wireframe edges, lighter than the viewer starts with: its quiet grey is chosen to
/// be read through, on a model that fills the window. In a small cell over a dark
/// background it hardly shows.
const WIREFRAME_COLOR: [f32; 4] = [0.6, 0.6, 0.6, 1.0];

/// The checker's repeats across the 0..1 UV range when no size is asked for: more than
/// the viewer starts with, since stretching is read off squares, and a cell of a sheet
/// shows a whole model small.
const CHECKER_REPEATS: f32 = 16.0;

/// `look` as the renderer takes it, with what `drawing` sets for all of them.
pub fn scene(look: Look, drawing: &Drawing) -> SceneLook {
    let mut scene = SceneLook {
        background: background(drawing.background),
        transparent_background: drawing.transparent,
        ..SceneLook::default()
    };
    let debug = &mut scene.debug;
    debug.show_grid = drawing.grid;
    debug.show_skeleton = drawing.skeleton;
    debug.wireframe_color = WIREFRAME_COLOR;
    let mut vertex_colors = |mode| {
        debug.active_material = ActiveMaterial::VertexColors;
        debug.vertex_color_mode = mode;
    };
    match look {
        Look::Shaded => {}
        Look::Matte => debug.material_mode = MaterialMode::Standard,
        Look::Normals => {
            debug.active_material = ActiveMaterial::Buffers;
            debug.buffer_view = BufferView::GeometricNormal;
            // Always on black, whatever was asked for: a pixel is a direction, and
            // `compare` tells the surface from the background by the decoded
            // vector's length. Black decodes to `(-1, -1, -1)`, which can never
            // pass for a normal. A grey can.
            scene.background = ViewportBackground::Black;
            scene.transparent_background = false;
        }
        Look::Wire => debug.shading_mode = ShadingMode::Wireframe,
        Look::ShadedWire => {
            debug.material_mode = MaterialMode::Standard;
            debug.wireframe_overlay = true;
        }
        Look::Checker => {
            debug.active_material = ActiveMaterial::UvChecker;
            debug.uv_checker_tiling = drawing.checker_square.map_or(CHECKER_REPEATS, |square| {
                1.0 / (CHECKER_SQUARES * square * drawing.uv_density)
            });
        }
        // A 1024-pixel texture at the layout's density is on target.
        Look::TexelDensity => {
            debug.heat_map = HeatMap::TexelDensity {
                texture_size: 1024.0,
                target: 1024.0 * drawing.uv_density,
                tolerance: 2.0,
            };
        }
        Look::UvStretch => {
            debug.heat_map = HeatMap::UvStretch {
                limit: UV_STRETCH_LIMIT,
            };
        }
        Look::Palette => {
            vertex_colors(VertexColorMode::Indexed);
            debug.indexed_color = IndexedColor {
                channel: drawing.index.channel,
                srgb: drawing.index.srgb,
            };
        }
        Look::Red => vertex_colors(VertexColorMode::Red),
        Look::Green => vertex_colors(VertexColorMode::Green),
        Look::Blue => vertex_colors(VertexColorMode::Blue),
    }
    scene
}

fn background(background: Background) -> ViewportBackground {
    match background {
        Background::Black => ViewportBackground::Black,
        Background::Grey25 => ViewportBackground::Grey25,
        Background::Grey50 => ViewportBackground::Grey50,
        Background::Grey75 => ViewportBackground::Grey75,
        Background::White => ViewportBackground::White,
        Background::Gradient => ViewportBackground::Gradient,
    }
}

#[cfg(test)]
mod tests {
    use review_batch::render::Index;

    use super::*;

    fn drawing() -> Drawing {
        Drawing {
            background: Background::White,
            transparent: true,
            index: Index {
                channel: 2,
                srgb: true,
            },
            ..Drawing::default()
        }
    }

    /// Two looks that name different settings are different pictures, so none of them
    /// is a second name for another.
    #[test]
    fn every_look_is_its_own_picture() {
        for (index, &look) in Look::ALL.iter().enumerate() {
            for &other in &Look::ALL[..index] {
                assert_ne!(
                    scene(look, &drawing()),
                    scene(other, &drawing()),
                    "{} and {}",
                    look.name(),
                    other.name()
                );
            }
        }
    }

    /// `compare` reads a normal back from every pixel, so nothing may be behind them
    /// that could pass for one.
    #[test]
    fn the_normals_look_keeps_its_black_background() {
        let normals = scene(Look::Normals, &drawing());
        assert_eq!(normals.background, ViewportBackground::Black);
        assert!(!normals.transparent_background);
        let matte = scene(Look::Matte, &drawing());
        assert_eq!(matte.background, ViewportBackground::White);
        assert!(matte.transparent_background);
    }

    /// So many repeats of a texture, or squares of a size in metres.
    #[test]
    fn a_checker_square_is_as_big_as_asked() {
        let tiling = |drawing: &Drawing| scene(Look::Checker, drawing).debug.uv_checker_tiling;
        assert_eq!(tiling(&drawing()), CHECKER_REPEATS);
        let sized = Drawing {
            checker_square: Some(0.25),
            uv_density: 0.5,
            ..drawing()
        };
        // One UV unit is 2 m, which is 8 squares of 0.25 m.
        assert_eq!(tiling(&sized) * CHECKER_SQUARES, 8.0);
    }
}
