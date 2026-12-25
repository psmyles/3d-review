//! What each `--look` draws.
//!
//! The one place a look is described: its name on the command line, and the
//! viewer's settings it stands for. Everything a look does not name is as a
//! freshly opened viewer draws it.

use review_render::{
    ActiveMaterial, BufferView, HeatMap, IndexedColor, MaterialMode, SceneLook, ShadingMode,
    UV_STRETCH_LIMIT, VertexColorMode, ViewportBackground,
};

/// Wireframe edges, lighter than the viewer starts with: its quiet grey is chosen to
/// be read through, on a model that fills the window. In a small cell over a dark
/// background it hardly shows.
const WIREFRAME_COLOR: [f32; 4] = [0.6, 0.6, 0.6, 1.0];

/// How a subject is shaded.
///
/// To add one, add a variant here and answer what the compiler then asks for: its
/// name and its settings, in the two matches below, and its place in [`Look::ALL`] -
/// a variant left out there is never constructed, which is a warning, and warnings
/// fail the build.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    /// The viewer's defaults: source materials, IBL, ambient occlusion, tone map.
    Shaded,
    /// The same lighting over one uniform matte grey material.
    Matte,
    /// The interpolated vertex normal as colour, with no lighting at all.
    Normals,
    Wire,
    ShadedWire,
    /// The UV checker over UV set 0, lit: what texture swim and stretching look like.
    Checker,
    /// Each face coloured by its texel density against `--uv-density`.
    TexelDensity,
    /// Each face coloured by how much its UVs stretch it.
    UvStretch,
    /// A vertex colour channel read as a palette index (`--index`), each corner
    /// in the built-in palette's entry for it, magenta where it is no index.
    Palette,
    /// One vertex colour channel alone, as grey: what a bake into it holds.
    Red,
    Green,
    Blue,
}

/// What the command line sets for every look it asks for.
#[derive(Clone, Copy, Debug)]
pub struct LookOptions {
    pub background: ViewportBackground,
    /// Leave the background out, so the alpha is the scene's coverage.
    pub transparent: bool,
    pub grid: bool,
    pub skeleton: bool,
    /// The checker look's repeats per UV unit.
    pub checker_tiling: f32,
    /// UV units per metre: the texel-density look's target.
    pub uv_density: f32,
    /// The channel the palette look reads as an index, and how.
    pub index: IndexedColor,
}

impl Look {
    /// Every look, in the order the help lists them.
    pub const ALL: [Look; 12] = [
        Look::Shaded,
        Look::Matte,
        Look::Normals,
        Look::Wire,
        Look::ShadedWire,
        Look::Checker,
        Look::TexelDensity,
        Look::UvStretch,
        Look::Palette,
        Look::Red,
        Look::Green,
        Look::Blue,
    ];

    /// What `--look` calls it, and the images it writes.
    pub fn name(self) -> &'static str {
        match self {
            Look::Shaded => "shaded",
            Look::Matte => "matte",
            Look::Normals => "normals",
            Look::Wire => "wire",
            Look::ShadedWire => "shaded-wire",
            Look::Checker => "checker",
            Look::TexelDensity => "texel-density",
            Look::UvStretch => "uv-stretch",
            Look::Palette => "palette",
            Look::Red => "red",
            Look::Green => "green",
            Look::Blue => "blue",
        }
    }

    pub fn parse(name: &str) -> Option<Look> {
        Look::ALL.into_iter().find(|look| look.name() == name)
    }

    /// The look as the renderer takes it.
    pub fn scene(self, options: &LookOptions) -> SceneLook {
        let mut scene = SceneLook {
            background: options.background,
            transparent_background: options.transparent,
            ..SceneLook::default()
        };
        let debug = &mut scene.debug;
        debug.show_grid = options.grid;
        debug.show_skeleton = options.skeleton;
        debug.wireframe_color = WIREFRAME_COLOR;
        match self {
            Look::Shaded => {}
            Look::Matte => debug.material_mode = MaterialMode::Standard,
            Look::Normals => {
                debug.active_material = ActiveMaterial::Buffers;
                debug.buffer_view = BufferView::GeometricNormal;
                // Always on black, whatever was asked for: `compare` tells the
                // surface from the background by the decoded vector's length, and
                // black decodes to `(-1, -1, -1)`, which can never pass for a
                // normal. A grey can.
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
                debug.uv_checker_tiling = options.checker_tiling;
            }
            // A 1024-pixel texture at the layout's density is on target.
            Look::TexelDensity => {
                debug.heat_map = HeatMap::TexelDensity {
                    texture_size: 1024.0,
                    target: 1024.0 * options.uv_density,
                    tolerance: 2.0,
                };
            }
            Look::UvStretch => {
                debug.heat_map = HeatMap::UvStretch {
                    limit: UV_STRETCH_LIMIT,
                };
            }
            Look::Palette => {
                debug.active_material = ActiveMaterial::VertexColors;
                debug.vertex_color_mode = VertexColorMode::Indexed;
                debug.indexed_color = options.index;
            }
            Look::Red => {
                debug.active_material = ActiveMaterial::VertexColors;
                debug.vertex_color_mode = VertexColorMode::Red;
            }
            Look::Green => {
                debug.active_material = ActiveMaterial::VertexColors;
                debug.vertex_color_mode = VertexColorMode::Green;
            }
            Look::Blue => {
                debug.active_material = ActiveMaterial::VertexColors;
                debug.vertex_color_mode = VertexColorMode::Blue;
            }
        }
        scene
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPTIONS: LookOptions = LookOptions {
        background: ViewportBackground::White,
        transparent: true,
        grid: false,
        skeleton: false,
        checker_tiling: 16.0,
        uv_density: 1.0,
        index: IndexedColor {
            channel: 2,
            srgb: true,
        },
    };

    /// Two looks that name different settings are different pictures, so none of them
    /// is a second name for another. Each is found by its own name, which the help
    /// and the reference both list.
    #[test]
    fn every_look_is_its_own_and_is_listed_wherever_looks_are_chosen() {
        let words = |text: &str, name: &str| {
            text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
                .any(|word| word == name)
        };
        let reference = include_str!("../../../docs/cli.md");
        let reference = reference
            .split("\n## ")
            .find(|section| section.starts_with("render"))
            .expect("docs/cli.md describes `render`");
        for (index, look) in Look::ALL.into_iter().enumerate() {
            let name = look.name();
            assert_eq!(Look::parse(name), Some(look));
            assert!(words(crate::cli::USAGE, name), "--help leaves out {name}");
            assert!(words(reference, name), "docs/cli.md leaves out {name}");
            for other in &Look::ALL[..index] {
                assert_ne!(look.scene(&OPTIONS), other.scene(&OPTIONS), "{name}");
            }
        }
        assert_eq!(Look::parse("shiny"), None);
    }

    /// `compare` reads a normal back from every pixel, so nothing the command line
    /// asks for may be drawn behind or over them.
    #[test]
    fn the_normals_look_keeps_its_black_background() {
        let normals = Look::Normals.scene(&OPTIONS);
        assert_eq!(normals.background, ViewportBackground::Black);
        assert!(!normals.transparent_background);
        let matte = Look::Matte.scene(&OPTIONS);
        assert_eq!(matte.background, ViewportBackground::White);
        assert!(matte.transparent_background);
    }
}
