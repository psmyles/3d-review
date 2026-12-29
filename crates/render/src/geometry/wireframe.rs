//! The model wireframe, and the edges of the parts drawn as nothing else.
//!
//! The pivot and bounding box are in [`super::markers`], the normal lines in
//! [`super::normal_lines`] and the seam view in [`super::uv_seams`].

use review_model::ModelData;

use super::deform::corner_deform;
use super::edges::{for_each_edge, shared_edge_list};
use super::hidden::HiddenFilter;
use super::vertex::push_line_deformed;
use crate::scene::VertexList;

/// The model wireframe: each *original* polygon's edges (quads stay quads, n-gons
/// stay n-gons — not the triangulated diagonals, which a viewer must not show as
/// real edges; Maya/Blender don't), as a **list of the mesh's own corners**, two for
/// each edge and an edge faces share once ([`shared_edge_list`]).
///
/// Faces owned by an Outliner-hidden mesh are skipped (their edges disappear with the
/// mesh); a model that somehow arrives without face topology falls back to triangle
/// edges.
///
/// Corners, not a fresh vertex stream, because this is invariant 1 exactly:
/// a derived view indexes *into* the shared geometry. Two `u32`s per edge is 8 bytes
/// where two `SceneVertex`es are 64 — the 8× that makes the wireframe cheap enough to
/// build without a visible hitch, and cheap enough to keep resident across a toggle (see
/// `DerivedViews::wireframe_edges`). It also drops the two things that used to be
/// baked into every vertex: the deform lane (the mesh corner already carries its
/// own, so a skinned wireframe follows the skin for free) and the colour, which
/// moves to the `selection_color` uniform — so dragging the wireframe colour
/// slider now rebuilds nothing at all.
///
/// The returned indices address [`ModelData::vertices`] directly, which is
/// exactly what the mesh vertex buffer holds (`model_mesh` maps it 1:1);
/// out-of-range corners are dropped per edge. `lanes` are those corners' own: two
/// faces whose corners deform apart each keep their edge, or one of them would lose it
/// as the pose opens the seam between them.
pub(crate) fn wireframe_edge_indices(
    model: &ModelData,
    lanes: &[[u32; 4]],
    hidden_nodes: &[u32],
) -> Vec<u32> {
    let hidden = HiddenFilter::new(model, hidden_nodes);
    let is_hidden = |node| hidden.contains_node(node);
    shared_edge_list(model, hidden.is_active().then_some(&is_hidden), |a, b| {
        corner_deform(lanes, a as usize) == corner_deform(lanes, b as usize)
    })
}

/// The polygon edges of the mesh nodes in `nodes` (sorted), as a line list in
/// `color` that bends with a skinned mesh as the wireframe does. Empty for a
/// model without per-triangle node info, which cannot tell one node's faces
/// from another's.
pub(crate) fn node_edge_lines(
    model: &ModelData,
    lanes: &[[u32; 4]],
    nodes: &[u32],
    color: [f32; 4],
) -> VertexList {
    if nodes.is_empty() || model.triangles.node.len() != model.indices.len() / 3 {
        return VertexList::default();
    }
    let mut lines = VertexList::default();
    // Every other node is left out; a face that names none is not one of theirs.
    let other_node =
        |node: u32| (node as usize) < model.nodes.len() && nodes.binary_search(&node).is_err();
    for_each_edge(model, Some(&other_node), |a, b| {
        let (a, b) = (a as usize, b as usize);
        push_line_deformed(
            &mut lines,
            model.vertices[a].position.to_array(),
            model.vertices[b].position.to_array(),
            color,
            corner_deform(lanes, a),
            corner_deform(lanes, b),
        );
    });
    lines
}

#[cfg(test)]
mod tests {
    use glam::{Vec2, Vec3, Vec4};
    use review_model::{TriangleData, Vertex};

    use super::*;

    fn corner(index: usize) -> Vertex {
        Vertex {
            position: Vec3::new(index as f32, 0.0, 0.0),
            normal: Vec3::Y,
            uv: Vec2::ZERO,
            tangent: Vec4::new(1.0, 0.0, 0.0, 1.0),
            vertex_color: Vec4::ONE,
        }
    }

    /// The wireframe overlay drops the edges of an Outliner-hidden mesh: hiding a
    /// node removes exactly its faces' line segments, while an empty hidden set
    /// keeps every edge.
    #[test]
    fn wireframe_edges_drop_hidden_nodes() {
        // 3 triangular faces: faces 0,1 owned by node 0, face 2 by node 1.
        let tri_node = vec![0u32, 0, 1];
        let tri_to_face = vec![0u32, 1, 2];
        let triangle_count = tri_node.len();
        let vertices: Vec<Vertex> = (0..triangle_count * 3).map(corner).collect();
        let indices: Vec<u32> = (0..(triangle_count * 3) as u32).collect();
        use review_model::TopologyFace;
        let faces: Vec<TopologyFace> = (0..triangle_count as u32)
            .map(|f| TopologyFace {
                first_index: f * 3,
                index_count: 3,
            })
            .collect();
        let model = ModelData {
            vertices,
            indices,
            faces,
            triangles: TriangleData {
                to_face: tri_to_face,
                node: tri_node,
                ..Default::default()
            },
            ..Default::default()
        };

        // Nothing hidden -> all 3 faces, 3 edges each, 2 indices per edge = 18.
        let all = wireframe_edge_indices(&model, &[], &[]);
        assert_eq!(all.len(), 18);
        // Every index addresses a real vertex of the shared mesh buffer.
        assert!(all.iter().all(|&i| (i as usize) < model.vertices.len()));
        // Hide node 0 -> only face 2 survives (6 indices), and they are its corners.
        assert_eq!(
            wireframe_edge_indices(&model, &[], &[0]),
            vec![6, 7, 7, 8, 8, 6]
        );
        // Hide both nodes -> no edges at all.
        assert!(wireframe_edge_indices(&model, &[], &[0, 1]).is_empty());
    }
}
