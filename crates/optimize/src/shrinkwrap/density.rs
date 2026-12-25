//! How many triangles a wrap makes: the most one object's shell may have, the
//! count it is reduced to, and about what a whole scene will come to, known
//! before any of it is built.
//!
//! Both methods read the shell off a lattice, so its triangles follow the
//! object's surface and the square of the resolution, and neither the object's
//! own triangle count nor how many objects there are holds them back. The cap
//! keeps one object's shell to something a machine can hold; the forecast is for
//! the rest, a scene whose objects are each within it and together are not.

use glam::Vec3;

use crate::meshopt::{self, SimplifyAttributes, options};
use crate::notice::OptWarning;
use crate::stack::{ShellTarget, ShrinkwrapMethod, ShrinkwrapParams};
use crate::submesh::Submesh;

use super::mc::Surface;

/// The most triangles one object's shell may have before its resolution is
/// lowered. Halving the resolution roughly quarters the shell, so this converges
/// in a step or two. A scene that comes to more than this all together is what
/// the run warns about.
pub(super) const MAX_TRIANGLES: usize = 4_000_000;

/// The lowest resolution a wrap is lowered to, whatever comes out at it.
pub(super) const RESOLUTION_FLOOR: u32 = 16;

/// Fewest triangles a reduction may aim for: below this there is no closed
/// shell left to speak of.
const MIN_TARGET_TRIANGLES: usize = 12;

/// The triangle count the shell is to be reduced to, or `None` to keep it as it
/// came. `source_triangles` is the object's own count before the wrap.
pub(super) fn target_triangles(
    source_triangles: usize,
    params: &ShrinkwrapParams,
) -> Option<usize> {
    let target = match params.target() {
        ShellTarget::Keep => return None,
        ShellTarget::Ratio => {
            (source_triangles as f64 * f64::from(params.target_ratio.max(0.0))).round() as usize
        }
        ShellTarget::Triangles => params.target_triangles as usize,
    };
    Some(target.max(MIN_TARGET_TRIANGLES))
}

/// Simplify the bare shell toward `target` triangles, positions only.
///
/// Before the attributes come back rather than after: the shell has no UV or
/// material seams yet, which is exactly what would stall a Reduce placed below
/// the Shrinkwrap. The error limit is left wide open - the target is the only
/// stop, as it is in meshoptimizer's own remesh pipeline - and `PreserveFolds`
/// keeps the rim of a thin sheet, which the voxel method emits as two
/// coincident, opposite-facing surfaces, from eroding as it goes.
pub(super) fn reduce(surface: &mut Surface, target: usize, regularize: bool) {
    let _z = crate::prof::zone!("Reduce Shell");
    if surface.triangle_count() <= target {
        return;
    }
    let positions: Vec<f32> = surface
        .positions
        .iter()
        .flat_map(|p| p.to_array())
        .collect();
    let mut flags = options::simplify::PRESERVE_FOLDS;
    if regularize {
        flags |= options::simplify::REGULARIZE_LIGHT;
    }
    if let Ok(outcome) = meshopt::simplify(
        &surface.indices,
        &positions,
        surface.positions.len(),
        &SimplifyAttributes::default(),
        target * 3,
        1.0,
        flags,
    ) && !outcome.indices.is_empty()
    {
        surface.indices = outcome.indices;
    }
}

/// The lattice edges each method follows. Marching tetrahedra cuts a cell along
/// its face and body diagonals as well as its sides; the voxel method knows only
/// the sides.
const TETRAHEDRA_EDGES: [Vec3; 7] = [
    Vec3::X,
    Vec3::Y,
    Vec3::Z,
    Vec3::new(1.0, 1.0, 0.0),
    Vec3::new(1.0, 0.0, 1.0),
    Vec3::new(0.0, 1.0, 1.0),
    Vec3::ONE,
];
const VOXEL_EDGES: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];

/// About how many triangles wrapping one object will make.
///
/// One sum serves both methods. The surface crosses the lattice edges running
/// along `d` once for every cell of its area seen along `d`, and each crossing is
/// worth two triangles: to marching tetrahedra it is a point, and a closed
/// surface has twice as many triangles as points; to the voxel method it is a
/// quad. What the sum cannot know is what the wrap does to the shape, so parts
/// buried in other parts are counted though the shell passes them by.
pub(super) fn forecast(pieces: &[&Submesh], params: &ShrinkwrapParams) -> usize {
    let (edges, resolution, sides): (&[Vec3], u32, f64) = match params.method {
        ShrinkwrapMethod::Winding => (&TETRAHEDRA_EDGES, params.resolution, 1.0),
        ShrinkwrapMethod::Voxel => {
            let sides = if params.voxel_shell { 2.0 } else { 1.0 };
            (&VOXEL_EDGES, params.voxel_resolution, sides)
        }
    };
    let mut bounds = review_model::Bounds::EMPTY;
    let mut crossings = 0.0f64;
    let mut source_triangles = 0;
    for piece in pieces {
        source_triangles += piece.triangle_count();
        for triangle in piece.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|corner| piece.vertices[corner as usize].position);
            for corner in [a, b, c] {
                bounds.include_point(corner);
            }
            let twice_area = (b - a).cross(c - a);
            for edge in edges {
                crossings += f64::from(twice_area.dot(*edge).abs()) * 0.5;
            }
        }
    }
    if bounds.is_empty() {
        return 0;
    }
    let cell = f64::from(bounds.size().max_element().max(1.0e-6)) / f64::from(resolution);
    let mut triangles = 2.0 * sides * crossings / (cell * cell);
    // Lowered as the wrap itself lowers it.
    let mut resolution = resolution;
    while triangles > MAX_TRIANGLES as f64 && resolution > RESOLUTION_FLOOR {
        resolution /= 2;
        triangles /= 4.0;
    }
    let triangles = (triangles as usize).min(MAX_TRIANGLES);
    target_triangles(source_triangles, params).map_or(triangles, |target| target.min(triangles))
}

/// What to say before wrapping objects that will come to `triangles` between
/// them, or `None` when that is no more than one object may have.
pub(super) fn heavy_scene(objects: usize, triangles: usize) -> Option<OptWarning> {
    (triangles > MAX_TRIANGLES).then(|| OptWarning::ShrinkwrapHeavyScene {
        objects,
        millions: (triangles as f64 / 1.0e6).round() as u32,
    })
}
