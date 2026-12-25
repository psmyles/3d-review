//! Geometry and topology: broken points, degenerate and inverted faces,
//! non-manifold and hard edges, stray and duplicate vertices, n-gons, missing
//! shading data, budgets.

use std::collections::{HashMap, HashSet};

use glam::Vec3;
use review_model::ModelData;
use review_model::topology::{EdgeUse, edge_uses_of_faces, group_edge_uses};

use super::{Outcome, count_param, largest, offenders_from_flags, vertex_offenders};
use crate::context::{Authored, Context};
use crate::finding::{ElementSet, Measured, Offender, RangeSet, Skip, Threshold};
use crate::profile::RuleConfig;

/// A triangle is degenerate when its area is this small against its longest
/// edge squared — near-collinear or collapsed, invisible as a surface.
const DEGENERATE_RATIO: f32 = 1.0e-7;

/// How firmly a corner normal must oppose its face's winding to count toward
/// an inverted face (the cosine of the angle past perpendicular).
const INVERTED_COS: f32 = 0.2;

/// Two corner normals whose cosine is below this (a little under a degree
/// apart) make an edge hard.
const HARD_EDGE_COS: f32 = 0.9999;

/// The render corners of polygon `face` (or triangle, for a model without face
/// topology).
fn face_corners(ctx: &Context<'_>, face: u32) -> Vec<u32> {
    let model = ctx.model;
    if model.faces.is_empty() {
        return model
            .indices
            .get(face as usize * 3..face as usize * 3 + 3)
            .map(<[u32]>::to_vec)
            .unwrap_or_default();
    }
    model
        .faces
        .get(face as usize)
        .map_or_else(Vec::new, |polygon| {
            (polygon.first_index..polygon.first_index + polygon.index_count).collect()
        })
}

/// The triangles of `node` whose polygon `flagged` accepts, as a range set.
fn triangles_of_faces(ctx: &Context<'_>, node: usize, flagged: impl Fn(u32) -> bool) -> RangeSet {
    let to_face = &ctx.model.triangles.to_face;
    let by_triangle = ctx.model.faces.is_empty() || to_face.is_empty();
    RangeSet::from_sorted(
        ctx.node_triangles()[node]
            .iter()
            .copied()
            .filter(|&triangle| {
                let face = if by_triangle {
                    triangle
                } else {
                    to_face[triangle as usize]
                };
                flagged(face)
            }),
    )
}

/// Points whose position is not a number, or is infinite. Import keeps them,
/// since which point is broken is what the artist needs to know, and nothing else
/// here judges a distance or an area that one of them is part of.
pub(super) fn invalid_positions(ctx: &Context<'_>) -> Outcome {
    let corners = ctx.source_corner();
    let offenders = vertex_offenders(ctx, |vertex| {
        ctx.model
            .vertices
            .get(corners[vertex] as usize)
            .is_some_and(|vertex| !vertex.position.is_finite())
    });
    Outcome::judged(offenders, Threshold::None)
}

pub(super) fn degenerate_triangles(ctx: &Context<'_>) -> Outcome {
    let Some(per_node) = ctx.par_nodes(|node| {
        RangeSet::from_sorted(
            ctx.node_triangles()[node]
                .iter()
                .copied()
                .filter(|&triangle| {
                    review_model::measure::triangle_corners(ctx.model, triangle as usize)
                        // One with a broken point is that check's to report.
                        .filter(|corners| corners.iter().all(|corner| corner.is_finite()))
                        .is_some_and(|[a, b, c]| {
                            let longest = (b - a)
                                .length_squared()
                                .max((c - b).length_squared())
                                .max((a - c).length_squared());
                            let doubled_area = (b - a).cross(c - a).length();
                            longest == 0.0 || doubled_area <= DEGENERATE_RATIO * longest
                        })
                }),
        )
    }) else {
        return Outcome::skip(Skip::Cancelled);
    };
    let offenders = per_node
        .into_iter()
        .enumerate()
        .filter(|(_, set)| !set.is_empty())
        .map(|(node, set)| Offender::elements(Some(node), ElementSet::Triangles(set)))
        .collect();
    Outcome::judged(offenders, Threshold::None)
}

/// Per node, the edges used by more than two faces, as `wire` corner pairs.
///
/// A glTF file cannot say whether faces that meet at one place are joined there
/// or only touch ([`review_model::topology::logical_ids`]), so an edge its faces
/// could share out in pairs, one walking it each way, is given the benefit of the
/// doubt: that is what two closed shells side by side look like, and both sides of
/// a leaf. A fin leaves a face over.
pub(super) fn non_manifold_edges(ctx: &Context<'_>) -> Outcome {
    let logical = ctx.logical();
    let pairs_up =
        |group: &[EdgeUse]| 2 * group.iter().filter(|edge| edge.forward).count() == group.len();
    let Some(per_node) = ctx.par_nodes(|node| {
        let mut edges = edge_uses_of_faces(ctx.model, logical, &ctx.node_faces()[node]);
        group_edge_uses(&mut edges)
            .filter(|group| group.len() > 2 && !(ctx.model.gltf.is_some() && pairs_up(group)))
            .map(|group| [group[0].low, group[0].high])
            .collect::<Vec<_>>()
    }) else {
        return Outcome::skip(Skip::Cancelled);
    };
    let offenders = per_node
        .into_iter()
        .enumerate()
        .filter(|(_, edges)| !edges.is_empty())
        .map(|(node, edges)| Offender::elements(Some(node), ElementSet::Edges(edges)))
        .collect();
    Outcome::judged(offenders, Threshold::None)
}

pub(super) fn isolated_vertices(ctx: &Context<'_>) -> Outcome {
    if let Some(gltf) = ctx.model.gltf.as_deref() {
        return Outcome::judged(
            unused_gltf_vertices(ctx, &gltf.vertices.positions),
            Threshold::None,
        );
    }
    let Some(meshes) = ctx.meshes() else {
        return Outcome::skip(Skip::SourcePropertiesUnavailable);
    };
    let offenders = meshes
        .filter(|mesh| !mesh.unused_vertices.is_empty())
        .map(|mesh| {
            Offender::elements(
                Some(mesh.node as usize),
                ElementSet::Points(
                    mesh.unused_vertices
                        .iter()
                        .map(|(logical, position)| (position.to_array(), *logical))
                        .collect(),
                ),
            )
        })
        .collect();
    Outcome::judged(offenders, Threshold::None)
}

/// The glTF vertices no triangle uses. `positions` are in their node's own space.
fn unused_gltf_vertices(ctx: &Context<'_>, positions: &[Vec3]) -> Vec<Offender> {
    let corners = ctx.source_corner();
    let mut end = 0;
    ctx.model
        .nodes
        .iter()
        .enumerate()
        .filter_map(|(index, node)| {
            // Each node's vertices follow the last one's.
            let first = end;
            end += node.source_vertex_count;
            let unused: Vec<([f32; 3], u32)> = (first..end)
                .filter(|&vertex| corners.get(vertex) == Some(&u32::MAX))
                .filter_map(|vertex| {
                    let world = node.transform.transform_point3(*positions.get(vertex)?);
                    Some((world.to_array(), vertex as u32))
                })
                .collect();
            (!unused.is_empty())
                .then(|| Offender::elements(Some(index), ElementSet::Points(unused)))
        })
        .collect()
}

/// Distinct vertices of one object closer than the tolerance — points that should
/// have been welded.
pub(super) fn duplicate_vertices(ctx: &Context<'_>, config: &RuleConfig) -> Outcome {
    let tolerance = config.number("tolerance").unwrap_or(0.0).max(0.0) as f32;
    let model = ctx.model;
    let source = ctx.source_vertex();
    let representative = ctx.source_corner();
    let Some(per_node) = ctx.par_nodes(|node| {
        // The file's vertices this object uses, one representative corner each.
        let mut seen = HashSet::new();
        let mut points: Vec<(u32, Vec3)> = Vec::new();
        for &triangle in &ctx.node_triangles()[node] {
            for &corner in &model.indices[triangle as usize * 3..triangle as usize * 3 + 3] {
                let Some(&id) = source.get(corner as usize) else {
                    continue;
                };
                if id != u32::MAX && seen.insert(id) {
                    let corner = representative.get(id as usize).copied().unwrap_or(corner);
                    // A broken point is near nothing, and a mesh full of them would
                    // put them all in one cell to be compared with each other.
                    if let Some(vertex) = model.vertices.get(corner as usize)
                        && vertex.position.is_finite()
                    {
                        points.push((corner, vertex.position));
                    }
                }
            }
        }
        // A glTF vertex is split wherever any attribute changes — that is how
        // the format stores a hard edge or a UV seam, there being no shared
        // control points — so only points that also agree on every attribute
        // are ones that should have been welded.
        if model.gltf.is_none() {
            return flag_close_points(&points, tolerance);
        }
        let mut groups: std::collections::BTreeMap<Vec<u32>, Vec<(u32, Vec3)>> =
            std::collections::BTreeMap::new();
        for &(corner, position) in &points {
            groups
                .entry(attribute_key(model, corner as usize))
                .or_default()
                .push((corner, position));
        }
        let mut flagged: Vec<u32> = groups
            .values()
            .flat_map(|group| flag_close_points(group, tolerance))
            .collect();
        flagged.sort_unstable();
        flagged
    }) else {
        return Outcome::skip(Skip::Cancelled);
    };
    let offenders = per_node
        .into_iter()
        .enumerate()
        .filter(|(_, corners)| !corners.is_empty())
        .map(|(node, corners)| Offender::elements(Some(node), ElementSet::Vertices(corners)))
        .collect();
    Outcome::judged(
        offenders,
        Threshold::Max(Measured::Meters(f64::from(tolerance))),
    )
}

/// Everything about a corner but its position, as bits: what two glTF vertices
/// must share to be the same vertex.
fn attribute_key(model: &ModelData, corner: usize) -> Vec<u32> {
    let mut key = Vec::new();
    if let Some(vertex) = model.vertices.get(corner) {
        key.extend(vertex.normal.to_array().map(f32::to_bits));
        key.extend(vertex.uv.to_array().map(f32::to_bits));
        key.extend(vertex.vertex_color.to_array().map(f32::to_bits));
    }
    for channel in &model.uv_channels {
        if let Some(uv) = channel.get(corner) {
            key.extend(uv.to_array().map(f32::to_bits));
        }
    }
    for attribute in &model.custom_attributes {
        if attribute.vertex_count() == model.vertices.len() {
            key.extend_from_slice(attribute.value(corner));
        }
    }
    key
}

/// The corners of every point within `tolerance` of another, via a uniform
/// grid with cells one tolerance wide (exact matches when the tolerance is 0).
fn flag_close_points(points: &[(u32, Vec3)], tolerance: f32) -> Vec<u32> {
    let cell = tolerance.max(1.0e-9);
    // A cell too far out to number is the last one there is, whose points are still
    // told apart by their distance below.
    let key = |p: Vec3| {
        let q = (p / cell).floor();
        (q.x as i64, q.y as i64, q.z as i64)
    };
    let mut grid: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::new();
    for (index, &(_, position)) in points.iter().enumerate() {
        grid.entry(key(position)).or_default().push(index);
    }
    let limit = tolerance * tolerance;
    let mut flagged = vec![false; points.len()];
    for (index, &(_, position)) in points.iter().enumerate() {
        let (x, y, z) = key(position);
        'search: for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let near = (
                        x.saturating_add(dx),
                        y.saturating_add(dy),
                        z.saturating_add(dz),
                    );
                    let Some(bucket) = grid.get(&near) else {
                        continue;
                    };
                    for &other in bucket {
                        if other != index && points[other].1.distance_squared(position) <= limit {
                            flagged[index] = true;
                            break 'search;
                        }
                    }
                }
            }
        }
    }
    let mut corners: Vec<u32> = points
        .iter()
        .zip(flagged)
        .filter(|(_, flagged)| *flagged)
        .map(|((corner, _), _)| *corner)
        .collect();
    corners.sort_unstable();
    corners
}

pub(super) fn ngons(ctx: &Context<'_>) -> Outcome {
    let model = ctx.model;
    if model.faces.is_empty() {
        // A mesh without polygons is triangles only.
        return Outcome::judged(Vec::new(), Threshold::None);
    }
    let offenders = (0..model.nodes.len())
        .filter_map(|node| {
            let set = triangles_of_faces(ctx, node, |face| {
                model
                    .faces
                    .get(face as usize)
                    .is_some_and(|polygon| polygon.index_count > 4)
            });
            let faces = ctx.node_faces()[node]
                .iter()
                .filter(|&&face| model.faces[face as usize].index_count > 4)
                .count();
            (!set.is_empty()).then(|| {
                let mut offender = Offender::elements(Some(node), ElementSet::Triangles(set));
                offender.count = faces as u64;
                offender
            })
        })
        .collect();
    Outcome::judged(offenders, Threshold::Max(Measured::Count(4)))
}

/// The parts whose file does not have what `has` asks for.
fn parts_without(ctx: &Context<'_>, has: impl Fn(&Authored<'_>) -> bool) -> Outcome {
    let Some(parts) = ctx.authored() else {
        return Outcome::skip(Skip::SourcePropertiesUnavailable);
    };
    let offenders = parts
        .iter()
        .filter(|part| !has(part))
        .map(|part| Offender::node(part.node, None))
        .collect();
    Outcome::judged(offenders, Threshold::None)
}

pub(super) fn missing_normals(ctx: &Context<'_>) -> Outcome {
    parts_without(ctx, |part| part.normals)
}

pub(super) fn missing_tangents(ctx: &Context<'_>) -> Outcome {
    parts_without(ctx, |part| part.tangents)
}

/// The way polygon `corners` faces by its winding, by Newell's method, which holds
/// for any near-planar polygon. `None` for one with no area or a broken point.
fn facing(model: &ModelData, corners: &[u32]) -> Option<Vec3> {
    let at = |corner: u32| Some(model.vertices.get(corner as usize)?.position);
    // Measured from its own first corner: a long way from the scene's origin the
    // products below would swamp the small differences between them.
    let origin = at(*corners.first()?)?;
    let mut winding = Vec3::ZERO;
    for (index, &corner) in corners.iter().enumerate() {
        let a = at(corner)? - origin;
        let b = at(corners[(index + 1) % corners.len()])? - origin;
        winding += Vec3::new(
            (a.y - b.y) * (a.z + b.z),
            (a.z - b.z) * (a.x + b.x),
            (a.x - b.x) * (a.y + b.y),
        );
    }
    if winding.length_squared() > 1.0e-20 {
        winding.try_normalize()
    } else {
        None
    }
}

/// Faces whose winding disagrees with their own normals. Both are in the world,
/// where a mirrored object's faces are already turned the right way out
/// (`ModelData::indices`), so they compare directly.
pub(super) fn inverted_normals(ctx: &Context<'_>) -> Outcome {
    let model = ctx.model;
    let Some(per_node) = ctx.par_nodes(|node| {
        let inverted: HashSet<u32> = ctx.node_faces()[node]
            .iter()
            .copied()
            .filter(|&face| {
                let corners = face_corners(ctx, face);
                let Some(facing) = facing(model, &corners) else {
                    return false;
                };
                // Inverted means *every* corner normal points against the
                // winding. A smooth surface's averaged normals routinely lean
                // across a small face, so one disagreeing corner — or a mean
                // that dips just below zero — is shading, not a flipped face.
                corners.iter().all(|&corner| {
                    model
                        .vertices
                        .get(corner as usize)
                        .is_some_and(|vertex| vertex.normal.dot(facing) < -INVERTED_COS)
                })
            })
            .collect();
        if inverted.is_empty() {
            return None;
        }
        let set = triangles_of_faces(ctx, node, |face| inverted.contains(&face));
        let mut offender = Offender::elements(Some(node), ElementSet::Triangles(set));
        offender.count = inverted.len() as u64;
        Some(offender)
    }) else {
        return Outcome::skip(Skip::Cancelled);
    };
    Outcome::judged(per_node.into_iter().flatten().collect(), Threshold::None)
}

/// Objects whose share of hard (normal-split) edges is above the limit. Each
/// hard edge splits a vertex on the GPU, so a mesh that is mostly hard edges is
/// mostly duplicated vertices.
pub(super) fn hard_edges(ctx: &Context<'_>, config: &RuleConfig) -> Outcome {
    let max_ratio = config.number("max_ratio").unwrap_or(0.5);
    let model = ctx.model;
    let logical = ctx.logical();
    let normal = |corner: u32| {
        model
            .vertices
            .get(corner as usize)
            .map_or(Vec3::ZERO, |vertex| vertex.normal)
    };
    let Some(per_node) = ctx.par_nodes(|node| {
        let mut edges = edge_uses_of_faces(model, logical, &ctx.node_faces()[node]);
        let mut interior = 0_u64;
        let mut hard = Vec::new();
        for group in group_edge_uses(&mut edges) {
            if group.len() != 2 {
                continue;
            }
            let (a, b) = (group[0], group[1]);
            let (low, high) = (
                normal(a.low).dot(normal(b.low)),
                normal(a.high).dot(normal(b.high)),
            );
            // Facing exactly opposite ways, these are the two sides of one sheet, a
            // leaf or a flag, which meet at its border and nowhere else.
            if low < -HARD_EDGE_COS && high < -HARD_EDGE_COS {
                continue;
            }
            interior += 1;
            let split = low < HARD_EDGE_COS || high < HARD_EDGE_COS;
            if split {
                hard.push([a.low, a.high]);
            }
        }
        if interior == 0 {
            return None;
        }
        let ratio = hard.len() as f64 / interior as f64;
        (ratio > max_ratio).then(|| {
            let mut offender = Offender::elements(Some(node), ElementSet::Edges(hard));
            offender.measured = Some(Measured::Ratio(ratio));
            offender
        })
    }) else {
        return Outcome::skip(Skip::Cancelled);
    };
    let offenders: Vec<Offender> = per_node.into_iter().flatten().collect();
    let measured = largest(&offenders, |m| match m {
        Measured::Ratio(r) => Some(*r),
        _ => None,
    });
    Outcome::judged(offenders, Threshold::Max(Measured::Ratio(max_ratio))).with_measured(measured)
}

pub(super) fn triangle_budget(ctx: &Context<'_>, config: &RuleConfig) -> Outcome {
    let per_object = count_param(config, "max_per_object", u64::MAX);
    let total_max = count_param(config, "max_total", u64::MAX);
    let mut offenders: Vec<Offender> = ctx
        .node_triangles()
        .iter()
        .enumerate()
        .filter(|(_, triangles)| triangles.len() as u64 > per_object)
        .map(|(node, triangles)| {
            Offender::node(node, Some(Measured::Count(triangles.len() as u64)))
        })
        .collect();
    // The file's figure is what is drawn at once: one level of each LOD chain, and
    // no collision mesh.
    let undrawn: usize = ctx
        .node_triangles()
        .iter()
        .enumerate()
        .filter(|&(node, _)| !ctx.at_full_detail(node))
        .map(|(_, triangles)| triangles.len())
        .sum();
    let total = (ctx.model.indices.len() / 3 - undrawn) as u64;
    // The headline is a figure beside the bound it broke: the whole file
    // against the file's budget when that is what failed - it is the larger
    // figure, so beside the per-part bound it would read as one part that big -
    // and otherwise the largest part against the per-part one.
    let (measured, limit) = if total > total_max {
        offenders.insert(
            0,
            Offender {
                node: None,
                count: 1,
                measured: Some(Measured::Count(total)),
                detail: None,
                elements: ElementSet::None,
            },
        );
        (Some(Measured::Count(total)), total_max)
    } else {
        let largest = largest(&offenders, |m| match m {
            Measured::Count(c) => Some(*c as f64),
            _ => None,
        });
        (largest, per_object)
    };
    Outcome::judged(offenders, Threshold::Max(Measured::Count(limit))).with_measured(measured)
}

pub(super) fn draw_call_budget(ctx: &Context<'_>, config: &RuleConfig) -> Outcome {
    let max = count_param(config, "max", u64::MAX);
    let triangles = &ctx.model.triangles;
    let draws: HashSet<(u32, u32)> = triangles
        .node
        .iter()
        .zip(&triangles.material)
        .map(|(&node, &material)| (node, material))
        .filter(|&(node, _)| ctx.at_full_detail(node as usize))
        .collect();
    let count = draws.len() as u64;
    let offenders = if count > max {
        vec![Offender {
            node: None,
            count: 1,
            measured: Some(Measured::Count(count)),
            detail: None,
            elements: ElementSet::None,
        }]
    } else {
        Vec::new()
    };
    Outcome::judged(offenders, Threshold::Max(Measured::Count(max)))
        .with_measured(Some(Measured::Count(count)))
}

/// Faces whose vertex colour channel is not one palette index: a value that is
/// not a whole number of 255ths (to within one step of a 16-bit colour), an
/// index at or past the palette's size, or corners that disagree. With `srgb`,
/// the index was painted as an sRGB colour and stored linear (as Blender's byte
/// colour attributes export), so it is read back through the sRGB curve.
pub(super) fn indexed_color(ctx: &Context<'_>, config: &RuleConfig) -> Outcome {
    let channel = count_param(config, "channel", 0).min(3) as usize;
    let palette = count_param(config, "palette_size", 256).max(1);
    let srgb = config.flag("srgb").unwrap_or(false);
    let model = ctx.model;
    // The index a stored value holds, when it holds one: the nearest whole
    // index, kept if storing it again lands within a 16-bit step of the value.
    let index_of = |value: f32| -> Option<u64> {
        if !(0.0..=1.0).contains(&value) {
            return None;
        }
        let encoded = if srgb {
            review_model::color::linear_to_srgb(value)
        } else {
            value
        };
        let index = (f64::from(encoded) * 255.0).round();
        let exact = index as f32 / 255.0;
        let stored = if srgb {
            review_model::color::srgb_to_linear(exact)
        } else {
            exact
        };
        (f64::from((stored - value).abs()) <= 1.0 / 65535.0 + 1.0e-7).then_some(index as u64)
    };
    let face_count = model.indices.len() / 3;
    let flagged: Vec<bool> = (0..face_count)
        .map(|triangle| {
            let corners = &model.indices[triangle * 3..triangle * 3 + 3];
            let values: Vec<f32> = corners
                .iter()
                .map(|&corner| {
                    model
                        .vertices
                        .get(corner as usize)
                        .map_or(1.0, |vertex| vertex.vertex_color[channel])
                })
                .collect();
            let indices: Vec<Option<u64>> = values.iter().map(|&value| index_of(value)).collect();
            indices
                .iter()
                .any(|index| index.is_none_or(|index| index >= palette))
                || indices.windows(2).any(|pair| pair[0] != pair[1])
        })
        .collect();
    let offenders = offenders_from_flags(ctx, &flagged);
    Outcome::judged(offenders, Threshold::Max(Measured::Count(palette - 1)))
}

/// Collision meshes (by name) with more distinct positions than `max`.
pub(super) fn collider_vertices(ctx: &Context<'_>, config: &RuleConfig) -> Outcome {
    let Ok(colliders) = crate::glob::GlobSet::new(config.patterns("colliders")) else {
        return Outcome::skip(Skip::InvalidPattern);
    };
    let max = count_param(config, "max", 32);
    let model = ctx.model;
    let offenders: Vec<Offender> = ctx
        .node_triangles()
        .iter()
        .enumerate()
        .filter(|(node, triangles)| {
            !triangles.is_empty()
                && model
                    .nodes
                    .get(*node)
                    .is_some_and(|entry| colliders.matches(&entry.name))
        })
        .filter_map(|(node, triangles)| {
            let points: HashSet<[u32; 3]> = triangles
                .iter()
                .flat_map(|&triangle| {
                    model.indices[triangle as usize * 3..triangle as usize * 3 + 3].iter()
                })
                .filter_map(|&corner| model.vertices.get(corner as usize))
                .map(|vertex| vertex.position.to_array().map(f32::to_bits))
                .collect();
            let count = points.len() as u64;
            (count > max).then(|| Offender::node(node, Some(Measured::Count(count))))
        })
        .collect();
    let measured = largest(&offenders, |m| match m {
        Measured::Count(count) => Some(*count as f64),
        _ => None,
    });
    Outcome::judged(offenders, Threshold::Max(Measured::Count(max))).with_measured(measured)
}
