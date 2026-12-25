//! How a simplified mesh relates to the mesh it was made from, vertex by vertex:
//! whether its vertices are the source's own or new positions, and whether its
//! normals are the source's normals at those points or something else.
//!
//! The image comparison says *that* two meshes shade differently; this says
//! what a tool did to get its result — which is how one reverse-engineers
//! another simplifier's choices from its output.

use std::collections::{HashMap, HashSet};

use glam::Vec3;
use review_batch::report::figure;
use review_model::Vertex;
use serde_json::{Value, json};

use crate::keys::snapshot as k;
use crate::subjects::Subject;

/// How one subject's corners relate to another's: distances as shares of the other's
/// size, angles in degrees.
pub struct Relation {
    /// The percentage of corners on a position the other has too.
    on_a_position: f32,
    /// There: its normal against the nearest of the other's.
    kept_normal: Option<Spread>,
    /// Elsewhere: how far the nearest vertex is, and its normal against that one's.
    moved_distance: Option<Spread>,
    moved_normal: Option<Spread>,
    /// Every corner's normal against the one its own faces would give it, which is near
    /// nothing for normals that were worked out again.
    own_faces: Option<Spread>,
}

/// How `subject`'s visible vertices relate to `reference`'s, or `None` when one of the
/// two shows nothing.
pub fn relate(reference: &Subject, subject: &Subject) -> Option<Relation> {
    let source = visible_vertices(reference);
    let target = visible_vertices(subject);
    if source.is_empty() || target.is_empty() {
        return None;
    }
    let extent = reference
        .bounds()
        .map_or(1.0, |bounds| bounds.size().length().max(1e-6));

    // Every normal the reference carries at each exact position.
    let mut by_position: HashMap<[u32; 3], Vec<Vec3>> = HashMap::new();
    for vertex in &source {
        by_position
            .entry(key(vertex.position))
            .or_default()
            .push(vertex.normal);
    }
    let grid = Grid::new(&source, extent * 0.01);

    let mut kept_normal = Vec::new();
    let mut moved_distance = Vec::new();
    let mut moved_normal = Vec::new();
    let mut seen = HashSet::new();
    for vertex in &target {
        // One sample per distinct (position, normal) corner pair.
        if !seen.insert((key(vertex.position), key(vertex.normal))) {
            continue;
        }
        if let Some(normals) = by_position.get(&key(vertex.position)) {
            kept_normal.push(min_angle(vertex.normal, normals));
        } else if let Some((distance, nearest)) = grid.nearest(vertex.position, &source) {
            moved_distance.push(distance / extent);
            moved_normal.push(angle(vertex.normal, nearest.normal));
        }
    }
    Some(Relation {
        on_a_position: 100.0 * kept_normal.len() as f32 / seen.len() as f32,
        kept_normal: Spread::of(kept_normal),
        moved_distance: Spread::of(moved_distance),
        moved_normal: Spread::of(moved_normal),
        own_faces: Spread::of(recomputed_normal_angles(subject)),
    })
}

impl Relation {
    /// As the report has it.
    pub fn json(&self) -> Value {
        let spread = |spread: &Option<Spread>| spread.as_ref().map_or(Value::Null, Spread::json);
        json!({
            "on_a_position_percent": figure(self.on_a_position),
            "kept_normal_degrees": spread(&self.kept_normal),
            "moved_distance": spread(&self.moved_distance),
            "moved_normal_degrees": spread(&self.moved_normal),
            "own_faces_degrees": spread(&self.own_faces),
        })
    }

    /// In a few lines: subject `number` against the one called `reference`.
    pub fn lines(&self, number: usize, reference: &str) -> Vec<String> {
        let shared = k::InspectShared {
            number: number.to_string(),
            reference: reference.to_owned(),
            shared: format!("{:.1}", self.on_a_position),
        };
        let spreads = [
            (
                &self.kept_normal,
                k::inspect_kept_normal as fn(String) -> String,
            ),
            (&self.moved_distance, k::inspect_moved_distance),
            (&self.moved_normal, k::inspect_moved_normal),
            (&self.own_faces, k::inspect_own_faces),
        ];
        let spreads = spreads
            .into_iter()
            .filter_map(|(spread, line)| Some(line(spread.as_ref()?.text())));
        [shared.text()].into_iter().chain(spreads).collect()
    }
}

/// How a figure is spread over the corners it was measured on.
struct Spread {
    count: usize,
    mean: f32,
    /// The figure half of them, nine tenths, and ninety-nine hundredths are within.
    median: f32,
    p90: f32,
    p99: f32,
    max: f32,
}

impl Spread {
    fn of(mut values: Vec<f32>) -> Option<Self> {
        values.sort_by(f32::total_cmp);
        let count = values.len();
        let at = |q: f32| Some(values[(count.checked_sub(1)? as f32 * q) as usize]);
        Some(Self {
            median: at(0.5)?,
            p90: at(0.9)?,
            p99: at(0.99)?,
            max: at(1.0)?,
            mean: values.iter().sum::<f32>() / count as f32,
            count,
        })
    }

    fn json(&self) -> Value {
        json!({
            "count": self.count,
            "mean": figure(self.mean),
            "median": figure(self.median),
            "p90": figure(self.p90),
            "p99": figure(self.p99),
            "max": figure(self.max),
        })
    }

    fn text(&self) -> String {
        k::Spread {
            mean: format!("{:.4}", self.mean),
            median: format!("{:.4}", self.median),
            p90: format!("{:.4}", self.p90),
            max: format!("{:.4}", self.max),
        }
        .text()
    }
}

/// The vertices of every visible triangle, one per corner.
fn visible_vertices(subject: &Subject) -> Vec<Vertex> {
    let model = &subject.model;
    let tagged = model.triangles.node.len() * 3 == model.indices.len();
    model
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .enumerate()
        .filter(|(triangle, _)| {
            !tagged
                || subject
                    .hidden
                    .binary_search(&model.triangles.node[*triangle])
                    .is_err()
        })
        .flat_map(|(_, corners)| corners.iter().map(|&index| model.vertices[index as usize]))
        .collect()
}

/// For every visible corner, the angle between its normal and the
/// area-weighted average of the face normals at its position — what a plain
/// smooth "recalculate normals" would have given it.
fn recomputed_normal_angles(subject: &Subject) -> Vec<f32> {
    let corners = visible_vertices(subject);
    let mut sums: HashMap<[u32; 3], Vec3> = HashMap::new();
    for triangle in corners.as_chunks::<3>().0.iter() {
        let face = (triangle[1].position - triangle[0].position)
            .cross(triangle[2].position - triangle[0].position);
        for corner in triangle {
            *sums.entry(key(corner.position)).or_default() += face;
        }
    }
    corners
        .iter()
        .map(|corner| angle(corner.normal, sums[&key(corner.position)]))
        .collect()
}

fn key(v: Vec3) -> [u32; 3] {
    let canonical = |x: f32| {
        if x == 0.0 {
            0.0f32.to_bits()
        } else {
            x.to_bits()
        }
    };
    [canonical(v.x), canonical(v.y), canonical(v.z)]
}

fn angle(a: Vec3, b: Vec3) -> f32 {
    a.normalize_or_zero()
        .dot(b.normalize_or_zero())
        .clamp(-1.0, 1.0)
        .acos()
        .to_degrees()
}

fn min_angle(normal: Vec3, candidates: &[Vec3]) -> f32 {
    candidates
        .iter()
        .map(|&candidate| angle(normal, candidate))
        .fold(f32::INFINITY, f32::min)
}

/// A uniform grid over the reference's vertices, for nearest-vertex queries.
struct Grid {
    cell: f32,
    cells: HashMap<[i32; 3], Vec<u32>>,
}

impl Grid {
    fn new(vertices: &[Vertex], cell: f32) -> Self {
        let mut cells: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
        for (index, vertex) in vertices.iter().enumerate() {
            cells
                .entry(Self::cell_of(vertex.position, cell))
                .or_default()
                .push(index as u32);
        }
        Self { cell, cells }
    }

    fn cell_of(position: Vec3, cell: f32) -> [i32; 3] {
        let c = (position / cell).floor();
        [c.x as i32, c.y as i32, c.z as i32]
    }

    /// The nearest vertex within a few cells, with its distance.
    fn nearest<'a>(&self, position: Vec3, vertices: &'a [Vertex]) -> Option<(f32, &'a Vertex)> {
        let center = Self::cell_of(position, self.cell);
        let mut best: Option<(f32, &Vertex)> = None;
        for radius in 0..=3i32 {
            for dx in -radius..=radius {
                for dy in -radius..=radius {
                    for dz in -radius..=radius {
                        if dx.abs().max(dy.abs()).max(dz.abs()) != radius {
                            continue;
                        }
                        let Some(list) =
                            self.cells
                                .get(&[center[0] + dx, center[1] + dy, center[2] + dz])
                        else {
                            continue;
                        };
                        for &index in list {
                            let vertex = &vertices[index as usize];
                            let distance = vertex.position.distance(position);
                            if best.is_none_or(|(d, _)| distance < d) {
                                best = Some((distance, vertex));
                            }
                        }
                    }
                }
            }
            if best.is_some_and(|(d, _)| d <= radius as f32 * self.cell) {
                break;
            }
        }
        best
    }
}
