//! The UV viewport's model-derived geometry: where each corner lies on the UV plane,
//! and lists of those corners for the edges of the original polygons, the solid/island
//! fill they sit over, and the Aud workspace's highlight. Plus the connected-component
//! island coloring (union-find over UV-continuous faces).
//!
//! The corners' UVs are the only geometry the view holds, eight bytes each, and
//! everything drawn names its corners in them. As vertices of their own, two to an edge,
//! the edges of a big model take more than one buffer can hold, and the view came up
//! empty.

use review_model::ModelData;
use review_model::color::{linear_to_srgb, oklch_to_linear_srgb};

use crate::scene::UvTriangle;

use super::edges::shared_edge_list;

/// Color of the model's UV edges drawn over the grid (a readable cyan-blue).
pub(crate) const UV_EDGE_COLOR: [f32; 4] = [0.29, 0.64, 0.91, 0.99];
/// Flat fill color for the solid-shaded UV view (a muted steel blue, gamma-space
/// like the line colors). The wireframe is drawn on top of it.
const UV_FILL_SOLID_COLOR: [f32; 4] = [0.24, 0.34, 0.46, 1.0];

/// Which nodes' UVs the UV viewport lays out: the Outliner's node selection when
/// there is one, else every node, and in both cases minus the meshes the Outliner
/// has hidden — so hiding a part hides it in every workspace, and selecting parts
/// isolates their layout.
///
/// Resolved once per rebuild into a per-node inclusion mask; `None` draws
/// everything (nothing selected and nothing hidden, or a model whose per-triangle
/// node info cannot resolve a node at all — the same rule [`super::hidden::HiddenFilter`]
/// follows, so a malformed model still shows its UVs).
pub(crate) struct UvNodeScope<'a> {
    include: Option<Vec<bool>>,
    /// What a node outside the mask's range resolves to: excluded under a
    /// selection (it was not selected), included otherwise (it was not hidden).
    out_of_range: bool,
    /// Per-triangle owning node, present only when it runs parallel to the
    /// triangle list (so a lookup can't index out of range).
    triangle_node: Option<&'a [u32]>,
}

impl<'a> UvNodeScope<'a> {
    /// Resolve `selected_nodes` (sorted mesh/group node indices; a node covers its
    /// whole subtree) and `hidden_nodes` (Outliner-hidden mesh nodes) against
    /// `model`.
    pub(crate) fn new(model: &'a ModelData, selected_nodes: &[u32], hidden_nodes: &[u32]) -> Self {
        let triangle_count = model.indices.len() / 3;
        let triangle_node = (triangle_count != 0 && model.triangles.node.len() == triangle_count)
            .then_some(model.triangles.node.as_slice());
        if (selected_nodes.is_empty() && hidden_nodes.is_empty()) || triangle_node.is_none() {
            return Self {
                include: None,
                out_of_range: true,
                triangle_node: None,
            };
        }

        let node_count = model.nodes.len();
        let mut include = if selected_nodes.is_empty() {
            vec![true; node_count]
        } else {
            model.node_subtree_union(selected_nodes)
        };
        for &hidden in hidden_nodes {
            if let Some(slot) = include.get_mut(hidden as usize) {
                *slot = false;
            }
        }
        Self {
            include: Some(include),
            out_of_range: selected_nodes.is_empty(),
            triangle_node,
        }
    }

    /// Whether scene-graph node `node` is laid out.
    fn includes_node(&self, node: u32) -> bool {
        match &self.include {
            None => true,
            Some(mask) => mask
                .get(node as usize)
                .copied()
                .unwrap_or(self.out_of_range),
        }
    }

    /// Whether triangle `index` is laid out.
    fn includes_triangle(&self, index: usize) -> bool {
        match self.triangle_node {
            None => true,
            Some(nodes) => nodes
                .get(index)
                .is_none_or(|&node| self.includes_node(node)),
        }
    }

    /// Whether every triangle is laid out, which lets a builder skip the per-face
    /// node map entirely.
    fn includes_everything(&self) -> bool {
        self.include.is_none()
    }
}

/// Where every corner of `model` lies in UV set `channel`: what the lists below index.
pub(crate) fn uv_points(model: &ModelData, channel: u32) -> Vec<[f32; 2]> {
    (0..model.vertices.len())
        .map(|corner| model.uv_for_channel(corner, channel as usize).to_array())
        .collect()
}

/// The model's UV edges, traced over each *original* polygon like the model wireframe
/// ([`super::wireframe_edge_indices`]), as pairs of corners into `points`
/// ([`uv_points`]). An edge two faces share is listed once where the layout keeps them
/// together, and once for each side of a seam. Falls back to triangle edges when the
/// model arrives without face topology. Only the faces `scope` lays out are traced; a
/// model whose faces can't be mapped to nodes can't resolve the scope, so it traces
/// every face — the same fallback the 3D wireframe takes for a hidden mesh.
pub(crate) fn uv_edge_indices(
    model: &ModelData,
    points: &[[f32; 2]],
    scope: &UvNodeScope<'_>,
) -> Vec<u32> {
    let left_out = |node| node != u32::MAX && !scope.includes_node(node);
    shared_edge_list(
        model,
        (!scope.includes_everything()).then_some(&left_out),
        |a, b| points[a as usize] == points[b as usize],
    )
}

/// The filled triangles of the UV layout, used as the solid layer the UV wireframe is
/// drawn over. When `per_island` is false every triangle gets [`UV_FILL_SOLID_COLOR`];
/// when true each connected UV island of set `channel` is tinted a unique color (see
/// [`uv_island_colors`]). Only the triangles `scope` lays out are filled; island colors
/// are assigned over the *whole* model, so a part keeps its color as the selection
/// changes around it. `opacity` scales every color's alpha: below 1 the fill lets a
/// texture behind the layout show through.
pub(crate) fn uv_fill_triangles(
    model: &ModelData,
    channel: u32,
    per_island: bool,
    opacity: f32,
    scope: &UvNodeScope<'_>,
) -> Vec<UvTriangle> {
    // Per-face island colors, looked up per triangle via `to_face`: all triangles of a
    // face belong to the same island.
    let island_colors = per_island.then(|| uv_island_colors(model, channel as usize));
    let mut triangles = Vec::with_capacity(model.indices.len() / 3);
    for (index, &corners) in model.indices.as_chunks::<3>().0.iter().enumerate() {
        if !scope.includes_triangle(index) || !in_range(model, corners) {
            continue;
        }
        let [r, g, b, a] = island_colors
            .as_ref()
            .and_then(|colors| {
                let face = model.triangles.to_face.get(index).copied().unwrap_or(0);
                colors.get(face as usize).copied()
            })
            .unwrap_or(UV_FILL_SOLID_COLOR);
        triangles.push(UvTriangle::new(corners, [r, g, b, a * opacity]));
    }
    triangles
}

/// Whether a triangle's corners are all the model's.
fn in_range(model: &ModelData, corners: [u32; 3]) -> bool {
    corners
        .iter()
        .all(|&corner| (corner as usize) < model.vertices.len())
}

/// A per-*face* fill color assigning each connected UV island its own hue, in
/// first-seen order so colors are stable for a given mesh. The islands
/// themselves come from [`review_model::uv_islands`], which joins faces by 3D
/// adjacency so mirrored and overlapping islands stay apart. Indexed by face
/// ([`ModelData::faces`]); empty for a mesh without face topology, which the
/// caller fills solid.
fn uv_island_colors(model: &ModelData, channel: usize) -> Vec<[f32; 4]> {
    if model.faces.is_empty() {
        return Vec::new();
    }
    review_model::uv_islands::uv_islands(model, channel, |_| false)
        .island
        .into_iter()
        .map(island_color)
        .collect()
}

/// The Aud workspace's offending triangles in the UV layout: one flat-coloured
/// triangle per entry of `fills[severity]`, coloured `colors[severity]`, worst
/// severity last so it covers the rest.
pub(crate) fn uv_highlight_triangles(
    model: &ModelData,
    fills: [&[u32]; 3],
    colors: [[f32; 4]; 3],
) -> Vec<UvTriangle> {
    let triangles = model.indices.as_chunks::<3>().0;
    fills
        .iter()
        .zip(colors)
        .flat_map(|(fill, color)| {
            fill.iter()
                .filter_map(|&triangle| triangles.get(triangle as usize))
                .filter(|&&corners| in_range(model, corners))
                .map(move |&corners| UvTriangle::new(corners, color))
        })
        .collect()
}

/// Distinct, evenly-spread island color for the `index`-th UV island. Hues step
/// by the golden-ratio conjugate so successive islands stay far apart on the
/// wheel; OKLab lightness and chroma are fixed, so every island reads equally
/// light. Returned in gamma space (the scene shader emits a zero-normal vertex
/// color directly).
fn island_color(index: u32) -> [f32; 4] {
    let hue = (index as f32 * 0.618_034).fract();
    let [r, g, b] = oklch_to_linear_srgb(0.75, 0.12, hue).map(linear_to_srgb);
    [r, g, b, 1.0]
}

#[cfg(test)]
mod tests {
    use glam::{Vec2, Vec3, Vec4};
    use review_model::{SceneNode, TopologyFace, TriangleData, Vertex};

    use super::*;

    /// Two triangles sharing the edge (1,0,0)-(0,1,0), corner-split as import
    /// leaves them, with the UVs each face gives its three corners.
    fn two_faces(first: [Vec2; 3], second: [Vec2; 3]) -> ModelData {
        let positions = [
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec3::X,
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::Y,
        ];
        let uvs = first.into_iter().chain(second);
        let vertices = positions
            .into_iter()
            .zip(uvs)
            .map(|(position, uv)| Vertex {
                position,
                normal: Vec3::Z,
                uv,
                tangent: Vec4::new(1.0, 0.0, 0.0, 1.0),
                vertex_color: Vec4::ONE,
            })
            .collect();
        let mut model = ModelData {
            vertices,
            indices: (0..6).collect(),
            faces: vec![
                TopologyFace {
                    first_index: 0,
                    index_count: 3,
                },
                TopologyFace {
                    first_index: 3,
                    index_count: 3,
                },
            ],
            ..Default::default()
        };
        model.recompute_bounds();
        model
    }

    #[test]
    fn faces_whose_uvs_agree_across_their_edge_are_one_island() {
        let model = two_faces(
            [Vec2::ZERO, Vec2::X, Vec2::Y],
            [Vec2::X, Vec2::ONE, Vec2::Y],
        );
        let colors = uv_island_colors(&model, 0);
        assert_eq!(colors.len(), 2);
        assert_eq!(colors[0], colors[1]);
    }

    #[test]
    fn a_seam_splits_the_faces_into_two_islands() {
        // The second face's copy of the shared edge sits elsewhere in UV space.
        let seamed = two_faces(
            [Vec2::ZERO, Vec2::X, Vec2::Y],
            [
                Vec2::new(3.0, 0.0),
                Vec2::new(4.0, 1.0),
                Vec2::new(3.0, 1.0),
            ],
        );
        let colors = uv_island_colors(&seamed, 0);
        assert_ne!(colors[0], colors[1]);
    }

    #[test]
    fn a_mirrored_edge_is_a_seam_even_where_the_uvs_coincide() {
        // Both faces map the shared edge onto the same UV segment, but swapped
        // end for end: welding by UV alone would call this continuous.
        let mirrored = two_faces(
            [Vec2::ZERO, Vec2::X, Vec2::Y],
            [Vec2::Y, Vec2::ONE, Vec2::X],
        );
        let colors = uv_island_colors(&mirrored, 0);
        assert_ne!(colors[0], colors[1]);
    }

    #[test]
    fn a_mesh_without_face_topology_has_no_islands_to_colour() {
        let mut model = two_faces([Vec2::ZERO; 3], [Vec2::ZERO; 3]);
        model.faces.clear();
        assert!(uv_island_colors(&model, 0).is_empty());
    }
    /// [`two_faces`] with each face owned by its own node — node 1 a child of
    /// node 0 — the way import tags a two-part hierarchy.
    fn two_parts() -> ModelData {
        let mut model = two_faces(
            [Vec2::ZERO, Vec2::X, Vec2::Y],
            [Vec2::X, Vec2::ONE, Vec2::Y],
        );
        model.nodes = vec![
            SceneNode::default(),
            SceneNode {
                parent: Some(0),
                ..SceneNode::default()
            },
        ];
        model.triangles = TriangleData {
            to_face: vec![0, 1],
            material: vec![0, 0],
            node: vec![0, 1],
        };
        model
    }

    /// The edges of one part of [`two_parts`], and of both. Each is an object of its own,
    /// so the edge they meet on is there for either.
    const ONE: usize = 3;
    const BOTH: usize = 6;

    /// How many edges the UV wireframe draws.
    fn drawn_edges(model: &ModelData, selected: &[u32], hidden: &[u32]) -> usize {
        let scope = UvNodeScope::new(model, selected, hidden);
        uv_edge_indices(model, &uv_points(model, 0), &scope).len() / 2
    }

    /// How many triangles a UV fill laid out.
    fn filled_triangles(model: &ModelData, selected: &[u32], hidden: &[u32]) -> usize {
        let scope = UvNodeScope::new(model, selected, hidden);
        uv_fill_triangles(model, 0, false, 1.0, &scope).len()
    }

    #[test]
    fn nothing_selected_or_hidden_lays_out_every_face() {
        let model = two_parts();
        assert_eq!(drawn_edges(&model, &[], &[]), BOTH);
        assert_eq!(filled_triangles(&model, &[], &[]), 2);
    }

    #[test]
    fn a_selection_lays_out_only_its_subtree() {
        let model = two_parts();
        // The child alone is its own face.
        assert_eq!(drawn_edges(&model, &[1], &[]), ONE);
        assert_eq!(filled_triangles(&model, &[1], &[]), 1);
        // The parent covers its child too.
        assert_eq!(drawn_edges(&model, &[0], &[]), BOTH);
        assert_eq!(filled_triangles(&model, &[0], &[]), 2);
    }

    #[test]
    fn a_hidden_mesh_is_never_laid_out_even_when_selected() {
        let model = two_parts();
        assert_eq!(drawn_edges(&model, &[], &[0]), ONE);
        assert_eq!(filled_triangles(&model, &[], &[0]), 1);
        assert_eq!(drawn_edges(&model, &[1], &[1]), 0);
        assert_eq!(filled_triangles(&model, &[1], &[1]), 0);
    }

    /// A model whose triangles carry no node info can't resolve the scope, so
    /// it draws everything rather than nothing — the hidden-mesh filter's rule. Nor can
    /// it tell its objects apart, so the edge they meet on is one.
    #[test]
    fn a_model_without_node_info_lays_out_everything() {
        let mut model = two_parts();
        model.triangles.node.clear();
        assert_eq!(drawn_edges(&model, &[1], &[0]), BOTH - 1);
        assert_eq!(filled_triangles(&model, &[1], &[0]), 2);
    }

    /// The triangle fallback (no face topology) honours the scope too.
    #[test]
    fn the_triangle_fallback_honours_the_scope() {
        let mut model = two_parts();
        model.faces.clear();
        assert_eq!(drawn_edges(&model, &[1], &[]), ONE);
        assert_eq!(drawn_edges(&model, &[], &[]), BOTH);
    }

    /// The parts of one face each share the edge between them; the layout draws it once
    /// where their UVs agree on it, and for both where a seam parts them.
    #[test]
    fn a_shared_edge_is_drawn_once_unless_a_seam_parts_it() {
        let first = [Vec2::ZERO, Vec2::X, Vec2::Y];
        let joined = two_faces(first, [Vec2::X, Vec2::ONE, Vec2::Y]);
        assert_eq!(drawn_edges(&joined, &[], &[]), 5);
        let seamed = two_faces(first, [Vec2::X, Vec2::ONE, Vec2::splat(3.0)]);
        assert_eq!(drawn_edges(&seamed, &[], &[]), 6);
    }

    /// A model with one UV set keeps it in its vertices, and one with more in arrays.
    #[test]
    fn the_points_are_the_asked_for_sets() {
        let mut model = two_parts();
        let sets: [Vec<Vec2>; 2] = [
            model.vertices.iter().map(|vertex| vertex.uv).collect(),
            vec![Vec2::splat(0.5); model.vertices.len()],
        ];
        let [own, second] = sets.clone().map(|set| {
            let points = set.iter().map(|uv| uv.to_array());
            points.collect::<Vec<_>>()
        });
        assert_eq!(uv_points(&model, 0), own);
        assert_eq!(uv_points(&model, 1), own, "a set it has not got");
        model.uv_channels = sets.to_vec();
        assert_eq!(uv_points(&model, 0), own);
        assert_eq!(uv_points(&model, 1), second);
    }

    /// The UV half's offender fill lays each offending triangle out by its corners, in
    /// its severity's colour, and skips an index past the end.
    #[test]
    fn the_uv_highlight_lays_offenders_out_by_their_corners() {
        let model = two_faces(
            [Vec2::ZERO, Vec2::X, Vec2::Y],
            [Vec2::X, Vec2::ONE, Vec2::Y],
        );
        let colors = [[0.0; 4], [1.0, 0.5, 0.0, 0.6], [0.0; 4]];
        let triangles = uv_highlight_triangles(&model, [&[], &[1, 9], &[]], colors);
        assert_eq!(triangles.len(), 1, "triangle 9 does not exist");
        assert_eq!(triangles[0].corners, [3, 4, 5]);
        assert_eq!(triangles[0].color, [255, 128, 0, 153]);
    }
}
