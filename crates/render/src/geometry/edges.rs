//! The edges of the original polygons, walked and listed: what the model wireframe
//! and the UV layout's are made of.
//!
//! Both are lists of the mesh's own corners, two for each edge, for a shader to pull
//! its ends by (invariant 1).

use std::borrow::Cow;

use review_model::ModelData;
use review_model::topology::logical_ids;

/// Hand `edge` the two corners of every edge of every *original* polygon: quads stay
/// quads and n-gons n-gons, without the triangulation's diagonals, which are no edges
/// of the model. A model without face topology gives its triangles' edges. An edge two
/// faces share comes once from each of them.
///
/// `leave_out` says which nodes' faces are passed over (`u32::MAX` for a face whose
/// node is unknown), and is `None` when none are: naming each face's node costs a walk
/// over the triangles.
pub(super) fn for_each_edge(
    model: &ModelData,
    leave_out: Option<&dyn Fn(u32) -> bool>,
    mut edge: impl FnMut(u32, u32),
) {
    let vertex_count = model.vertices.len();
    let mut give = |a: usize, b: usize| {
        if a < vertex_count && b < vertex_count {
            edge(a as u32, b as u32);
        }
    };

    if model.faces.is_empty() {
        let triangles = model.indices.as_chunks::<3>().0;
        let nodes =
            (model.triangles.node.len() == triangles.len()).then_some(&model.triangles.node);
        for (index, triangle) in triangles.iter().enumerate() {
            if leave_out
                .is_some_and(|leave_out| leave_out(nodes.map_or(u32::MAX, |nodes| nodes[index])))
            {
                continue;
            }
            let [a, b, c] = triangle.map(|corner| corner as usize);
            give(a, b);
            give(b, c);
            give(c, a);
        }
        return;
    }

    // Import lays out each face's corners as a contiguous run of vertices, so a face is
    // the closed loop over its run. Where the faces cannot be told their nodes, none is
    // left out.
    let face_node = leave_out.and_then(|_| model.face_nodes());
    for (index, face) in model.faces.iter().enumerate() {
        if let (Some(leave_out), Some(nodes)) = (leave_out, &face_node)
            && nodes.get(index).is_some_and(|&node| leave_out(node))
        {
            continue;
        }
        let count = face.index_count as usize;
        if count < 2 {
            continue;
        }
        let first = face.first_index as usize;
        for corner in 0..count {
            give(first + corner, first + (corner + 1) % count);
        }
    }
}

/// [`for_each_edge`] as a list, two corners for each edge, with an edge that several
/// faces share listed **once**.
///
/// Import gives every face corners of its own, so a shared edge is walked once from
/// each side, by different corners. Listing both draws every line of a closed mesh
/// twice: twice the vertices and twice the blending, for a line whose translucent
/// colour then covers more than it says.
///
/// `drawn_alike` says of two corners of one source vertex whether the list's shader
/// puts them in the same place. An edge is left out only where it does so at both ends.
pub(super) fn shared_edge_list(
    model: &ModelData,
    leave_out: Option<&dyn Fn(u32) -> bool>,
    drawn_alike: impl Fn(u32, u32) -> bool,
) -> Vec<u32> {
    let mut listed = ListedEdges::new(model);
    for_each_edge(model, leave_out, |a, b| listed.add(a, b, &drawn_alike));
    listed.corners
}

/// The edges listed so far, found again by the source vertices they join.
///
/// Each source vertex heads a chain of the edges it is the lower-numbered end of, as
/// [`super::normal_lines`] chains its lines: nothing is hashed or sorted, the list
/// keeps the faces' order, and five million triangles take a fraction of a second.
struct ListedEdges<'a> {
    /// Which source vertex each corner is ([`logical_ids`]).
    logical: Cow<'a, [u32]>,
    /// Two corners for each edge.
    corners: Vec<u32>,
    /// Per source vertex, the newest edge on its chain, or [`END`].
    newest: Vec<u32>,
    /// Per listed edge, the one before it on its chain, or [`END`].
    older: Vec<u32>,
}

/// The end of a chain, and what [`logical_ids`] calls a corner no triangle uses.
const END: u32 = u32::MAX;

/// How far down a chain an edge is looked for. The faces round a vertex are few and are
/// mostly listed together, so a shared edge is near the top; the limit is for the hub of
/// a fan of thousands, whose whole chain walked for each of its faces would take
/// minutes. An edge missed past it is listed twice, which costs only its drawing.
const LOOKED_AT: usize = 32;

impl<'a> ListedEdges<'a> {
    fn new(model: &'a ModelData) -> Self {
        let logical = logical_ids(model);
        let sources = logical
            .iter()
            .filter(|&&id| id != END)
            .max()
            .map_or(0, |&last| last as usize + 1);
        Self {
            logical,
            // A closed triangle mesh has three edges for every two faces.
            corners: Vec::with_capacity(model.indices.len()),
            newest: vec![END; sources],
            older: Vec::with_capacity(model.indices.len() / 2),
        }
    }

    /// List the edge from corner `a` to corner `b`, unless one drawn in the same place
    /// already is.
    fn add(&mut self, a: u32, b: u32, drawn_alike: &impl Fn(u32, u32) -> bool) {
        let source = |corner: u32| self.logical[corner as usize];
        let (source_a, source_b) = (source(a), source(b));
        let entry = self.older.len() as u32;
        let low = source_a.min(source_b) as usize;
        if source_a == END || source_b == END {
            self.corners.extend([a, b]);
            self.older.push(END);
            return;
        }

        let mut at = self.newest[low];
        for _ in 0..LOOKED_AT {
            if at == END {
                break;
            }
            let first = self.corners[2 * at as usize];
            let second = self.corners[2 * at as usize + 1];
            let ends = (source(first), source(second));
            // The face across the edge walks it the other way.
            let across =
                ends == (source_b, source_a) && drawn_alike(b, first) && drawn_alike(a, second);
            let along =
                ends == (source_a, source_b) && drawn_alike(a, first) && drawn_alike(b, second);
            if across || along {
                return;
            }
            at = self.older[at as usize];
        }
        self.corners.extend([a, b]);
        self.older.push(self.newest[low]);
        self.newest[low] = entry;
    }
}

#[cfg(test)]
mod tests {
    use glam::{Vec2, Vec3, Vec4};
    use review_model::{TopologyFace, Vertex};

    use super::*;

    /// Triangles over the source vertices `faces` names, corner-split as import leaves
    /// them.
    fn mesh(faces: &[[u32; 3]]) -> ModelData {
        let logical: Vec<u32> = faces.iter().flatten().copied().collect();
        ModelData {
            vertices: logical
                .iter()
                .map(|&id| Vertex {
                    position: Vec3::new(id as f32, 0.0, 0.0),
                    normal: Vec3::Y,
                    uv: Vec2::ZERO,
                    tangent: Vec4::new(1.0, 0.0, 0.0, 1.0),
                    vertex_color: Vec4::ONE,
                })
                .collect(),
            indices: (0..logical.len() as u32).collect(),
            faces: (0..faces.len() as u32)
                .map(|face| TopologyFace {
                    first_index: face * 3,
                    index_count: 3,
                })
                .collect(),
            corner_to_logical: logical,
            ..Default::default()
        }
    }

    #[test]
    fn a_shared_edge_is_listed_once_whichever_way_it_is_walked() {
        // The two faces walk the edge 1-2 in opposite directions, as neighbours wound
        // alike do, and then in the same one.
        let opposite = mesh(&[[0, 1, 2], [2, 1, 3]]);
        assert_eq!(
            shared_edge_list(&opposite, None, |_, _| true),
            [0, 1, 1, 2, 2, 0, 4, 5, 5, 3]
        );
        let alike = mesh(&[[0, 1, 2], [1, 2, 3]]);
        assert_eq!(
            shared_edge_list(&alike, None, |_, _| true),
            [0, 1, 1, 2, 2, 0, 4, 5, 5, 3]
        );
    }

    #[test]
    fn an_edge_drawn_in_two_places_is_listed_for_each() {
        let model = mesh(&[[0, 1, 2], [2, 1, 3]]);
        // Corner 4 is the second face's own copy of vertex 1.
        let edges = shared_edge_list(&model, None, |a, b| a != 4 && b != 4);
        assert_eq!(edges.len(), 2 * 6);
    }

    /// A disc of thousands of triangles round one vertex is not looked through whole for
    /// each of them, and its spokes are still found.
    #[test]
    fn a_wide_fan_is_listed_once_and_quickly() {
        const SPOKES: u32 = 200_000;
        let faces: Vec<[u32; 3]> = (0..SPOKES)
            .map(|spoke| [0, spoke + 1, (spoke + 1) % SPOKES + 1])
            .collect();
        let edges = shared_edge_list(&mesh(&faces), None, |_, _| true);
        // The last face meets the first past the limit, so their one spoke may be there
        // twice.
        let listed = edges.len() as u32 / 2;
        assert!((2 * SPOKES..=2 * SPOKES + 1).contains(&listed), "{listed}");
    }

    /// A corner no triangle uses belongs to no source vertex, and its edge is still drawn.
    #[test]
    fn an_edge_of_unknown_corners_is_kept() {
        let mut model = mesh(&[[0, 1, 2], [2, 1, 3]]);
        model.corner_to_logical.clear();
        model.indices.truncate(3);
        assert_eq!(shared_edge_list(&model, None, |_, _| true).len(), 2 * 6);
    }
}
