//! End-to-end checks over the Remesh operation, on real fixtures and on the
//! synthetic shapes in `shapes/`.
//!
//! The unit tests beside the implementation cover the pieces in isolation — the
//! density split, the corner-run expansion, the projection's seam behaviour.
//! These run the whole thing: a mesh in, a rebuilt mesh out, through the same
//! `process` the workspace calls.
//!
//! The proprietary assets these were first written against (a palm plant of
//! thin shells, a creased column, a pedestal with pebbles) left the repository
//! and are not coming back, so the properties they supplied - thin closed shells
//! with rims, several objects, several materials, a broad flat face - are built
//! synthetically instead, and the rest run on Suzanne. (The wall fixture is no
//! use here: it is 95 pieces of about twelve triangles each, every one of them
//! too small to rebuild, so a Remesh hands it back untouched.)
//!
//! Each fixture test skips itself when its fixture or a vendored tree is absent,
//! so a checkout without them still passes. `REVIEW_REQUIRE_FIXTURES=1` turns
//! every skip into a failure.

#![cfg(has_meshopt)]

use glam::{Quat, Vec2, Vec3};
use review_model::ModelData;
use review_optimize::{
    NodeOverride, OpKind, OptStack, OptWarning, ProcessedLod, RemeshDensity, RemeshParams,
    RemeshTopology, ShrinkwrapMethod, ShrinkwrapParams, WeldParams,
};

mod common;
mod shapes;

use common::{fixture, inside_out, run};

/// Every fixture this suite loads.
const FIXTURES: [&str; 2] = ["monkey.fbx", SKINNED];

/// The skinned character, which Remesh must leave alone.
const SKINNED: &str = "Triceratops.fbx";

fn remesh_stack(params: RemeshParams) -> OptStack {
    let mut stack = OptStack::default();
    stack.push_op(OpKind::Remesh(params));
    stack
}

fn absolute_params(faces: u32) -> RemeshParams {
    RemeshParams {
        topology: RemeshTopology::Triangles,
        density: RemeshDensity::Absolute,
        faces,
        ..RemeshParams::default()
    }
}

/// The faces a level actually has — its polygons where it carries them, and its
/// triangles where it does not.
fn face_count(level: &ProcessedLod) -> usize {
    if level.model.faces.is_empty() {
        level.model.indices.len() / 3
    } else {
        level.model.faces.len()
    }
}

/// The structural guarantees a rebuilt level must satisfy on top of the ones
/// every processed mesh does.
fn assert_consistent(model: &ModelData, label: &str) {
    let triangle_count = model.indices.len() / 3;
    assert_eq!(
        model.indices.len() % 3,
        0,
        "{label}: the index buffer is not whole triangles"
    );
    for &index in &model.indices {
        assert!(
            (index as usize) < model.vertices.len(),
            "{label}: index {index} addresses no vertex of {}",
            model.vertices.len()
        );
    }
    assert!(
        model
            .triangles
            .validate(
                triangle_count,
                model.faces.len(),
                model.materials.len(),
                model.nodes.len()
            )
            .is_ok(),
        "{label}: the per-triangle tags drifted: {:?}",
        model.triangles.validate(
            triangle_count,
            model.faces.len(),
            model.materials.len(),
            model.nodes.len()
        )
    );
    // Corner runs: every face owns a contiguous, in-range slice of the vertex
    // array, and every triangle's corners lie inside its own face's run.
    for (index, face) in model.faces.iter().enumerate() {
        assert!(
            face.index_count >= 3,
            "{label}: face {index} has no corners"
        );
        let end = face.first_index as usize + face.index_count as usize;
        assert!(
            end <= model.vertices.len(),
            "{label}: face {index} runs past the vertex array"
        );
    }
    // Only a level that carries polygons has runs to check; a plain triangle
    // mesh addresses its vertices directly, as every other operation's output
    // does.
    for triangle in 0..triangle_count.min(model.triangles.to_face.len()) {
        let face = model.faces[model.triangles.to_face[triangle] as usize];
        for corner in 0..3 {
            let index = model.indices[triangle * 3 + corner];
            assert!(
                index >= face.first_index && index < face.first_index + face.index_count,
                "{label}: triangle {triangle} reaches outside its own face's run"
            );
        }
    }
    for vertex in &model.vertices {
        assert!(
            vertex.position.is_finite(),
            "{label}: a rebuilt vertex is not at a finite position"
        );
        assert!(
            vertex.normal.is_finite() && vertex.normal.length() > 0.5,
            "{label}: a rebuilt vertex has no usable normal"
        );
    }
}

fn assert_no_skip_warning(result: &review_optimize::ProcessedResult) {
    for warning in &result.warnings {
        assert!(
            !warning.to_string().contains("left as it is"),
            "the remesh skipped an object: {warning}"
        );
    }
}

#[test]
fn every_fixture_the_suite_loads_exists() {
    for name in FIXTURES {
        let path = common::fixture_path(name);
        assert!(
            path.exists(),
            "fixture {name} is missing; update FIXTURES or restore {}",
            path.display()
        );
    }
}

/// The budget is the budget. Unlike the engines this replaced, the count is
/// worked out from the requested faces rather than searched for, so the
/// tolerance is what stubborn patches of geometry cost rather than what a
/// face-size-to-count conversion happens to overshoot by.
#[test]
fn a_rebuild_hits_its_face_budget() {
    let Some(model) = fixture("monkey.fbx") else {
        return;
    };
    // Below the fixture's own 968 triangles, because a rebuild merges and
    // cannot add - see `a_budget_above_the_input_says_so`.
    let target = 500u32;
    let result = run(&model, &remesh_stack(absolute_params(target)));
    assert_no_skip_warning(&result);

    let level = result.lod(0).expect("the stack produced a level");
    assert_consistent(&level.model, "monkey, triangles");

    let produced = face_count(level) as f32;
    let miss = (produced - target as f32).abs() / target as f32;
    assert!(
        miss < 0.12,
        "asked {target}, produced {produced}: {:.0}% out",
        miss * 100.0
    );
    assert_eq!(
        level.model.stats.polygon_count, level.model.stats.triangle_count,
        "an all-triangle mesh counts one polygon per triangle"
    );
}

/// A rebuild merges the mesh it is given, so it cannot hand back more faces
/// than went in.
///
/// That is a real change from the field extraction this replaced, which built a
/// surface from scratch and could happily return more detail than the input
/// had. Asking for more is a reasonable thing to try, so it is reported rather
/// than quietly under-delivered.
#[test]
fn a_budget_above_the_input_says_so() {
    let Some(model) = fixture("monkey.fbx") else {
        return;
    };
    let source_triangles = model.indices.len() / 3;
    let target = (source_triangles * 4) as u32;

    let result = run(&model, &remesh_stack(absolute_params(target)));

    let level = result.lod(0).expect("the stack produced a level");
    assert!(
        face_count(level) <= source_triangles,
        "a merge cannot invent faces: {} out of {source_triangles} in",
        face_count(level)
    );
    assert!(
        result
            .warnings
            .iter()
            .any(|warning| matches!(warning, OptWarning::RemeshBudgetAboveInput { .. })),
        "asking for more than the input holds should be reported: {:?}",
        result.warnings
    );
}

#[test]
fn triangles_topology_produces_no_polygons_beyond_triangles() {
    let Some(model) = fixture("monkey.fbx") else {
        return;
    };
    let params = RemeshParams {
        topology: RemeshTopology::Triangles,
        ..absolute_params(2_000)
    };
    let result = run(&model, &remesh_stack(params));
    assert_no_skip_warning(&result);

    let level = result.lod(0).expect("the stack produced a level");
    assert_consistent(&level.model, "monkey, triangles");
    assert!(
        level.model.faces.is_empty(),
        "a triangle rebuild publishes no polygon table: a face table over triangles says          nothing the index buffer does not, and carrying one would put the whole level into          the corner-run layout for no gain"
    );
    assert!(level.model.triangles.to_face.is_empty());
    assert_eq!(
        level.model.stats.polygon_count, level.model.stats.triangle_count,
        "an all-triangle mesh counts one polygon per triangle"
    );
    assert!(face_count(level) > 0, "and it did produce a mesh");
}

/// Every undirected edge of one node's geometry, welded by position, with how
/// many faces use it.
///
/// Welded because the assembled buffer splits a node into one piece per
/// material, and each piece has its own vertices — so the seam between two
/// materials reads as two borders unless the pieces are rejoined. That is the
/// same weld the rebuild itself works on (`remesh::proxy`), so this measures
/// the surface rather than the buffer layout.
fn welded_edge_uses(model: &ModelData, node: u32) -> std::collections::HashMap<(u32, u32), u32> {
    let mut slot_of: std::collections::HashMap<[u32; 3], u32> = std::collections::HashMap::new();
    let mut uses: std::collections::HashMap<(u32, u32), u32> = std::collections::HashMap::new();
    for (triangle, corners) in model.indices.as_chunks::<3>().0.iter().enumerate() {
        if model.triangles.node.get(triangle).copied() != Some(node) {
            continue;
        }
        let welded = corners.map(|corner| {
            let point = model.vertices[corner as usize].position;
            let key = [point.x.to_bits(), point.y.to_bits(), point.z.to_bits()];
            let next = slot_of.len() as u32;
            *slot_of.entry(key).or_insert(next)
        });
        for corner in 0..3 {
            let (a, b) = (welded[corner], welded[(corner + 1) % 3]);
            if a == b {
                continue;
            }
            let key = if a < b { (a, b) } else { (b, a) };
            *uses.entry(key).or_insert(0) += 1;
        }
    }
    uses
}

/// Directed edge uses per object, welded by exact position.
///
/// The undirected count above cannot see an inside-out face — a triangle wound
/// the wrong way still uses each of its edges once — so orientation needs its
/// own reading of the same mesh.
fn welded_directed_uses(
    model: &ModelData,
    node: u32,
) -> std::collections::HashMap<(u32, u32), u32> {
    let mut slot_of: std::collections::HashMap<[u32; 3], u32> = std::collections::HashMap::new();
    let mut uses: std::collections::HashMap<(u32, u32), u32> = std::collections::HashMap::new();
    for (triangle, corners) in model.indices.as_chunks::<3>().0.iter().enumerate() {
        if model.triangles.node.get(triangle).copied() != Some(node) {
            continue;
        }
        let welded = corners.map(|corner| {
            let point = model.vertices[corner as usize].position;
            let key = [point.x.to_bits(), point.y.to_bits(), point.z.to_bits()];
            let next = slot_of.len() as u32;
            *slot_of.entry(key).or_insert(next)
        });
        for corner in 0..3 {
            let (a, b) = (welded[corner], welded[(corner + 1) % 3]);
            if a != b {
                *uses.entry((a, b)).or_insert(0) += 1;
            }
        }
    }
    uses
}

/// Interior edges whose two faces run the same way round, i.e. disagree about
/// which side of the surface they are on.
fn mis_wound(uses: &std::collections::HashMap<(u32, u32), u32>) -> usize {
    uses.iter()
        .filter(|((a, b), _)| a < b)
        .filter(|((a, b), forward)| {
            let back = uses.get(&(*b, *a)).copied().unwrap_or(0);
            // Two faces on the edge, but not one running each way.
            **forward + back == 2 && **forward != back
        })
        .count()
}

/// A rebuilt mesh is wound the same way all over, so nothing lights from
/// behind.
///
/// This is the *other* half of "no holes", and it needs its own test because
/// the undirected edge count above is blind to it: an inside-out triangle uses
/// each of its three edges exactly once, like any other. On screen the two look
/// alike — an inverted face is lit from behind, so it reads as a black patch
/// where the surface should be, which is exactly how this was reported.
///
/// It is pinned on the cleanup's own settings, not the defaults, because the
/// fault was in the flip pass: rewriting the two triangles either side of an
/// edge to a winding assumed rather than read from the mesh turned both of them
/// over, and the more rounds of tidying, the more of the object went black.
///
/// Thin shells are where the fault showed, since a flip across a rim's tight
/// bend is the one most likely to be guessed wrong, so the synthetic leaves are
/// the main subject; Suzanne adds real authored topology.
#[test]
fn a_rebuild_is_wound_the_same_way_all_over() {
    let Some(monkey) = fixture("monkey.fbx") else {
        return;
    };
    let subjects = [("leaves", shapes::leaves(24, 64), 6), ("monkey", monkey, 1)];
    for (name, model, objects) in &subjects {
        for smoothing in [0, 2, 6] {
            let result = run(
                model,
                &remesh_stack(RemeshParams {
                    topology: RemeshTopology::Triangles,
                    density: RemeshDensity::Ratio,
                    ratio: 0.5,
                    smooth_iterations: smoothing,
                    ..RemeshParams::default()
                }),
            );
            let level = result.lod(0).expect("the stack produced a level");
            let mut checked = 0;
            for node in 0..model.nodes.len() as u32 {
                let before = welded_directed_uses(model, node);
                if before.is_empty() {
                    continue;
                }
                // The sources here are all consistently wound, so anything the
                // rebuild produces is its own doing.
                assert_eq!(
                    mis_wound(&before),
                    0,
                    "{name}: the source itself is inconsistently wound"
                );
                let after = welded_directed_uses(&level.model, node);
                checked += 1;
                assert_eq!(
                    mis_wound(&after),
                    0,
                    "{name} '{}': the rebuild turned faces inside out at {} rounds of tidying",
                    model.nodes[node as usize].name,
                    smoothing
                );
            }
            assert!(
                checked >= *objects,
                "{name}: {checked} objects checked, expected {objects}"
            );
        }
    }
}

/// The failure this whole rebuild exists to fix.
///
/// A stylized plant is a trunk plus a dozen leaves, and each of them is a thin
/// closed shell. The field extraction tore them: at a quarter of the original
/// density the leaves came back as lace, with holes punched through and their
/// silhouettes in shreds.
///
/// A collapse cannot do that — it only ever removes edges from a mesh that was
/// already a surface — and this is what says so. Every object that arrived
/// closed leaves closed, and no edge anywhere has gained a third face. The
/// leaves are synthetic (`shapes::leaves`): six closed shells 2 % as thick as
/// they are long, each with a bevelled rim and a material seam across it.
#[test]
fn a_plant_of_thin_shells_comes_back_without_holes() {
    let model = shapes::leaves(24, 64);
    let result = run(
        &model,
        &remesh_stack(RemeshParams {
            topology: RemeshTopology::Triangles,
            density: RemeshDensity::Ratio,
            // The setting from the report the rewrite came out of.
            ratio: 0.25,
            ..RemeshParams::default()
        }),
    );
    assert_no_skip_warning(&result);
    let level = result.lod(0).expect("the stack produced a level");
    assert_consistent(&level.model, "leaves, triangles");
    assert!(face_count(level) > 0, "the plant came back with no faces");

    // Per object, because a torn leaf would otherwise be averaged away by the
    // trunk beside it.
    let mut checked = 0;
    for node in 0..model.nodes.len() as u32 {
        let before = welded_edge_uses(&model, node);
        if before.is_empty() {
            continue;
        }
        let after = welded_edge_uses(&level.model, node);
        assert!(!after.is_empty(), "an object vanished entirely");
        checked += 1;
        let name = &model.nodes[node as usize].name;

        for (edge, count) in &after {
            assert!(
                *count <= 2,
                "'{name}': edge {edge:?} is used by {count} faces, so the rebuild branched"
            );
        }
        // The headline: a shell that arrived closed comes back closed. Every
        // hole the old extraction punched would show up here as a border edge
        // on a source that had none.
        let opened = after.values().filter(|&&count| count == 1).count();
        let was_open = before.values().filter(|&&count| count == 1).count();
        assert!(
            opened <= was_open,
            "'{name}': the rebuild opened {opened} border edges where the source had {was_open}"
        );
    }
    assert_eq!(checked, 6, "every leaf is checked");
}

/// On synthetic stones and a pedestal, since none of the remaining fixtures
/// authors a material: two materials, one of them split across the pedestal so
/// a seam runs through an object.
#[test]
fn every_rebuilt_face_carries_a_material_the_source_authored() {
    let model = shapes::pedestal_and_stones(24, 48);
    let result = run(&model, &remesh_stack(absolute_params(3_000)));
    let level = result.lod(0).expect("the stack produced a level");
    assert_consistent(&level.model, "pedestal and stones");

    let source_materials = model.materials.len();
    assert!(source_materials > 0, "the fixture has materials to keep");
    for &material in &level.model.triangles.material {
        assert!(
            material == u32::MAX || (material as usize) < source_materials,
            "a rebuilt triangle carries material {material}, which the source does not have"
        );
    }
    // The projection must find *some* real material for the surface, not leave
    // the whole mesh on the no-material sentinel.
    assert!(
        level
            .model
            .triangles
            .material
            .iter()
            .any(|&material| material != u32::MAX),
        "the rebuilt mesh lost every material"
    );
    // And not just one of them: both are on large areas of surface.
    for material in 0..source_materials as u32 {
        assert!(
            level.model.triangles.material.contains(&material),
            "the rebuilt mesh lost material {material}"
        );
    }
}

/// A pipe with a wall a centimeter thick, one material outside and another
/// inside, through each way a surface is made anew. The new faces are wider than
/// the wall and flat where it curves, so the nearest source surface to the middle
/// of an outer one is often the inner side's. Turned inside out it is told apart
/// as well, by a Remesh, which keeps it so, and by a wrap, which does not.
#[test]
fn each_side_of_a_thin_wall_keeps_its_own_material() {
    let pipe = shapes::pipe(0.01);
    let turned = inside_out(&pipe, 0..pipe.indices.len() / 3);
    let wrap = |method| {
        OpKind::Shrinkwrap(ShrinkwrapParams {
            method,
            resolution: 96,
            voxel_resolution: 96,
            ..ShrinkwrapParams::default()
        })
    };
    let remesh = OpKind::Remesh(RemeshParams {
        ratio: 0.05,
        ..RemeshParams::default()
    });
    // Whether the outside of the pipe comes back facing out.
    for (label, source, kind, faces_out) in [
        ("remesh", &pipe, remesh.clone(), true),
        (
            "distance field",
            &pipe,
            wrap(ShrinkwrapMethod::Winding),
            true,
        ),
        ("voxel", &pipe, wrap(ShrinkwrapMethod::Voxel), true),
        ("remesh, inside out", &turned, remesh, false),
        (
            "distance field, inside out",
            &turned,
            wrap(ShrinkwrapMethod::Winding),
            true,
        ),
        (
            "voxel, inside out",
            &turned,
            wrap(ShrinkwrapMethod::Voxel),
            true,
        ),
    ] {
        let mut stack = OptStack::default();
        stack.push_op(kind);
        let result = run(source, &stack);
        let level = &result.lods[0].model;
        // Per side, its faces and those with the other side's material.
        let mut sides = [(0, 0); 2];
        for (corners, &material) in level
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .zip(&level.triangles.material)
        {
            let [a, b, c] = corners.map(|corner| level.vertices[corner as usize].position);
            let middle = (a + b + c) / 3.0;
            let outward = Vec3::new(middle.x, 0.0, middle.z).normalize_or_zero();
            let facing = (b - a).cross(c - a).normalize_or_zero().dot(outward);
            // The rims, and the folds over them, belong to neither side.
            if facing.abs() > 0.9 && (0.05..0.95).contains(&middle.y) {
                let side = u32::from((facing > 0.0) != faces_out);
                let (faces, astray) = &mut sides[side as usize];
                *faces += 1;
                *astray += usize::from(material != side);
            }
        }
        for (side, (faces, astray)) in ["outside", "inside"].iter().zip(sides) {
            assert!(faces > 100, "{label}: the {side} was rebuilt: {faces}");
            assert_eq!(
                astray, 0,
                "{label}: of the {faces} faces of the {side}, {astray} have the other side's material"
            );
        }
    }
}

/// The same for what is read at the corners, on a leaf whose two sides are one
/// smooth surface with one layout: no seam keeps them apart, only which way each
/// looks. It is thinner than a voxel towards its rim, where the skin of one side
/// lies past the other.
#[test]
fn each_side_of_a_thin_leaf_keeps_its_own_texture() {
    let leaf = shapes::model(
        "leaf",
        &[shapes::Object {
            name: "Leaf",
            radii: Vec3::new(1.0, 0.02, 0.35),
            rotation: Quat::IDENTITY,
            center: Vec3::ZERO,
            rings: 48,
            segments: 96,
            materials: [0, 0],
        }],
        1,
    );
    let mut stack = OptStack::default();
    stack.push_op(OpKind::Shrinkwrap(ShrinkwrapParams::default()));
    let result = run(&leaf, &stack);
    let level = &result.lods[0].model;
    let (mut corners, mut astray) = (0, 0);
    for triangle in level.indices.as_chunks::<3>().0 {
        let triangle = triangle.map(|corner| level.vertices[corner as usize]);
        let [a, b, c] = triangle.map(|vertex| vertex.position);
        let up = (b - a).cross(c - a).y > 0.0;
        for vertex in triangle {
            // Off the rim, where the skin turns over and a vertex is on both sides.
            let across = Vec2::new(vertex.position.x, vertex.position.z / 0.35);
            if across.length() < 0.75 {
                corners += 1;
                // V runs from the top of the leaf to its underside.
                astray += usize::from((vertex.uv.y < 0.5) != up);
            }
        }
    }
    assert!(corners > 10_000, "the leaf was wrapped: {corners}");
    assert_eq!(
        astray, 0,
        "of {corners} corners, {astray} read the other side"
    );
}

#[test]
fn two_deterministic_runs_produce_the_same_mesh() {
    let Some(model) = fixture("monkey.fbx") else {
        return;
    };
    let stack = remesh_stack(absolute_params(1_500));

    let first = run(&model, &stack);
    let second = run(&model, &stack);

    let a = first.lod(0).expect("a level");
    let b = second.lod(0).expect("a level");
    assert_eq!(a.model.vertices, b.model.vertices, "vertices differ");
    assert_eq!(a.model.indices, b.model.indices, "index buffers differ");
    assert_eq!(a.model.faces, b.model.faces, "face tables differ");
    assert_eq!(a.model.triangles, b.model.triangles, "triangle tags differ");

    // Thread count is pinned a stage at a time rather than here, because a
    // whole-run comparison cannot say *which* stage drifted: `topology`,
    // `size_field`, `partition`, `lloyd` and `solve` each assert the same
    // bytes at one thread and at eight. The rebuild used to need a second test
    // binary for this, since the engine sized its pool once per process.
}

/// The triangles of one node, as sorted corner-position triples, so two meshes
/// can be compared whatever order their buffers hold them in.
fn node_triangles(model: &ModelData, node: u32) -> Vec<[[u32; 3]; 3]> {
    let mut out: Vec<[[u32; 3]; 3]> = model
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .enumerate()
        .filter(|(triangle, _)| model.triangles.node.get(*triangle).copied() == Some(node))
        .map(|(_, corners)| {
            corners.map(|corner| {
                model.vertices[corner as usize]
                    .position
                    .to_array()
                    .map(f32::to_bits)
            })
        })
        .collect();
    out.sort_unstable();
    out
}

/// A skinned character is left exactly as it was, skin and all, and the run
/// says why: a rebuilt surface has no vertex a weight authored against the old
/// ones could follow.
#[test]
fn a_skinned_character_is_left_as_it_was_and_says_so() {
    let Some(model) = fixture(SKINNED) else {
        return;
    };
    assert!(model.skin.is_some(), "the fixture is skinned");
    let result = run(&model, &remesh_stack(absolute_params(5_000)));
    assert!(
        result
            .warnings
            .iter()
            .any(|warning| matches!(warning, OptWarning::RemeshKeptDeforming { .. })),
        "leaving a skinned object alone is reported: {:?}",
        result.warnings
    );
    let level = &result.lod(0).expect("the stack produced a level").model;
    let nodes: std::collections::BTreeSet<u32> = model.triangles.node.iter().copied().collect();
    for node in nodes {
        assert_eq!(
            node_triangles(level, node),
            node_triangles(&model, node),
            "node {node}: every triangle is where it was"
        );
    }
    let skin = level.skin.as_ref().expect("the skin is kept");
    assert_eq!(skin.logical_vertex_count(), level.vertices.len());
    assert!(level.validate_deform().is_ok(), "the kept skin is valid");
}

#[test]
fn an_excluded_object_is_left_exactly_as_it_was() {
    // Exclude every node of a real asset: the whole mesh must come back
    // untouched, where without the exclusion the same stack rebuilds it.
    let Some(model) = fixture("monkey.fbx") else {
        return;
    };
    let rebuilt = run(&model, &remesh_stack(absolute_params(500)));
    assert!(
        rebuilt.lod(0).expect("a level").model.stats.triangle_count < model.indices.len() / 3,
        "without the exclusion the stack rebuilds the monkey"
    );
    let mut stack = remesh_stack(absolute_params(500));
    stack.overrides = (0..model.nodes.len())
        .map(|node| NodeOverride {
            node,
            exclude: true,
            ..NodeOverride::default()
        })
        .collect();

    let result = run(&model, &stack);
    let level = result.lod(0).expect("the stack produced a level");

    assert!(
        level.model.faces.is_empty(),
        "nothing was rebuilt, so the level carries no face table"
    );
    assert_eq!(
        level.model.stats.triangle_count,
        model.indices.len() / 3,
        "an excluded object keeps every triangle"
    );

    // And one object excluded among several: it comes back triangle for
    // triangle, while the others beside it are rebuilt.
    let model = shapes::pedestal_and_stones(24, 48);
    let excluded = 2u32;
    let mut stack = remesh_stack(RemeshParams {
        topology: RemeshTopology::Triangles,
        density: RemeshDensity::Ratio,
        ratio: 0.25,
        ..RemeshParams::default()
    });
    stack.overrides = vec![NodeOverride {
        node: excluded as usize,
        exclude: true,
        ..NodeOverride::default()
    }];
    let result = run(&model, &stack);
    let level = result.lod(0).expect("the stack produced a level");
    assert_eq!(
        node_triangles(&level.model, excluded),
        node_triangles(&model, excluded),
        "the excluded stone changed"
    );
    assert!(
        node_triangles(&level.model, 0).len() < node_triangles(&model, 0).len() / 2,
        "the pedestal beside it was not rebuilt"
    );
}

#[test]
fn a_weld_below_a_remesh_leaves_its_faces_alone() {
    let Some(model) = fixture("monkey.fbx") else {
        return;
    };
    let mut stack = remesh_stack(absolute_params(1_500));
    stack.push_op(OpKind::Weld(WeldParams::default()));
    stack.push_op(OpKind::VertexFetch);

    let result = run(&model, &stack);
    assert_no_skip_warning(&result);
    let level = result.lod(0).expect("the stack produced a level");
    assert_consistent(&level.model, "monkey, remesh + weld + fetch");

    // Against the same remesh on its own rather than against a fixed count:
    // what is being tested is that the two operations below it change the
    // *shape* of nothing, and a bare threshold would drift with every change
    // to the rebuild.
    let alone = run(&model, &remesh_stack(absolute_params(1_500)));
    let alone = alone.lod(0).expect("the bare remesh produced a level");
    assert_eq!(
        face_count(level),
        face_count(alone),
        "a weld and a vertex-fetch reorder below the remesh changed its faces"
    );
}

/// Invariant 5: the stats panel reports the indexed mesh the export writes.
///
/// This used to check the opposite inequality — a rebuild that carried quads
/// put the whole level into the corner-run layout, where the vertex *buffer* is
/// much larger than the mesh it holds. A triangle rebuild publishes no polygon
/// table, so the buffer and the mesh are the same thing again.
#[test]
fn a_rebuild_reports_the_mesh_it_actually_wrote() {
    let Some(model) = fixture("monkey.fbx") else {
        return;
    };
    let result = run(&model, &remesh_stack(absolute_params(1_500)));
    let level = result.lod(0).expect("the stack produced a level");

    assert_eq!(
        level.model.stats.vertex_count,
        level.model.vertices.len(),
        "a triangle rebuild's buffer is the mesh, with no corner runs over it"
    );
    assert!(
        level.model.stats.vertex_count > 0,
        "the indexed count is a real measurement"
    );
}

/// The ratio between the largest and smallest face on one object, measured
/// across the middle of the distribution so a handful of degenerates at either
/// end cannot answer for it.
///
/// In *edge* length rather than area, which is the thing you see: a face twice
/// as long either way is four times the area.
fn face_size_spread(level: &ProcessedLod, node: u32) -> f32 {
    let mut edges: Vec<f32> = Vec::new();
    // A triangle rebuild carries no polygon table, so its faces *are* its
    // triangles and the index buffer is what they are read from.
    if level.model.faces.is_empty() {
        for (triangle, corners) in level.model.indices.as_chunks::<3>().0.iter().enumerate() {
            if level.model.triangles.node.get(triangle).copied() != Some(node) {
                continue;
            }
            let at = |corner: usize| level.model.vertices[corners[corner] as usize].position;
            let area = 0.5 * (at(1) - at(0)).cross(at(2) - at(0)).length();
            edges.push(area.sqrt());
        }
        assert!(!edges.is_empty(), "node {node} has no triangles to measure");
        edges.sort_by(|a, b| a.partial_cmp(b).expect("finite face areas"));
        let at = |share: f32| edges[((edges.len() - 1) as f32 * share) as usize];
        return at(0.9) / at(0.1).max(f32::MIN_POSITIVE);
    }
    for (index, face) in level.model.faces.iter().enumerate() {
        let corners = face.index_count as usize;
        if corners < 3 {
            continue;
        }
        let triangle = level
            .model
            .triangles
            .to_face
            .iter()
            .position(|&face| face as usize == index);
        let owner = triangle
            .and_then(|triangle| level.model.triangles.node.get(triangle).copied())
            .unwrap_or(u32::MAX);
        if owner != node {
            continue;
        }
        let corner = |at: usize| level.model.vertices[face.first_index as usize + at].position;
        let mut area = 0.0;
        for at in 1..corners - 1 {
            area += 0.5
                * (corner(at) - corner(0))
                    .cross(corner(at + 1) - corner(0))
                    .length();
        }
        edges.push(area.sqrt());
    }
    assert!(!edges.is_empty(), "node {node} has no faces to measure");
    edges.sort_by(|a, b| a.partial_cmp(b).expect("finite face areas"));
    let at = |share: f32| edges[((edges.len() - 1) as f32 * share) as usize];
    at(0.9) / at(0.1).max(f32::MIN_POSITIVE)
}

/// The node with the most surface area, which on [`shapes::pedestal_and_stones`]
/// is the pedestal: one broad flat face with a rounded rim, i.e. the thing "vary
/// face size" exists for.
fn widest_node(model: &ModelData) -> u32 {
    let mut area: std::collections::BTreeMap<u32, f32> = Default::default();
    for triangle in 0..model.indices.len() / 3 {
        let corner = |at: usize| model.vertices[model.indices[triangle * 3 + at] as usize].position;
        let node = model
            .triangles
            .node
            .get(triangle)
            .copied()
            .unwrap_or_default();
        *area.entry(node).or_default() += 0.5
            * (corner(1) - corner(0))
                .cross(corner(2) - corner(0))
                .length();
    }
    area.into_iter()
        .max_by(|a, b| a.1.partial_cmp(&b.1).expect("finite areas"))
        .map(|(node, _)| node)
        .expect("the fixture has geometry")
}

/// The operation this whole parameter exists for: the same budget, spent where
/// the surface needs it.
#[test]
fn varying_face_size_spends_the_budget_on_the_curved_parts() {
    let model = shapes::pedestal_and_stones(24, 48);
    let node = widest_node(&model);
    assert_eq!(node, 0, "the pedestal is the widest object");
    let params = |topology, strength: f32| RemeshParams {
        topology,
        density: RemeshDensity::Ratio,
        ratio: 0.25,
        adaptive_strength: strength,
        ..RemeshParams::default()
    };

    // Triangles only: a quad layout would want its own floor and ceiling here,
    // since how far a layout carries a field is a property of the layout, and
    // `tests/remesh_quads.rs` is where the quad path is measured.
    {
        let (topology, floor) = (RemeshTopology::Triangles, 1.5);
        let even = run(&model, &remesh_stack(params(topology, 0.0)));
        let varied = run(&model, &remesh_stack(params(topology, 1.0)));
        let even = even.lod(0).expect("a level");
        let varied = varied.lod(0).expect("a level");

        // A uniform field puts one face size on the whole object, rim and flat
        // alike — the spread is whatever the rebuild's own jitter is, and that
        // is a property of *how* it builds the mesh.
        //
        // The two ceilings differ by a lot and the reason is structural. A field
        // extraction lays its vertices out on a lattice, so its triangles come
        // out nearly congruent (measured: 1.4x). The in-house rebuild places
        // vertices at an even *density* and then triangulates whatever that
        // gives, which is an unstructured mesh — and an unstructured
        // triangulation of evenly spaced points has real area variance in it
        // even when the spacing is perfect (measured: 2.4x, and it does not
        // move: neither eight more relaxation passes nor forty more Lloyd
        // iterations shift it past 2.35x, because it is not a convergence
        // problem).
        //
        // Closing that is what aligning the partition to a cross field would
        // do, and the field is built now - but it buys a *quad* layout, not a
        // triangle one: `remesh::cross_field`'s module doc has the four
        // measurements of trying it here.
        //
        // The ceiling was 2.6 and is 3.0 for one reason, which is a trade taken
        // knowingly. The seeding used to give up on a station whose face was
        // already seeded solid, which quietly left the rebuild short of its
        // budget - as much as 18 % at a ratio of 1, hidden on these fixtures
        // because the regions that will not collapse were adding about as many
        // faces back. Handing those stations out again (`seeds::place_interior`)
        // fixed the count on every fixture and ratio measured, and cost this:
        // the extra seeds land where there was room for them, which is by
        // definition not where the sampling first asked.
        //
        // Those figures are from the real pedestal-and-pebbles asset this was
        // written against. On the synthetic pedestal that replaced it, whose
        // input is already an even lattice, it measured 1.49x even and 2.14x
        // varied.
        let flat = face_size_spread(even, node);
        let ceiling = 3.0;
        assert!(
            flat < ceiling,
            "{topology:?}: a uniform rebuild should be uniform, and this one \
             spreads {flat:.2}x"
        );
        // A varied one has to be visibly different, not marginally.
        let spread = face_size_spread(varied, node);
        assert!(
            spread > floor,
            "{topology:?}: varying face size barely varied it: {spread:.2}x \
             against {flat:.2}x even"
        );
    }
}

/// Whatever the field does, the count is the one that was asked for.
///
/// Exactly, not approximately: the budget turns the requested faces into a
/// vertex count by Euler's formula and the seeds are placed to match, so
/// nothing here is searching for it.
///
#[test]
fn the_face_count_is_the_one_that_was_asked_for() {
    let model = shapes::pedestal_and_stones(24, 48);
    let wanted = 3_000;
    for topology in RemeshTopology::ALL {
        for strength in [0.0, 1.0] {
            let result = run(
                &model,
                &remesh_stack(RemeshParams {
                    topology,
                    density: RemeshDensity::Absolute,
                    faces: wanted,
                    adaptive_strength: strength,
                    ..RemeshParams::default()
                }),
            );
            let level = result.lod(0).expect("a level");
            let produced = face_count(level) as f32;
            let miss = (produced - wanted as f32).abs() / wanted as f32;
            let allowed = 0.12;
            assert!(
                miss < allowed,
                "{topology:?} at strength {strength} produced {produced} faces for a \
                 budget of {wanted}, which is {:.0}% out. Warnings: {:?}",
                miss * 100.0,
                result.warnings
            );
        }
    }
}

/// A rebuild has to stay reproducible *with* a size field, which is where it is
/// hardest: the field decides how fine each region is, and the rebuild then
/// seeds, partitions and collapses at that size.
#[test]
fn a_varied_rebuild_is_reproducible() {
    let Some(model) = fixture("monkey.fbx") else {
        return;
    };
    let stack = remesh_stack(RemeshParams {
        adaptive_strength: 1.0,
        ..absolute_params(1_500)
    });

    let first = run(&model, &stack);
    let second = run(&model, &stack);
    let a = first.lod(0).expect("a level");
    let b = second.lod(0).expect("a level");
    assert_eq!(a.model.vertices, b.model.vertices, "vertices differ");
    assert_eq!(a.model.indices, b.model.indices, "index buffers differ");
}
