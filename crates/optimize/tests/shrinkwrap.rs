//! End-to-end checks over the Shrinkwrap operation, on real fixtures.
//!
//! What the unit tests beside the implementation cannot show is the thing the
//! operation exists for: that a real game asset — a pile of overlapping parts
//! with no one surface to walk — comes back as one closed shell, and that a
//! Remesh then runs on it.

#![cfg(has_meshopt)]

use glam::{Quat, Vec3};
use review_model::ModelData;
use review_optimize::{
    OpKind, OptStack, OptWarning, RemeshDensity, RemeshParams, ShellTarget, ShrinkwrapMethod,
    ShrinkwrapParams,
};

mod common;
mod shapes;

use common::{fixture, run};

/// Every fixture this suite loads.
///
/// The broken wall is the real-asset kitbash: 94 separate chunks, each its own
/// node, with no one surface to walk across them.
const FIXTURES: [&str; 3] = [KITBASH, "monkey.fbx", SKINNED];

/// The many-part fixture.
const KITBASH: &str = "SM_Wall_Break_4x3m.fbx";
/// The skinned character, which a wrap must leave alone.
const SKINNED: &str = "Triceratops.fbx";

fn wrap_stack(params: ShrinkwrapParams) -> OptStack {
    let mut stack = OptStack::default();
    stack.push_op(OpKind::Shrinkwrap(params));
    stack
}

/// Whether a level's mesh is a closed, consistently oriented surface — the one
/// property the whole operation is for.
///
/// Checked over each *node* separately, since a level holds one shell per
/// wrapped object and the union of two shells is not itself connected. Positions
/// rather than indices, because the level's pieces are split by material and a
/// shell that spans two materials has its shared edge in both.
fn assert_closed_per_node(model: &ModelData, label: &str) {
    use std::collections::{HashMap, HashSet};

    let key = |index: u32| -> Point {
        let position = model.vertices[index as usize].position;
        [
            position.x.to_bits(),
            position.y.to_bits(),
            position.z.to_bits(),
        ]
    };
    let triangle_count = model.indices.len() / 3;
    /// A position, exactly — the identity two coincident level vertices share.
    type Point = [u32; 3];
    /// A directed edge between two positions.
    type Edge = (Point, Point);

    let mut by_node: HashMap<u32, HashSet<Edge>> = HashMap::new();
    for triangle in 0..triangle_count {
        let node = model
            .triangles
            .node
            .get(triangle)
            .copied()
            .unwrap_or_default();
        let corners = &model.indices[triangle * 3..triangle * 3 + 3];
        let edges = by_node.entry(node).or_default();
        for corner in 0..3 {
            let edge = (key(corners[corner]), key(corners[(corner + 1) % 3]));
            assert!(
                edges.insert(edge),
                "{label}: node {node} traverses one edge twice the same way"
            );
        }
    }
    for (node, edges) in &by_node {
        for (a, b) in edges {
            assert!(
                edges.contains(&(*b, *a)),
                "{label}: node {node} has an edge with no face on its other side"
            );
        }
    }
}

#[test]
fn every_fixture_the_suite_loads_exists() {
    for name in FIXTURES {
        let path = common::fixture_path(name);
        assert!(
            path.is_file(),
            "fixture missing or renamed; the tests that load it would silently skip: {}",
            path.display()
        );
    }
}

/// One object made of axis-aligned boxes, each given by its two corners.
fn one_object_of(parts: &[(Vec3, Vec3)]) -> ModelData {
    common::boxes(&[("Kitbash", parts)])
}

/// A kitbash built in code: one object of four boxes pushed into one another,
/// plus a fifth standing clear of the pile.
fn interpenetrating_boxes() -> ModelData {
    one_object_of(&[
        (Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.6, 0.8)),
        (Vec3::new(0.7, 0.3, 0.2), Vec3::new(1.5, 1.4, 0.7)),
        (Vec3::new(-0.3, 0.4, 0.5), Vec3::new(0.4, 0.9, 1.3)),
        (Vec3::new(0.2, -0.2, -0.3), Vec3::new(0.9, 0.2, 0.3)),
        (Vec3::new(2.0, 0.0, 0.0), Vec3::new(2.4, 0.4, 0.4)),
    ])
}

#[test]
fn a_kitbashed_prop_comes_back_as_closed_shells() {
    let model = interpenetrating_boxes();
    let result = run(
        &model,
        &wrap_stack(ShrinkwrapParams {
            resolution: 64,
            // Every part kept: a chunk standing clear of the others is a
            // shell of its own, and dropping it as a satellite would move the
            // bounds this checks for a reason that has nothing to do with
            // closing the shell.
            keep_largest_shell: false,
            ..ShrinkwrapParams::default()
        }),
    );
    let level = result.lod(0).expect("the stack produced a level");

    assert!(
        level.model.stats.triangle_count > 0,
        "the wrap produced geometry"
    );
    assert_closed_per_node(&level.model, "the wrapped boxes");
    assert!(
        level.model.faces.is_empty(),
        "a wrap emits triangles and publishes no face table"
    );

    // The shell hugs the object: its bounds are the object's, within a few
    // voxels of padding. Measured rather than read off `bounds`, which a source
    // model does not always carry.
    let extent = |mesh: &ModelData| {
        let mut bounds = review_model::Bounds::EMPTY;
        for vertex in &mesh.vertices {
            bounds.include_point(vertex.position);
        }
        bounds
    };
    let before = extent(&model);
    let after = extent(&level.model);
    let slack = before.size().max_element() / 64.0 * 4.0;
    assert!(
        before.min.abs_diff_eq(after.min, slack) && before.max.abs_diff_eq(after.max, slack),
        "the shell is not where the object is: {before:?} -> {after:?}"
    );
}

/// The volume a closed mesh holds.
fn volume(model: &ModelData) -> f64 {
    model
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|corners| {
            let [a, b, c] =
                corners.map(|corner| model.vertices[corner as usize].position.as_dvec3());
            a.dot(b.cross(c)) / 6.0
        })
        .sum()
}

/// A solid object comes back as solid as it was: one skin around the outside,
/// holding what the object held. Round and of several thousand triangles, so that
/// what is inside is read from the whole far side of it at once.
#[test]
fn a_solid_object_comes_back_solid() {
    for (label, radii) in [
        ("ball", Vec3::ONE),
        ("pebble", Vec3::new(1.0, 0.35, 0.8)),
        ("plate", Vec3::new(3.0, 0.35, 3.0)),
    ] {
        let model = shapes::model(
            label,
            &[shapes::Object {
                name: "Solid",
                radii,
                rotation: Quat::IDENTITY,
                center: Vec3::new(4.0, 1.0, -2.0),
                rings: 32,
                segments: 64,
                materials: [0, 0],
            }],
            1,
        );
        let result = run(&model, &wrap_stack(ShrinkwrapParams::default()));
        assert!(result.warnings.is_empty(), "{label}: {:?}", result.warnings);
        let level = &result.lod(0).expect("the stack produced a level").model;
        assert_closed_per_node(level, label);
        let (before, after) = (volume(&model), volume(level));
        assert!(
            (0.97..1.01).contains(&(after / before)),
            "{label}: it held {before:.3} cubic meters and holds {after:.3}"
        );
    }
}

/// `model` without the triangles lying wholly at `height` or above: boxes with
/// their tops taken off.
fn without_tops(model: &ModelData, height: f32) -> ModelData {
    let mut model = model.clone();
    let tops: Vec<usize> = (0..model.indices.len() / 3)
        .filter(|&triangle| {
            model.indices[triangle * 3..][..3]
                .iter()
                .all(|&corner| model.vertices[corner as usize].position.y >= height)
        })
        .collect();
    for &top in tops.iter().rev() {
        model.indices.drain(top * 3..top * 3 + 3);
        model.triangles.node.remove(top);
        model.triangles.material.remove(top);
        model.triangles.to_face.remove(top);
    }
    model
}

/// Parts that are each open at the same end add up over their mouth: a box in a
/// box, both facing out and both without a top, or the same box twice. The skin
/// still closes, and goes no higher than the rim.
#[test]
fn openings_that_add_up_are_closed_at_the_rim() {
    let outer = (Vec3::ZERO, Vec3::ONE);
    let inner = (Vec3::splat(0.2), Vec3::new(0.8, 1.0, 0.8));
    for (label, parts) in [
        ("one open box", vec![outer]),
        ("a box in a box", vec![outer, inner]),
        ("the same box twice", vec![outer, outer]),
        ("four in one", vec![outer, inner, outer, inner]),
    ] {
        let model = without_tops(&one_object_of(&parts), 1.0);
        assert_eq!(model.indices.len(), parts.len() * 10 * 3, "{label}");
        let result = run(&model, &wrap_stack(ShrinkwrapParams::default()));
        assert!(result.warnings.is_empty(), "{label}: {:?}", result.warnings);
        let level = &result.lod(0).expect("the stack produced a level").model;
        assert_closed_per_node(level, label);
        let top = level
            .vertices
            .iter()
            .map(|vertex| vertex.position.y)
            .fold(f32::MIN, f32::max);
        assert!(top < 1.0 + 1.0 / 64.0, "{label}: the skin rises to {top}");
    }
}

/// A part modelled inside out is as solid as the rest: on its own, and where it
/// runs into another. The inside of a cup faces in too, and is not one: it is
/// open, and the cup stays a cup.
#[test]
fn a_part_turned_inside_out_is_as_solid_as_the_rest() {
    let turned = |model: &ModelData, from: usize, to: usize| -> ModelData {
        let mut model = model.clone();
        for triangle in &mut model.indices.as_chunks_mut::<3>().0[from..to] {
            triangle.swap(1, 2);
        }
        for vertex in &mut model.vertices[from * 2..to * 2] {
            vertex.normal = -vertex.normal;
        }
        model
    };
    let wrapped = |model: &ModelData| {
        let result = run(model, &wrap_stack(ShrinkwrapParams::default()));
        assert!(result.warnings.is_empty(), "{:?}", result.warnings);
        let level = result.lods.into_iter().next().expect("a level").model;
        assert_closed_per_node(&level, "the wrap");
        volume(&level)
    };
    let two = one_object_of(&[
        (Vec3::ZERO, Vec3::new(1.0, 0.6, 0.8)),
        (Vec3::new(0.7, 0.3, 0.2), Vec3::new(1.5, 1.4, 0.7)),
    ]);
    let solid = wrapped(&two);
    for (label, from, to) in [("one part", 12, 24), ("the whole object", 0, 24)] {
        let held = wrapped(&turned(&two, from, to));
        assert!(
            (held / solid - 1.0).abs() < 0.001,
            "{label} inside out: {held:.4} of {solid:.4} cubic meters"
        );
    }

    // A square cup: an outer box and an inner one, both without their top, the
    // inner facing into the cup, and a gap between their rims.
    let cup = one_object_of(&[
        (Vec3::ZERO, Vec3::ONE),
        (Vec3::splat(0.2), Vec3::new(0.8, 1.001, 0.8)),
    ]);
    let cup = without_tops(&turned(&cup, 12, 24), 1.0);
    let held = wrapped(&cup);
    assert!(
        (0.69..0.73).contains(&held),
        "a cup of 0.71 cubic meters of wall holds {held:.3}"
    );
}

/// Every chunk of a real wall comes back closed: 94 irregular pieces with faces
/// flat to the axes, standing up to a few meters from the origin.
#[test]
fn every_chunk_of_a_broken_wall_comes_back_closed() {
    let Some(model) = fixture(KITBASH) else {
        return;
    };
    let result = run(
        &model,
        &wrap_stack(ShrinkwrapParams {
            // Coarse only for time; the default takes a second or two more.
            resolution: 24,
            ..ShrinkwrapParams::default()
        }),
    );
    let level = result.lod(0).expect("the stack produced a level");
    assert!(level.model.stats.triangle_count > 0);
    assert_closed_per_node(&level.model, "wrapped wall");
}

/// The same wall, each chunk reduced to as many triangles as it had before the
/// wrap. The simplifier may pinch a chunk that small at an edge, but it opens
/// none.
#[test]
fn a_wall_wrapped_to_its_own_triangle_count_is_not_opened() {
    let Some(model) = fixture(KITBASH) else {
        return;
    };
    let result = run(
        &model,
        &wrap_stack(ShrinkwrapParams {
            resolution: 24,
            winding_target: ShellTarget::Ratio,
            ..ShrinkwrapParams::default()
        }),
    );
    let level = result.lod(0).expect("the stack produced a level");
    let (before, after) = (model.stats.triangle_count, level.model.stats.triangle_count);
    assert!(
        (before / 2..=before * 11 / 10).contains(&after),
        "about the source's size: {after} vs {before}"
    );
    assert_balanced_per_node(&level.model, "reduced wall");
}

/// A shell is closed wherever its object stands, not only at the origin. A
/// crate's faces lie on the lattice's own planes, so whole faces of its shell
/// cross right beside a lattice point, and those crossings are told apart by a
/// distance smaller than any voxel. Away from the origin floats are farther
/// apart, and a distance they cannot hold leaves edges used twice the same way.
#[test]
fn a_shell_is_closed_wherever_the_object_stands() {
    for centre in [
        Vec3::ZERO,
        Vec3::new(20.0, 3.0, 15.0),
        Vec3::new(-900.0, 40.0, 3000.0),
    ] {
        let half = Vec3::splat(0.15);
        let model = one_object_of(&[(centre - half, centre + half)]);
        let result = run(&model, &wrap_stack(ShrinkwrapParams::default()));
        let level = result.lod(0).expect("the stack produced a level");
        assert!(level.model.stats.triangle_count > 0, "at {centre}");
        assert_closed_per_node(&level.model, &format!("a box at {centre}"));
    }
}

#[test]
fn a_wrap_below_a_shape_changing_operation_is_advised_against() {
    let Some(model) = fixture("monkey.fbx") else {
        return;
    };
    let mut stack = OptStack::default();
    stack.push_op(OpKind::Remesh(RemeshParams {
        density: RemeshDensity::Absolute,
        faces: 1_000,
        ..RemeshParams::default()
    }));
    stack.push_op(OpKind::Shrinkwrap(ShrinkwrapParams {
        resolution: 48,
        ..ShrinkwrapParams::default()
    }));

    let result = run(&model, &stack);

    assert!(
        result
            .warnings
            .iter()
            .any(|warning| matches!(warning, OptWarning::ShrinkwrapBelowShapeChange)),
        "{:?}",
        result.warnings
    );
}

/// A skinned character is left as it was, skin and all, by either wrap method,
/// and the run says why: a new shell has no vertex the old weights could follow.
#[test]
fn a_skinned_character_is_left_as_it_was_and_says_so() {
    let Some(model) = fixture(SKINNED) else {
        return;
    };
    assert!(model.skin.is_some(), "the fixture is skinned");
    for (label, params) in [
        (
            "winding",
            ShrinkwrapParams {
                resolution: 48,
                ..ShrinkwrapParams::default()
            },
        ),
        ("voxel", voxel(48)),
    ] {
        let result = run(&model, &wrap_stack(params));
        assert!(
            result
                .warnings
                .iter()
                .any(|warning| matches!(warning, OptWarning::ShrinkwrapKeptDeforming { .. })),
            "{label}: leaving a skinned object alone is reported: {:?}",
            result.warnings
        );
        let level = &result.lod(0).expect("a level").model;
        assert_eq!(
            level.indices.len(),
            model.indices.len(),
            "{label}: no triangle is added or lost"
        );
        let skin = level.skin.as_ref().expect("the skin is kept");
        assert_eq!(skin.logical_vertex_count(), level.vertices.len());
        assert!(
            level.validate_deform().is_ok(),
            "{label}: the kept skin is valid"
        );
    }
}

#[test]
fn two_wraps_of_the_same_object_produce_the_same_mesh() {
    let Some(model) = fixture("monkey.fbx") else {
        return;
    };
    let stack = wrap_stack(ShrinkwrapParams {
        resolution: 48,
        ..ShrinkwrapParams::default()
    });

    let first = run(&model, &stack);
    let second = run(&model, &stack);

    let a = first.lod(0).expect("a level");
    let b = second.lod(0).expect("a level");
    assert_eq!(a.model.vertices, b.model.vertices, "vertices differ");
    assert_eq!(a.model.indices, b.model.indices, "index buffers differ");
}

/// The voxel method's settings at a given resolution, the normals reset to
/// what switching to it in the Inspector sets.
fn voxel(resolution: u32) -> ShrinkwrapParams {
    let mut params = ShrinkwrapParams {
        voxel_resolution: resolution,
        ..ShrinkwrapParams::default()
    };
    params.set_method(ShrinkwrapMethod::Voxel);
    params
}

/// Per node, every directed edge (by position) matched by as many reversed
/// ones. The voxel method's closedness: a thin sheet comes back as two
/// coincident opposite-facing surfaces, legitimately using an edge twice.
fn assert_balanced_per_node(model: &ModelData, label: &str) {
    use std::collections::HashMap;
    let key = |index: u32| {
        model.vertices[index as usize]
            .position
            .to_array()
            .map(f32::to_bits)
    };
    type Balance = HashMap<([u32; 3], [u32; 3]), i64>;
    let mut per_node: HashMap<u32, Balance> = HashMap::new();
    for (triangle, corners) in model.indices.as_chunks::<3>().0.iter().enumerate() {
        let node = model.triangles.node.get(triangle).copied().unwrap_or(0);
        let edges = per_node.entry(node).or_default();
        for k in 0..3 {
            let (a, b) = (key(corners[k]), key(corners[(k + 1) % 3]));
            *edges.entry((a, b)).or_insert(0) += 1;
            *edges.entry((b, a)).or_insert(0) -= 1;
        }
    }
    for (node, edges) in per_node {
        assert!(
            edges.values().all(|&balance| balance == 0),
            "{label}: node {node} has an unmatched edge"
        );
    }
}

#[test]
fn a_voxel_wrap_of_a_kitbash_is_balanced_near_its_target_and_where_the_object_is() {
    let Some(model) = fixture(KITBASH) else {
        return;
    };
    let result = run(&model, &wrap_stack(voxel(96)));
    let level = result.lod(0).expect("the stack produced a level");
    assert!(level.model.stats.triangle_count > 0);
    assert_balanced_per_node(&level.model, "voxel-wrapped wall");
    assert!(level.model.faces.is_empty(), "a wrap emits triangles");

    // The default target is the object's own triangle count, per object; the
    // simplifier can stop a little short on a tiny part, never far over.
    assert!(
        level.model.stats.triangle_count <= model.stats.triangle_count * 11 / 10,
        "the wrap reduced to about the source's size: {} vs {}",
        level.model.stats.triangle_count,
        model.stats.triangle_count
    );

    let extent = |mesh: &ModelData| {
        let mut bounds = review_model::Bounds::EMPTY;
        for vertex in &mesh.vertices {
            bounds.include_point(vertex.position);
        }
        bounds
    };
    let (before, after) = (extent(&model), extent(&level.model));
    let slack = before.size().max_element() / 96.0 * 4.0;
    assert!(
        before.min.abs_diff_eq(after.min, slack) && before.max.abs_diff_eq(after.max, slack),
        "the shell is not where the object is: {before:?} -> {after:?}"
    );
}

#[test]
fn two_voxel_wraps_of_the_same_object_produce_the_same_mesh() {
    let Some(model) = fixture("monkey.fbx") else {
        return;
    };
    let stack = wrap_stack(ShrinkwrapParams {
        voxel_target: ShellTarget::Keep,
        ..voxel(64)
    });
    let first = run(&model, &stack);
    let second = run(&model, &stack);
    let (a, b) = (
        first.lod(0).expect("a level"),
        second.lod(0).expect("a level"),
    );
    assert_eq!(a.model.vertices, b.model.vertices, "vertices differ");
    assert_eq!(a.model.indices, b.model.indices, "index buffers differ");
}

#[test]
fn a_remesh_runs_on_a_voxel_shell() {
    let Some(model) = fixture("monkey.fbx") else {
        return;
    };
    let mut stack = wrap_stack(voxel(64));
    stack.push_op(OpKind::Remesh(RemeshParams {
        density: RemeshDensity::Absolute,
        faces: 1_000,
        ..RemeshParams::default()
    }));
    let result = run(&model, &stack);
    let level = result.lod(0).expect("the stack produced a level");
    assert!(
        level.model.stats.triangle_count > 0,
        "{:?}",
        result.warnings
    );
}
