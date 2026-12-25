//! An object's parts, each the right way out, for a Convex Hull, which puts one new
//! surface around all of them.
//!
//! The hull faces out whatever the original does. Which side of a thin wall one of
//! its faces was made from is told by which way the original faces there, and a part
//! turned inside out answers that backwards.

use std::borrow::Cow;
use std::collections::HashMap;

use glam::{DVec3, Vec3};
use review_model::UnionFind;

use crate::submesh::Submesh;
use crate::welded::Points;

/// One connected part of an object, measured for which way it faces.
struct Part {
    /// Where the volume is measured from: a corner of the part, so that what it
    /// holds is not lost in how far it stands from the origin.
    origin: DVec3,
    /// Six times the volume it holds, negative when it faces in.
    volume: f64,
    /// Twice the sum of its triangles' area vectors: what the volume changes by
    /// when it is measured from a unit further away.
    area: DVec3,
    min: DVec3,
    max: DVec3,
}

impl Part {
    fn at(origin: DVec3) -> Self {
        Self {
            origin,
            volume: 0.0,
            area: DVec3::ZERO,
            min: origin,
            max: origin,
        }
    }

    fn add(&mut self, corners: [DVec3; 3]) {
        let [a, b, c] = corners.map(|corner| corner - self.origin);
        self.volume += a.dot(b.cross(c));
        self.area += (b - a).cross(c - a);
        for corner in corners {
            self.min = self.min.min(corner);
            self.max = self.max.max(corner);
        }
    }

    /// Whether the part is a closed one turned inside out. A closed part holds the
    /// same measured from anywhere, so one that would hold a hundredth more or less
    /// from across its box is open, and is left as it is: the inside of a cup,
    /// modelled as a part of its own, faces in as it should.
    fn is_inside_out(&self) -> bool {
        let spread = self.area.abs().dot(self.max - self.min);
        self.volume < -100.0 * spread
    }
}

/// One object's `pieces`, with every closed part of it that is inside out turned
/// around. A part is what shared positions join, whichever pieces it lies in.
pub(crate) fn turned_outward<'a>(pieces: &[&'a Submesh]) -> Vec<Cow<'a, Submesh>> {
    let mut numbered = Points::default();
    let points: Vec<Vec<u32>> = pieces
        .iter()
        .map(|piece| numbered.numbers(piece.vertices.iter().map(|vertex| vertex.position)))
        .collect();
    let mut sets = UnionFind::new(numbered.len());
    for (piece, points) in pieces.iter().zip(&points) {
        for corners in piece.indices.as_chunks::<3>().0 {
            let [a, b, c] = corners.map(|corner| points[corner as usize]);
            sets.union(a, b);
            sets.union(a, c);
        }
    }
    let mut parts: HashMap<u32, Part> = HashMap::new();
    for (piece, points) in pieces.iter().zip(&points) {
        for corners in piece.indices.as_chunks::<3>().0 {
            let positions =
                corners.map(|corner| piece.vertices[corner as usize].position.as_dvec3());
            parts
                .entry(sets.find(points[corners[0] as usize]))
                .or_insert_with(|| Part::at(positions[0]))
                .add(positions);
        }
    }
    pieces
        .iter()
        .zip(&points)
        .map(|(&piece, points)| {
            let mut inside_out =
                |corners: &[u32; 3]| parts[&sets.find(points[corners[0] as usize])].is_inside_out();
            if piece.indices.as_chunks::<3>().0.iter().any(&mut inside_out) {
                Cow::Owned(turned(piece, inside_out))
            } else {
                Cow::Borrowed(piece)
            }
        })
        .collect()
}

/// `piece` with the triangles `inside_out` picks turned around, and with them the
/// normals that faced in along with them.
fn turned(piece: &Submesh, mut inside_out: impl FnMut(&[u32; 3]) -> bool) -> Submesh {
    let mut piece = piece.clone();
    let mut facing = vec![Vec3::ZERO; piece.vertices.len()];
    for corners in piece.indices.as_chunks_mut::<3>().0 {
        if inside_out(corners) {
            corners.swap(1, 2);
            let [a, b, c] = corners.map(|corner| piece.vertices[corner as usize].position);
            for &corner in &*corners {
                facing[corner as usize] += (b - a).cross(c - a);
            }
        }
    }
    for (vertex, facing) in piece.vertices.iter_mut().zip(facing) {
        if vertex.normal.dot(facing) < 0.0 {
            vertex.normal = -vertex.normal;
        }
    }
    piece
}

#[cfg(test)]
mod tests {
    use review_model::demo_cube_model;

    use super::*;
    use crate::submesh::partition;

    /// A closed part that faces in is turned around, its normals along with it. One
    /// that is open there is not: the inside of a cup faces in as it should.
    #[test]
    fn only_a_closed_part_is_turned() {
        let mut cube = partition(&demo_cube_model(), None).0.remove(0);
        for corners in cube.indices.as_chunks_mut::<3>().0 {
            corners.swap(1, 2);
        }
        for vertex in &mut cube.vertices {
            vertex.normal = -vertex.normal;
        }
        let mut open = cube.clone();
        // One of its six sides, two triangles to each.
        open.indices.truncate(10 * 3);

        let volume = |piece: &Submesh| -> f32 {
            let at = |corner: u32| piece.vertices[corner as usize].position;
            let triangles = piece.indices.as_chunks::<3>().0.iter();
            triangles
                .map(|&[a, b, c]| at(a).dot(at(b).cross(at(c))))
                .sum()
        };
        assert!(volume(&cube) < 0.0, "it faces in");
        let [turned] = &turned_outward(&[&cube])[..] else {
            panic!("a piece for a piece");
        };
        assert!(volume(turned) > 0.0);
        for (now, was) in turned.vertices.iter().zip(&cube.vertices) {
            assert_eq!(now.normal, -was.normal);
        }
        let [left] = &turned_outward(&[&open])[..] else {
            panic!("a piece for a piece");
        };
        assert_eq!(left.indices, open.indices);
    }
}
