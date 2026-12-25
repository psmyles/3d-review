//! Baking from the model as it came in (`BakeSource::Original`): every level
//! takes its values from one detailed surface, so a vertex a level kept has the
//! value it had there, and so the same value in every level that kept it.
//!
//! A vertex is a place *and* a facing here. At a hard edge every face that meets
//! has a value of its own at the one place, and comparing by place alone lets
//! one face's value pass for another's.

#![cfg(has_meshopt)]

use std::collections::HashMap;

use glam::{Vec3, Vec4};
use review_model::{ModelData, Vertex};
use review_optimize::{
    AoQuality, AoTarget, BakeAoParams, BakeSource, BakeWearParams, LodLevel, LodParams, OpKind,
    OptStack, ProcessedResult, ReduceParams, RemeshParams, SimplifyAlgorithm, SimplifyFlags,
    SimplifySettings, TargetMode,
};

mod common;
mod shapes;

/// A surface with ridges for the wear to find and parts that occlude one
/// another: the monkey, or `None` when this checkout cannot run the test.
fn part() -> Option<ModelData> {
    common::fixture("monkey.fbx")
}

/// A Reduce and a chain, then `bake`. The monkey is shaded flat, so its normals
/// split it at every corner, which no simplifier may cross unless it is allowed
/// to; the standard one keeps each survivor where it was and facing the way it
/// did, so the levels share vertices to compare (the default refits them).
fn stack(bake: OpKind) -> OptStack {
    let simplify = SimplifySettings {
        algorithm: SimplifyAlgorithm::Standard,
        flags: SimplifyFlags {
            permissive: true,
            ..SimplifyFlags::default()
        },
        ..SimplifySettings::default()
    };
    let level = |target_ratio: f32| LodLevel {
        target_ratio,
        target_error: 1.0,
        ..LodLevel::default()
    };
    let mut stack = OptStack::default();
    stack.push_op(OpKind::Reduce(ReduceParams {
        simplify,
        target: LodLevel {
            target_mode: TargetMode::Triangles,
            target_triangles: 700,
            target_error: 1.0,
            ..LodLevel::default()
        },
    }));
    stack.push_op(OpKind::SimplifyLod(LodParams {
        simplify,
        levels: vec![level(0.5), level(0.25)],
    }));
    stack.push_op(bake);
    stack
}

/// Every vertex's value in `channel` of the vertex colour, by where it is and
/// which way it faces.
fn values(model: &ModelData, channel: usize) -> HashMap<[[u32; 3]; 2], u32> {
    let bits = |value: Vec3| value.to_array().map(f32::to_bits);
    model
        .vertices
        .iter()
        .map(|vertex: &Vertex| {
            (
                [bits(vertex.position), bits(vertex.normal)],
                vertex.vertex_color[channel].to_bits(),
            )
        })
        .collect()
}

/// How many of the levels' vertices are the baked `original`'s own, and how many
/// of those have another value than it gave them.
fn agreement(original: &ModelData, result: &ProcessedResult, channel: usize) -> (usize, usize) {
    let baked = values(original, channel);
    let (mut shared, mut differ) = (0, 0);
    for lod in &result.lods {
        for (vertex, value) in values(&lod.model, channel) {
            if let Some(&own) = baked.get(&vertex) {
                shared += 1;
                differ += usize::from(own != value);
            }
        }
    }
    (shared, differ)
}

/// `model` with nothing done to it but `bake`.
fn baked(model: &ModelData, bake: OpKind) -> ModelData {
    let mut stack = OptStack::default();
    stack.push_op(bake);
    common::run(model, &stack).lods.swap_remove(0).model
}

#[test]
fn wear_from_the_original_is_what_the_original_got() {
    let Some(model) = part() else {
        return;
    };
    let params = |source| {
        OpKind::BakeWear(BakeWearParams {
            source,
            ..BakeWearParams::default()
        })
    };
    let original = baked(&model, params(BakeSource::Level));
    let levels = common::run(&model, &stack(params(BakeSource::Original)));
    assert!(levels.warnings.is_empty(), "{:?}", levels.warnings);
    let (shared, differ) = agreement(&original, &levels, 2);
    assert!(shared > 100, "the levels kept vertices: {shared}");
    assert_eq!(differ, 0, "{differ} of {shared} kept vertices disagree");
    // Something was written.
    assert!(
        levels.lods[2]
            .model
            .vertices
            .iter()
            .any(|vertex| vertex.vertex_color.z > 0.5)
    );
}

/// Hiding an object is a way to look past it, and it is exported all the same,
/// so it wears like any other whichever mesh the wear is measured on. An AO bake
/// is the one that reads visibility: from either mesh, what is hidden keeps the
/// colors it came with.
#[test]
fn a_hidden_object_wears_and_takes_no_ao() {
    let cube = |x: f32| (Vec3::new(x, 0.0, 0.0), Vec3::new(x + 1.0, 1.0, 1.0));
    let mut model = common::boxes(&[("Shown", &[cube(0.0)]), ("Hidden", &[cube(3.0)])]);
    let authored = Vec4::splat(0.25);
    for vertex in &mut model.vertices {
        vertex.vertex_color = authored;
    }
    // The hidden object's colors once `bake` has run.
    let hidden_colors = |bake: OpKind| -> Vec<Vec4> {
        let mut stack = OptStack::default();
        stack.push_op(bake);
        common::run_hiding(&model, &stack, &[1]).lods[0]
            .model
            .vertices
            .iter()
            .filter(|vertex| vertex.position.x > 2.0)
            .map(|vertex| vertex.vertex_color)
            .collect()
    };
    for source in BakeSource::ALL {
        let worn = hidden_colors(OpKind::BakeWear(BakeWearParams {
            source,
            ..BakeWearParams::default()
        }));
        assert_eq!(worn.len(), 24, "the hidden cube is in the result");
        assert!(
            worn.iter().all(|color| color.z == 1.0),
            "{source:?}: every corner of a cube wears: {worn:?}"
        );
        let shaded = hidden_colors(OpKind::BakeAo(BakeAoParams {
            quality: AoQuality::Low,
            source,
            ..BakeAoParams::default()
        }));
        assert!(
            shaded.iter().all(|&color| color == authored),
            "{source:?}: {shaded:?}"
        );
    }
}

/// An AO bake into alpha, over the mesh `source` names.
fn ao(source: BakeSource) -> OpKind {
    OpKind::BakeAo(BakeAoParams {
        quality: AoQuality::Low,
        target: AoTarget::Alpha,
        source,
        ..BakeAoParams::default()
    })
}

#[test]
fn ao_from_the_original_is_what_the_original_got() {
    let Some(model) = part() else {
        return;
    };
    let original = baked(&model, ao(BakeSource::Level));
    let levels = common::run(&model, &stack(ao(BakeSource::Original)));
    assert!(levels.warnings.is_empty(), "{:?}", levels.warnings);
    let (shared, differ) = agreement(&original, &levels, 3);
    assert!(shared > 100, "the levels kept vertices: {shared}");
    assert_eq!(differ, 0, "{differ} of {shared} kept vertices disagree");

    // Baked on each level, the same vertices differ: each level occludes itself.
    let own = common::run(&model, &stack(ao(BakeSource::Level)));
    let (_, differ_own) = agreement(&original, &own, 3);
    assert!(
        differ_own > 0,
        "a level-by-level bake differs from the original's"
    );
}

/// A box standing on a floor: at its foot a side, open to half the sky, shares
/// its corners with the underside, which sees nothing.
#[test]
fn a_hard_edge_keeps_a_value_for_each_of_its_faces() {
    let model = common::boxes(&[
        (
            "Floor",
            &[(Vec3::new(-2.0, -0.1, -2.0), Vec3::new(2.0, 0.0, 2.0))],
        ),
        (
            "Box",
            &[(Vec3::new(-0.5, 0.0, -0.5), Vec3::new(0.5, 1.0, 0.5))],
        ),
    ]);
    let own = baked(&model, ao(BakeSource::Level));
    let carried = baked(&model, ao(BakeSource::Original));
    // The box is the second object: its foot, by which way each corner faces.
    let foot = |normal_y: f32| -> Vec<f32> {
        carried.vertices[24..]
            .iter()
            .filter(|vertex| vertex.position.y == 0.0 && vertex.normal.y == normal_y)
            .map(|vertex| vertex.vertex_color.w)
            .collect()
    };
    let (sides, underside) = (foot(0.0), foot(-1.0));
    assert_eq!((sides.len(), underside.len()), (8, 4));
    assert!(
        sides.iter().all(|value| (0.3..0.7).contains(value)),
        "a side sees half the sky at its foot: {sides:?}"
    );
    assert_eq!(underside, [0.0; 4], "the underside sees nothing");
    assert_eq!(
        values(&carried, 3),
        values(&own, 3),
        "nothing was simplified, so the two bakes are one"
    );
}

/// The two sides of a thin wall, on a surface whose vertices are on neither: a
/// pipe is open outside and shaded inside, however coarsely it was rebuilt.
#[test]
fn a_rebuilt_thin_wall_keeps_its_sides_apart() {
    let pipe = shapes::pipe(0.03);
    let mut stack = OptStack::default();
    stack.push_op(OpKind::Remesh(RemeshParams {
        ratio: 0.25,
        ..RemeshParams::default()
    }));
    stack.push_op(ao(BakeSource::Original));
    let result = common::run(&pipe, &stack);
    let (mut sides, mut astray) = (0, 0);
    for vertex in &result.lods[0].model.vertices {
        let outward = Vec3::new(vertex.position.x, 0.0, vertex.position.z).normalize();
        let facing = vertex.normal.dot(outward);
        if facing.abs() < 0.9 {
            continue;
        }
        sides += 1;
        let open = vertex.vertex_color.w > 0.9;
        astray += usize::from(open != (facing > 0.0));
    }
    assert!(sides > 1000, "the pipe was rebuilt: {sides}");
    assert!(
        astray * 100 < sides,
        "{astray} of {sides} vertices have the other side's shade"
    );
}
