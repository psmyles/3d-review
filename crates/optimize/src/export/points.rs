//! Which vertices of a level are one point of its surface.
//!
//! The optimizer works on what a graphics card draws, which has a vertex for
//! every combination of position, normal, UV and colour: 24 for a cube. A file
//! that is opened to be worked on has a point per corner of the cube, and keeps
//! the normals, UVs and colours with the faces around it. Written one point per
//! vertex, every hard edge and every UV seam comes back as a tear in the
//! surface.

use std::collections::{HashMap, HashSet};

use review_model::ModelData;
use review_model::topology::{EdgeUse, edge_uses, group_edge_uses, welded_logical_ids};

use crate::process::LevelCarry;
use crate::remesh::union_find::UnionFind;

/// For each vertex of `level`, the first vertex of the same point.
///
/// An FBX says which corners are one point, so vertices that come from one point
/// of the file still are one and two points of the file stay two, also where they
/// are at the same place: an artist leaves parts of a surface unwelded for a
/// reason.
///
/// The vertices of a glTF, and those an operation has made, have only their
/// places. There the surface goes on across an edge that two faces have, and the
/// vertices at its ends are the same two points. Welding by place alone would also
/// join a two-sided card's back to its front, and a modelling program throws one
/// of two faces on the same points away.
pub(crate) fn surface_points(
    level: &ModelData,
    carry: &LevelCarry,
    source: &ModelData,
) -> Vec<u32> {
    let places = welded_logical_ids(level);
    let file_point = |vertex: usize| -> Option<u32> {
        let corner = *carry.source_corner.get(vertex)?;
        source.corner_to_logical.get(corner as usize).copied()
    };

    let mut points = UnionFind::new(level.vertices.len());
    // A level with rebuilt polygons is laid out one vertex per face corner.
    let mut first_corner: HashMap<u32, u32> = HashMap::new();
    let mut first_copy: HashMap<(u32, u32), u32> = HashMap::new();
    for (vertex, &place) in places.iter().enumerate() {
        let index = vertex as u32;
        if let Some(&indexed) = carry.control_point.get(vertex) {
            points.union(index, *first_corner.entry(indexed).or_insert(index));
        }
        if let Some(point) = file_point(vertex) {
            points.union(index, *first_copy.entry((point, place)).or_insert(index));
        }
    }

    let nodes = &level.triangles.node;
    let mut unnumbered: HashSet<u32> = HashSet::new();
    for (triangle, corners) in level.indices.as_chunks::<3>().0.iter().enumerate() {
        let numbered = |&corner: &u32| file_point(corner as usize).is_some();
        if source.gltf.is_some() || !corners.iter().all(numbered) {
            unnumbered.insert(nodes.get(triangle).copied().unwrap_or(u32::MAX));
        }
    }
    let mut edges = edge_uses(level, &places, |node| !unnumbered.contains(&node));
    for uses in group_edge_uses(&mut edges) {
        let [a, b] = uses else { continue };
        if back_to_back(level, &places, a, b) {
            continue;
        }
        for (one, other) in [(a.low, b.low), (a.high, b.high)] {
            if move_alike(level, one, other) {
                points.union(one, other);
            }
        }
    }
    (0..level.vertices.len() as u32)
        .map(|vertex| points.find(vertex))
        .collect()
}

/// Whether the two faces that meet at an edge cover the same places.
fn back_to_back(level: &ModelData, places: &[u32], a: &EdgeUse, b: &EdgeUse) -> bool {
    let corners = |face: u32| -> Vec<u32> {
        let face = face as usize;
        match level.faces.get(face) {
            Some(polygon) => {
                let first = polygon.first_index as usize;
                places[first..first + polygon.index_count as usize].to_vec()
            }
            None => level.indices[face * 3..face * 3 + 3]
                .iter()
                .map(|&corner| places[corner as usize])
                .collect(),
        }
    };
    let (a, b) = (corners(a.face), corners(b.face));
    a.len() == b.len() && a.iter().all(|place| b.contains(place))
}

/// Whether two vertices follow the same bones and shapes.
fn move_alike(level: &ModelData, a: u32, b: u32) -> bool {
    let row = |vertex: u32| level.corner_to_logical.get(vertex as usize).copied();
    let (Some(a), Some(b)) = (row(a), row(b)) else {
        return true;
    };
    let (a, b) = (a as usize, b as usize);
    let skinned_alike = level.skin.as_ref().is_none_or(|skin| {
        let (a, b) = (skin.influence_range(a), skin.influence_range(b));
        skin.influence_cluster[a.clone()] == skin.influence_cluster[b.clone()]
            && skin.weights[a] == skin.weights[b]
    });
    let shaped_alike = level.morph.as_ref().is_none_or(|morph| {
        let (a, b) = (morph.entry_range(a), morph.entry_range(b));
        morph.shape[a.clone()] == morph.shape[b.clone()]
            && morph.position[a.clone()] == morph.position[b.clone()]
            && morph.normal[a] == morph.normal[b]
    });
    skinned_alike && shaped_alike
}

#[cfg(test)]
mod tests {
    use glam::Vec3;
    use review_model::{MorphData, SkinData, Vertex};

    use super::*;

    /// Two triangles side by side, each with vertices of its own: 1 and 3 are at
    /// one place, 2 and 5 at another.
    fn strip() -> ModelData {
        let places = [
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec3::X,
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::Y,
        ];
        ModelData {
            vertices: places
                .map(|position| Vertex {
                    position,
                    ..Vertex::default()
                })
                .to_vec(),
            indices: (0..6).collect(),
            corner_to_logical: (0..6).collect(),
            ..ModelData::default()
        }
    }

    fn points(level: &ModelData) -> Vec<u32> {
        surface_points(level, &LevelCarry::default(), &ModelData::default())
    }

    #[test]
    fn a_surface_goes_on_across_an_edge_two_faces_have() {
        assert_eq!(points(&strip()), [0, 1, 2, 1, 4, 2]);

        // A third face on the edge leaves it open which two belong together.
        let mut fan = strip();
        fan.vertices.extend_from_within(3..6);
        fan.vertices[7].position = Vec3::Z;
        fan.indices.extend(6..9);
        assert_eq!(points(&fan), [0, 1, 2, 3, 4, 5, 6, 7, 8]);
    }

    /// What an operation carries along with a vertex is worth more than its
    /// neighbours: two triangles that only touch, at a vertex or at a point of the
    /// file, are joined there. A point of the file is not joined to itself where an
    /// operation has moved the two apart.
    #[test]
    fn a_shared_vertex_or_point_of_the_file_is_one_point() {
        let mut touching = strip();
        touching.vertices[5].position = Vec3::Z;
        assert_eq!(points(&touching), [0, 1, 2, 3, 4, 5]);

        let carry = LevelCarry {
            control_point: vec![0, 1, 2, 1, 3, 4],
            ..LevelCarry::default()
        };
        let joined = surface_points(&touching, &carry, &ModelData::default());
        assert_eq!(joined, [0, 1, 2, 1, 4, 5]);

        let source = ModelData {
            corner_to_logical: vec![0, 1, 2, 1, 3, 0],
            ..ModelData::default()
        };
        let carry = LevelCarry {
            source_corner: (0..6).collect(),
            ..LevelCarry::default()
        };
        let joined = surface_points(&touching, &carry, &source);
        assert_eq!(joined, [0, 1, 2, 1, 4, 5]);
    }

    /// One point has one row of weights and one of offsets, so vertices that move
    /// apart are not one.
    #[test]
    fn vertices_that_move_apart_are_two_points() {
        let mut skinned = strip();
        skinned.skin = Some(SkinData {
            offsets: (0..=6).collect(),
            bones: vec![0; 6],
            weights: vec![1.0, 1.0, 1.0, 0.5, 1.0, 1.0],
            influence_cluster: vec![0; 6],
            ..SkinData::default()
        });
        assert_eq!(points(&skinned), [0, 1, 2, 3, 4, 2]);

        let mut shaped = strip();
        shaped.morph = Some(MorphData {
            offsets: vec![0, 0, 0, 0, 0, 0, 1],
            shape: vec![0],
            position: vec![Vec3::Z],
            normal: vec![Vec3::ZERO],
            ..MorphData::default()
        });
        assert_eq!(points(&shaped), [0, 1, 2, 1, 4, 5]);
    }
}
