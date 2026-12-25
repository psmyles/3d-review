//! Baking on the model as it came in and carrying the values to each level
//! (`BakeSource::Original`).
//!
//! The bake runs, unchanged, on a fresh partition of the input model, with
//! every instance of the operation (its overrides too) turned to write plain
//! linear alpha; each level vertex then takes the value at the matching point of
//! the same object's baked surface ([`matching_point`]), interpolated across the
//! triangle there, and writes it to the channel the settings name. Objects set to
//! bake their own level do so as before; while those bake, the transferred
//! objects are excluded — which for AO means they still occlude.

use glam::Vec4;
use review_model::{
    Bvh, ClosestPoint, ModelData, Vertex, closest_point_on_triangle, triangle_positions,
};

use crate::process::{RunContext, is_excluded, resolve_op};
use crate::quality::normal_at;
use crate::stack::{AoTarget, BakeSource, NodeOverride, OpInstance, OpKind, OptStack};
use crate::submesh::Submesh;

/// The bake's settings' source, target and sRGB flag.
fn source_of(kind: &OpKind) -> Option<(BakeSource, AoTarget, bool)> {
    match kind {
        OpKind::BakeAo(params) => Some((params.source, params.target, params.srgb)),
        OpKind::BakeWear(params) => Some((params.source, params.target, params.srgb)),
        _ => None,
    }
}

/// `kind`, baking its own mesh into linear alpha: what the original's bake runs.
fn scratch(kind: &OpKind) -> OpKind {
    let mut kind = kind.clone();
    match &mut kind {
        OpKind::BakeAo(params) => {
            params.source = BakeSource::Level;
            params.target = AoTarget::Alpha;
            params.srgb = false;
        }
        OpKind::BakeWear(params) => {
            params.source = BakeSource::Level;
            params.target = AoTarget::Alpha;
            params.srgb = false;
        }
        _ => {}
    }
    kind
}

/// Run a bake (`direct`, the operation's own function) over `submeshes`, each
/// object from the mesh its settings name.
pub(crate) fn bake(
    submeshes: &mut [Submesh],
    op: &OpInstance,
    stack: &OptStack,
    model: &ModelData,
    hidden_nodes: &[u32],
    run: &RunContext<'_>,
    direct: impl Fn(&mut [Submesh], &OpInstance, &OptStack),
) {
    let mut original: Vec<u32> = Vec::new();
    let mut own: Vec<u32> = Vec::new();
    for piece in submeshes.iter() {
        if original.contains(&piece.node)
            || own.contains(&piece.node)
            || is_excluded(stack, piece.node)
        {
            continue;
        }
        match source_of(resolve_op(stack, op, piece.node)) {
            Some((BakeSource::Original, ..)) => original.push(piece.node),
            _ => own.push(piece.node),
        }
    }

    if !own.is_empty() {
        if original.is_empty() {
            direct(submeshes, op, stack);
        } else {
            let mut levels = stack.clone();
            for &node in &original {
                exclude(&mut levels, node);
            }
            direct(submeshes, op, &levels);
        }
    }
    if original.is_empty() || run.cancelled() {
        return;
    }

    // The original, baked into alpha.
    let mut scratch_stack = stack.clone();
    for instance in &mut scratch_stack.ops {
        if instance.id == op.id {
            instance.kind = scratch(&instance.kind);
        }
    }
    for entry in &mut scratch_stack.overrides {
        for instance in &mut entry.ops {
            if instance.id == op.id {
                instance.kind = scratch(&instance.kind);
            }
        }
    }
    let scratch_op = OpInstance {
        kind: scratch(&op.kind),
        ..op.clone()
    };
    // Every object but the transferred ones is left out of the original's
    // bake (still occluding, for AO): only those are read back.
    for piece_node in own {
        exclude(&mut scratch_stack, piece_node);
    }
    let (mut baked, _) = crate::submesh::partition(model, None);
    for piece in &mut baked {
        for vertex in &mut piece.vertices {
            vertex.vertex_color = Vec4::ONE;
        }
    }
    direct(&mut baked, &scratch_op, &scratch_stack);
    if run.cancelled() {
        return;
    }

    for node in original {
        if hidden_nodes.contains(&node) {
            continue;
        }
        // The object's baked surface, and its values.
        let mut surface = ModelData::default();
        let mut values: Vec<f32> = Vec::new();
        for piece in baked.iter().filter(|piece| piece.node == node) {
            let base = surface.vertices.len() as u32;
            surface.vertices.extend_from_slice(&piece.vertices);
            surface
                .indices
                .extend(piece.indices.iter().map(|&index| index + base));
            values.extend(piece.vertices.iter().map(|vertex| vertex.vertex_color.w));
        }
        if surface.indices.is_empty() {
            continue;
        }
        let bvh = Bvh::build(&surface);
        let Some((_, target, srgb)) = source_of(resolve_op(stack, op, node)) else {
            continue;
        };
        for piece in submeshes.iter_mut().filter(|piece| piece.node == node) {
            let reach = longest_edges(piece);
            for (vertex, reach) in piece.vertices.iter_mut().zip(reach) {
                let Some(hit) = matching_point(&bvh, &surface, vertex, reach) else {
                    continue;
                };
                let corners =
                    &surface.indices[hit.triangle as usize * 3..hit.triangle as usize * 3 + 3];
                let value = hit.barycentric.x * values[corners[0] as usize]
                    + hit.barycentric.y * values[corners[1] as usize]
                    + hit.barycentric.z * values[corners[2] as usize];
                crate::ao::write_target(
                    &mut vertex.vertex_color,
                    value.clamp(0.0, 1.0),
                    target,
                    srgb,
                );
            }
        }
    }
}

/// The point of the baked `surface` that `vertex` stands for: the nearest, with
/// one that faces another way counted as farther off, up to `reach` farther when
/// it faces the opposite way.
///
/// Distance alone cannot tell. At a hard edge every face that meets there is
/// equally near and has a value of its own — the foot of a wall is half open to
/// the sky, the underside it shares its corners with is black — and a vertex a
/// simplifier moved off one side of a thin wall can be nearer the other side.
fn matching_point(
    bvh: &Bvh,
    surface: &ModelData,
    vertex: &Vertex,
    reach: f32,
) -> Option<ClosestPoint> {
    let cost = |triangle: u32| {
        let [a, b, c] = triangle_positions(surface, triangle);
        let (point, weights) = closest_point_on_triangle(vertex.position, a, b, c);
        let corners = &surface.indices[triangle as usize * 3..triangle as usize * 3 + 3];
        let facing = normal_at(surface, corners, weights).dot(vertex.normal);
        point.distance(vertex.position) + reach * 0.5 * (1.0 - facing.clamp(-1.0, 1.0))
    };
    let mut best = bvh.closest_point(surface, vertex.position, f32::INFINITY)?;
    // Nothing costs less than its distance, so whatever costs less than the best so
    // far lies within that cost. The nearest point usually faces the right way, and
    // then there is nothing to look for.
    let mut lowest = cost(best.triangle);
    while let Some(better) = bvh.closest_point_where(surface, vertex.position, lowest, |triangle| {
        cost(triangle) < lowest
    }) {
        best = better;
        lowest = cost(best.triangle);
    }
    Some(best)
}

/// Per vertex, the longest edge that meets there: the size of the level's own
/// faces, which a simplifier moves a vertex by a fraction of.
fn longest_edges(piece: &Submesh) -> Vec<f32> {
    let mut longest = vec![0.0f32; piece.vertices.len()];
    for triangle in piece.indices.as_chunks::<3>().0 {
        for corner in 0..3 {
            let ends = [triangle[corner], triangle[(corner + 1) % 3]].map(|end| end as usize);
            let [from, to] = ends.map(|end| piece.vertices[end].position);
            for end in ends {
                longest[end] = longest[end].max(from.distance(to));
            }
        }
    }
    longest
}

/// Leave `node` out of `stack`'s run.
fn exclude(stack: &mut OptStack, node: u32) {
    match stack
        .overrides
        .iter_mut()
        .find(|entry| entry.node == node as usize)
    {
        Some(entry) => entry.exclude = true,
        None => stack.overrides.push(NodeOverride {
            node: node as usize,
            exclude: true,
            ..NodeOverride::default()
        }),
    }
}
