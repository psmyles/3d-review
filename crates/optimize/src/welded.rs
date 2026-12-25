//! Which vertices are one point, and which faces meet along one edge.
//!
//! Import gives every face corner a vertex of its own, and a material border or a
//! UV seam keeps the vertices either side of it apart, so an operation that has to
//! follow the surface asks by position ([`review_model::topology::position_key`]).
//! [`Points`] numbers the positions and [`EdgeFaces`] files the faces under the
//! pairs of numbers they join.

use std::collections::HashMap;

use glam::Vec3;
use review_model::topology::position_key;

/// The distinct positions seen so far, each numbered as it first comes up.
#[derive(Default)]
pub(crate) struct Points(HashMap<[u32; 3], u32>);

impl Points {
    /// The number of the point at `position`.
    pub(crate) fn number(&mut self, position: Vec3) -> u32 {
        let next = self.0.len() as u32;
        *self.0.entry(position_key(position)).or_insert(next)
    }

    /// The numbers of the points at `positions`, in their order.
    pub(crate) fn numbers(&mut self, positions: impl IntoIterator<Item = Vec3>) -> Vec<u32> {
        positions
            .into_iter()
            .map(|position| self.number(position))
            .collect()
    }

    /// How many points there are.
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }
}

/// A triangle's three edges, each as the points it joins, in the order it walks
/// them.
pub(crate) fn sides([a, b, c]: [u32; 3]) -> [(u32, u32); 3] {
    [(a, b), (b, c), (c, a)]
}

/// The faces along each edge of a surface.
///
/// Only ever looked up, never walked: a map's own order is not the same twice, so
/// a caller goes through its faces' [`sides`] instead.
pub(crate) struct EdgeFaces(HashMap<(u32, u32), Vec<u32>>);

impl EdgeFaces {
    /// Every edge of `faces`, each given by the points at its corners.
    pub(crate) fn of(faces: impl IntoIterator<Item = [u32; 3]>) -> Self {
        let mut edges: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
        for (face, points) in faces.into_iter().enumerate() {
            for (a, b) in sides(points) {
                edges
                    .entry((a.min(b), a.max(b)))
                    .or_default()
                    .push(face as u32);
            }
        }
        Self(edges)
    }

    /// The faces along the edge from `a` to `b`, whichever way each walks it, in
    /// order. A face whose own corners are both at `a` is along the edge from
    /// there to itself.
    pub(crate) fn along(&self, a: u32, b: u32) -> &[u32] {
        self.0.get(&(a.min(b), a.max(b))).map_or(&[], Vec::as_slice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_keeps_the_number_it_was_first_seen_under() {
        let mut points = Points::default();
        let first = points.numbers([Vec3::X, Vec3::Y, Vec3::X]);
        assert_eq!(first, [0, 1, 0]);
        // The next piece of the same object meets the first one at Y.
        let second = points.numbers([Vec3::Z, Vec3::Y]);
        assert_eq!(second, [2, 1]);
        assert_eq!(points.len(), 3);
    }

    #[test]
    fn an_edge_lists_the_faces_on_both_sides_of_it() {
        // Two triangles on the edge 1-2, walking it opposite ways.
        let edges = EdgeFaces::of([[0, 1, 2], [2, 1, 3]]);
        assert_eq!(edges.along(1, 2), [0, 1]);
        assert_eq!(edges.along(2, 1), [0, 1]);
        assert_eq!(edges.along(3, 2), [1]);
        assert!(edges.along(0, 3).is_empty());
    }
}
