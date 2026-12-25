//! Convex Hull on a real part: the object it selects becomes a closed convex
//! shape of at most the vertices it is allowed, and the rest pass through.

#![cfg(has_meshopt)]

use std::collections::HashSet;

use review_model::ModelData;
use review_optimize::{HullParams, OpKind, OptStack};

mod common;
mod shapes;

/// The monkey, its one mesh node renamed `name`, or `None` when this checkout
/// cannot run the test.
fn part_named(name: &str) -> Option<ModelData> {
    let mut model = common::fixture("monkey.fbx")?;
    let node = model.triangles.node[0] as usize;
    model.nodes[node].name = name.to_owned();
    Some(model)
}

fn hull(params: HullParams) -> OptStack {
    let mut stack = OptStack::default();
    stack.push_op(OpKind::ConvexHull(params));
    stack
}

fn positions(model: &ModelData) -> HashSet<[u32; 3]> {
    model
        .vertices
        .iter()
        .map(|vertex| vertex.position.to_array().map(f32::to_bits))
        .collect()
}

#[test]
fn a_selected_object_becomes_a_hull_within_its_vertex_limit() {
    let Some(model) = part_named("part_hull") else {
        return;
    };
    let result = common::run(&model, &hull(HullParams::default()));
    assert!(result.warnings.is_empty(), "{:?}", result.warnings);
    let level = &result.lods[0].model;
    let corners = positions(level);
    assert_eq!(corners.len(), 32, "the default limit");
    // A closed convex surface of V vertices has 2V - 4 triangles.
    assert_eq!(level.indices.len() / 3, 2 * 32 - 4);
    // Every hull vertex is a point of the part, and every point of the part is
    // inside the hull or close to it (the hull is the furthest points' own).
    let source = positions(&model);
    assert!(corners.iter().all(|corner| source.contains(corner)));
    let bounds = |model: &ModelData| model.bounds.expect("bounds");
    let (part, shell) = (bounds(&model), bounds(level));
    assert!((part.size() - shell.size()).abs().max_element() < 0.02 * part.size().max_element());
}

/// The hull of a pipe is all outside, whichever way the pipe faces. Its faces
/// stand well inside the thin round wall they replace, nearer to the other side.
#[test]
fn a_hull_reads_the_side_it_stands_on() {
    let pipe = shapes::pipe(0.01);
    let turned = common::inside_out(&pipe, 0..pipe.indices.len() / 3);
    for (label, source) in [("the pipe", &pipe), ("the pipe inside out", &turned)] {
        let stack = hull(HullParams {
            objects: vec!["*".to_owned()],
            ..HullParams::default()
        });
        let result = common::run(source, &stack);
        assert!(result.warnings.is_empty(), "{label}: {:?}", result.warnings);
        let materials = &result.lods[0].model.triangles.material;
        let inner = materials.iter().filter(|&&material| material != 0).count();
        let faces = materials.len();
        assert_eq!(
            inner, 0,
            "{label}: {inner} of {faces} faces have the inner side's material"
        );
    }
}

#[test]
fn a_higher_limit_keeps_more_and_other_objects_pass_through() {
    let Some(model) = part_named("part_hull") else {
        return;
    };
    let result = common::run(
        &model,
        &hull(HullParams {
            max_vertices: 64,
            ..HullParams::default()
        }),
    );
    assert_eq!(positions(&result.lods[0].model).len(), 64);

    let Some(plain) = part_named("part") else {
        return;
    };
    let result = common::run(&plain, &hull(HullParams::default()));
    assert_eq!(
        result.lods[0].model.indices.len(),
        plain.indices.len(),
        "a name the patterns do not match is left alone"
    );
}
