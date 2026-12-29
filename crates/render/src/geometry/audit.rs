//! The Aud workspace's offender lines and dots, built from an [`AuditOverlay`].
//!
//! Every vertex copies the deform lane of the corner it stands on (or, for a
//! point with no corner, the lane of the node it belongs to), so the overlay
//! bends with a skinned or animated mesh exactly as the wireframe does. A dot is
//! a zero-length line: the line program draws one end-on as a square of the
//! draw's width, so a wider draw is all a dot needs.

use review_model::ModelData;

use super::deform::{corner_deform, node_deform};
use super::vertex::{push_line, push_line_deformed};
use crate::AuditOverlay;
use crate::scene::VertexList;

/// The overlay's edges and its dots, each as a line list in which every colour's
/// alpha is scaled by `alpha` — 1 for the solid pass, the overlay's hidden alpha
/// for the faint always-on-top one.
pub(crate) fn audit_lines(
    model: &ModelData,
    lanes: &[[u32; 4]],
    overlay: &AuditOverlay<'_>,
    alpha: f32,
) -> (VertexList, VertexList) {
    let position = |corner: u32| {
        model
            .vertices
            .get(corner as usize)
            .map(|vertex| vertex.position.to_array())
    };
    let mut edges = VertexList::default();
    let mut dots = VertexList::default();
    for severity in 0..3 {
        let [r, g, b, _] = overlay.colors[severity];
        let color = [r, g, b, alpha];
        for &[a, b] in overlay.edges[severity] {
            if let (Some(start), Some(end)) = (position(a), position(b)) {
                push_line_deformed(
                    &mut edges,
                    start,
                    end,
                    color,
                    corner_deform(lanes, a as usize),
                    corner_deform(lanes, b as usize),
                );
            }
        }
        for &corner in overlay.corner_dots[severity] {
            if let Some(point) = position(corner) {
                push_line(
                    &mut dots,
                    point,
                    point,
                    color,
                    corner_deform(lanes, corner as usize),
                );
            }
        }
        for &(point, node) in overlay.point_dots[severity] {
            // A model that never deforms has no palette for a node lane to read.
            let lane = if lanes.is_empty() {
                super::deform::NO_DEFORM
            } else {
                node_deform(node as usize)
            };
            push_line(&mut dots, point, point, color, lane);
        }
    }
    (edges, dots)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::color_bytes;

    /// Every audit mark deforms with what it marks: an edge's and a corner
    /// dot's lanes are their corners' own, a point dot follows its node, and a
    /// model that never deforms gets no lanes at all.
    #[test]
    fn marks_carry_the_lanes_of_what_they_mark() {
        let model = review_model::demo_cube_model();
        let lanes: Vec<[u32; 4]> = (0..model.vertices.len() as u32)
            .map(|corner| [corner, 1, 0, 0])
            .collect();
        let overlay = AuditOverlay {
            revision: 1,
            fills: [&[], &[], &[]],
            edges: [&[], &[[2, 5]], &[]],
            corner_dots: [&[7], &[], &[]],
            point_dots: [&[], &[], &[([1.0, 2.0, 3.0], 4)]],
            colors: [[0.1, 0.2, 0.3, 0.9]; 3],
            hidden_alpha: 0.3,
        };
        let (edges, dots) = audit_lines(&model, &lanes, &overlay, 0.3);
        assert_eq!(edges.len(), 2);
        assert_eq!([edges.lane(0), edges.lane(1)], [lanes[2], lanes[5]]);
        assert_eq!(dots.len(), 4, "a dot is a zero-length line");
        assert_eq!(dots.lane(0), lanes[7]);
        assert_eq!(dots.lane(2), super::super::deform::node_deform(4));
        assert_eq!(dots[2].position, [1.0, 2.0, 3.0]);
        assert!(
            edges
                .iter()
                .chain(dots.iter())
                .all(|vertex| vertex.color == color_bytes([0.1, 0.2, 0.3, 0.3])),
            "the pass's alpha replaces the fill opacity"
        );

        let (_, rigid_dots) = audit_lines(&model, &[], &overlay, 1.0);
        assert_eq!(rigid_dots.lane(2), super::super::deform::NO_DEFORM);
    }
}
