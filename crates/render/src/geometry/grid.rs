//! The 2D UV viewport's 0..1 unit-square grid, which depends on no model. The 3D
//! view's floor has no geometry: `fs_grid` rules it per pixel.

use crate::scene::SceneVertex;

use super::deform::NO_DEFORM;
use super::vertex::push_line;

/// Color of the UV unit-square border (the 0..1 outline), gamma-space (the line
/// shader returns the vertex color directly into the gamma framebuffer).
const UV_GRID_BORDER_COLOR: [f32; 4] = [0.42, 0.49, 0.54, 0.7];
/// Color of the interior UV grid subdivisions (every 0.1 of the unit square).
const UV_GRID_CELL_COLOR: [f32; 4] = [0.33, 0.38, 0.42, 0.32];

/// The 0..1 reference grid for the UV viewport, in UV-plane coordinates
/// (positions are `(u, v, 0)`). Ten subdivisions per axis plus a stronger
/// border at 0 and 1, in the 3D floor grid's colors.
pub(crate) fn uv_grid_lines() -> Vec<SceneVertex> {
    const CELLS: i32 = 10;
    let mut vertices = Vec::with_capacity(((CELLS + 1) * 2 * 2) as usize);

    for line in 0..=CELLS {
        let coord = line as f32 / CELLS as f32;
        // The 0 and 1 lines form the unit-square border; the rest are cells.
        let color = if line == 0 || line == CELLS {
            UV_GRID_BORDER_COLOR
        } else {
            UV_GRID_CELL_COLOR
        };
        // Vertical line (constant u) and horizontal line (constant v).
        push_line(
            &mut vertices,
            [coord, 0.0, 0.0],
            [coord, 1.0, 0.0],
            color,
            NO_DEFORM,
        );
        push_line(
            &mut vertices,
            [0.0, coord, 0.0],
            [1.0, coord, 0.0],
            color,
            NO_DEFORM,
        );
    }

    vertices
}
