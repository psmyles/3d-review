//! CPU-side vertex generation for the UV view's static grid and the derived debug
//! views (wireframe, face/vertex normal lines).
//!
//! These index *into* the shared [`ModelData`] buffers (invariant 1) and produce
//! flat [`VertexList`](crate::scene::VertexList)s for upload; they never
//! copy or re-own geometry. Each builder takes its visual parameters explicitly
//! so the renderer can rebuild a single view live when its slider/color changes.
//!
//! Organized by purpose: [`vertex`] holds the shared emit helpers; [`hidden`] the
//! Outliner hidden-mesh filter every visibility-aware builder resolves through;
//! [`grid`] the UV view's reference grid; [`mesh`] the shaded mesh + per-material
//! reorder; [`select`] the selection/visibility draw lists; [`edges`] the polygon
//! edges [`wireframe`] and [`uv`] list; [`wireframe`] the model wireframe; [`markers`] the pivot and bounding box; [`normal_lines`] the
//! face and vertex normals; [`uv_seams`] the seam view; [`skeleton`] the bone
//! overlay; [`trajectory`] the animation curves; [`skin`] the weight heat map;
//! [`uv`] the UV viewport geometry.
//!
//! [`ModelData`]: review_model::ModelData

mod audit;
pub(crate) mod deform;
mod edges;
mod grid;
mod heat;
mod hidden;
mod indexed;
mod markers;
mod mesh;
mod normal_lines;
mod select;
mod skeleton;
mod skin;
mod trajectory;
mod uv;
mod uv_seams;
mod vertex;
mod wireframe;

pub(crate) use audit::audit_lines;
pub(crate) use grid::uv_grid_lines;
pub(crate) use heat::heat_vertices;
pub(crate) use hidden::visible_triangle_indices;
pub(crate) use indexed::vertex_color_view_vertices;
pub use indexed::{NOT_AN_INDEX, default_palette_color, palette_index};
pub(crate) use markers::{bounding_box_lines, model_pivot, pivot_half_extent, pivot_lines};
pub(crate) use mesh::{group_triangles, model_mesh};
pub(crate) use normal_lines::{face_normal_lines, vertex_normal_lines};
pub(crate) use select::{selected_triangle_mask, selection_geometry, visible_geometry};
pub use skeleton::{BONE_PICK_TOLERANCE_POINTS, pick_bone_shape, posed_joint_positions};
pub(crate) use skeleton::{BoneTint, skeleton_fill_triangles, skeleton_lines};
pub(crate) use skin::skin_weight_vertices;
pub(crate) use trajectory::{trajectory_geometry, trajectory_node_colors};
pub(crate) use uv::{
    UV_EDGE_COLOR, UvNodeScope, uv_edge_indices, uv_fill_triangles, uv_highlight_triangles,
    uv_points,
};
pub(crate) use uv_seams::uv_seam_lines;
pub(crate) use wireframe::{node_edge_lines, wireframe_edge_indices};
