//! Which parts of a file a rule looks at: a collision mesh is not drawn, and the
//! levels of a LOD chain are one object.

use super::*;
use review_audit::Parts;

/// An audit with every rule on, none of them limited to what a profile happens to
/// switch on.
fn audit_all(model: &ModelData, extras: Option<&review_model::SourceExtras>) -> AuditReport {
    let mut profile = AuditProfile::builtin(Engine::Unreal);
    for config in profile.rules.values_mut() {
        config.enabled = true;
    }
    for (rule, key, value) in [
        (RuleId::HardEdges, "max_ratio", 0.0),
        (RuleId::MaterialsPerMesh, "max", 1.0),
        (RuleId::LodBudget, "lod0", 1.0),
    ] {
        set_param(&mut profile, rule, key, ParamValue::Number(value));
    }
    run(
        AuditInput { model, extras },
        &profile,
        None,
        RunOptions::default(),
    )
    .unwrap()
}

/// A part with a bit of everything wrong with it that only a drawn part can have:
/// hard edges, a five-sided face, UVs that leave the tile, overlap, run backwards
/// and are stretched, two materials, and nothing on the lightmap's channel.
fn untidy(node: u32, at: f32) -> Vec<Face> {
    let mut faces = cube(node, [at, 0.0, 0.0]);
    let mut backwards = quad(node, [at, 0.0, 4.0]);
    for corner in &mut backwards.corners {
        corner.1.x = 1.0 - corner.1.x;
    }
    faces.push(backwards);
    faces.push(face(
        node,
        &[
            ([at, 3.0, 0.0], [0.0, 0.0]),
            ([at + 1.0, 3.0, 0.0], [3.0, 0.0]),
            ([at + 1.0, 4.0, 0.0], [3.0, 0.1]),
            ([at + 0.5, 4.5, 0.0], [1.5, 0.1]),
            ([at, 4.0, 0.0], [0.0, 0.1]),
        ],
    ));
    faces
}

/// The same untidy part twice, once as a crate and once as that crate's collision
/// mesh. Every rule about what is drawn has something to say about the first, and
/// nothing about the second.
#[test]
fn a_collision_mesh_is_not_judged_as_something_drawn() {
    for collision in ["UCX_Crate_01", "Crate_box"] {
        let mut faces = untidy(0, 5.0);
        faces.extend(untidy(1, 5.0));
        let mut model = build(vec![mesh_node("Crate"), mesh_node(collision)], faces);
        for node in &mut model.nodes {
            node.transform = Mat4::from_translation(Vec3::new(5.0, 0.0, 0.0));
        }
        let half = model.triangles.material.len() / 2;
        model.triangles.material[..2].fill(1);
        model.triangles.material[half..half + 2].fill(1);
        let mut extras = extras_with_geometric(&model, |_| Mat4::IDENTITY);
        extras.meshes = vec![part_extras(0, &[]), part_extras(1, &[])];
        for part in &mut extras.meshes {
            part.normals_authored = false;
            part.tangents_authored = false;
        }

        let report = audit_all(&model, Some(&extras));
        let mut spoke = Vec::new();
        for result in &report.results {
            let nodes = offending_nodes(&report, result.rule);
            if result.rule.parts() == Parts::Rendered {
                assert!(
                    !nodes.contains(&1),
                    "{collision}: {} is about what is drawn",
                    result.rule.as_str()
                );
                if nodes.contains(&0) {
                    spoke.push(result.rule);
                }
            }
        }
        for rule in [
            RuleId::Ngons,
            RuleId::MissingNormals,
            RuleId::MissingTangents,
            RuleId::HardEdges,
            RuleId::PivotOffset,
            RuleId::UvMissing,
            RuleId::UvOutOfRange,
            RuleId::UvOverlap,
            RuleId::UvFlipped,
            RuleId::LightmapMissing,
            RuleId::UvStretch,
            RuleId::LodBudget,
            RuleId::MaterialsPerMesh,
        ] {
            assert!(spoke.contains(&rule), "{} said nothing", rule.as_str());
        }
        // A rule about every part still looks at the collision mesh.
        assert_eq!(
            total(
                &audit_one(&model, RuleId::TriangleBudget, |profile| set_param(
                    profile,
                    RuleId::TriangleBudget,
                    "max_per_object",
                    ParamValue::Number(1.0)
                )),
                RuleId::TriangleBudget
            ),
            2,
            "{collision}"
        );
    }
}

/// A crate, its collision mesh and three levels of detail, side by side as an
/// exporter writes them.
fn chain() -> ModelData {
    let mut faces = Vec::new();
    for level in 0..3 {
        faces.extend(grid(level, [0.0, 0.0, 0.0], 12 - 4 * level as usize));
    }
    faces.extend(cube(3, [0.0, 0.0, 0.0]));
    build(
        vec![
            mesh_node("Crate_LOD0"),
            mesh_node("Crate_LOD1"),
            mesh_node("Crate_LOD2"),
            mesh_node("UCX_Crate"),
        ],
        faces,
    )
}

#[test]
fn a_lod_chain_and_its_collision_mesh_are_one_object() {
    let model = chain();
    let count = |rule: RuleId, key: &str, max: f64| {
        let report = audit_one(&model, rule, |profile| {
            set_param(profile, rule, key, ParamValue::Number(max));
        });
        report.result(rule).unwrap().clone()
    };
    // Two triangles a quad, and one level of 12 x 12.
    let budget = count(RuleId::TriangleBudget, "max_total", 288.0);
    assert_eq!(budget.status, Status::Pass);
    let budget = count(RuleId::TriangleBudget, "max_total", 287.0);
    assert_eq!(budget.measured, Some(Measured::Count(288)));
    let draws = count(RuleId::DrawCallBudget, "max", 1.0);
    assert_eq!(draws.status, Status::Pass);
    assert_eq!(draws.measured, Some(Measured::Count(1)));

    assert_eq!(
        total(
            &audit_one(&model, RuleId::MultipleRoots, |_| {}),
            RuleId::MultipleRoots
        ),
        0
    );
    // The levels share a texture, so their layouts lie on top of each other.
    assert_eq!(
        total(
            &audit_one(&model, RuleId::UvOverlap, |_| {}),
            RuleId::UvOverlap
        ),
        0
    );
}

/// Overlap *within* a level is still overlap.
#[test]
fn a_levels_own_layout_still_overlaps() {
    let mut faces = grid(0, [0.0, 0.0, 0.0], 2);
    faces.push(quad(1, [0.0, 0.0, 0.0]));
    faces.push(quad(1, [2.0, 0.0, 0.0]));
    let model = build(
        vec![mesh_node("Crate_LOD0"), mesh_node("Crate_LOD1")],
        faces,
    );
    let report = audit_one(&model, RuleId::UvOverlap, |_| {});
    assert_eq!(offending_nodes(&report, RuleId::UvOverlap), [1]);
}

/// A part that already switches to a LOD is not asked for one. The last of its
/// chain is, if it is still too dense for the sizes it is drawn at.
#[test]
fn only_a_part_without_a_further_lod_needs_one() {
    let audit = |names: [&str; 2]| {
        let mut faces = grid(0, [0.0, 0.0, 0.0], 6);
        faces.extend(grid(1, [0.0, 0.0, 0.0], 5));
        let model = build(names.map(mesh_node).to_vec(), faces);
        let report = audit_one(&model, RuleId::TriangleLod, |profile| {
            set_param(
                profile,
                RuleId::TriangleLod,
                "screen_height",
                ParamValue::Number(120.0),
            );
        });
        offending_nodes(&report, RuleId::TriangleLod)
    };
    assert_eq!(audit(["Crate", "Barrel"]), [0, 1]);
    assert_eq!(audit(["Crate_LOD0", "Crate_LOD1"]), [1]);
}

/// The group a chain sits in is usually called what the chain is, and a level may
/// be a group with a mesh of the same name in it.
#[test]
fn groups_are_not_levels_of_their_own() {
    let lod_suffix = |names: &[(&str, NodeKind, Option<usize>)]| {
        total(
            &audit_one(&named(names), RuleId::LodSuffix, |_| {}),
            RuleId::LodSuffix,
        )
    };
    assert_eq!(
        lod_suffix(&[
            ("Crate", NodeKind::Empty, None),
            ("Crate_LOD0", NodeKind::Mesh, Some(0)),
            ("Crate_LOD1", NodeKind::Mesh, Some(0)),
        ]),
        0
    );
    assert_eq!(
        lod_suffix(&[
            ("Crate_LOD0", NodeKind::Empty, None),
            ("Crate_LOD0", NodeKind::Mesh, Some(0)),
            ("Crate_LOD1", NodeKind::Empty, None),
            ("Crate_LOD1", NodeKind::Mesh, Some(2)),
        ]),
        0
    );
    // Two meshes that both say they are level 1 still do.
    assert_eq!(
        lod_suffix(&[
            ("Crate_LOD0", NodeKind::Mesh, None),
            ("Crate_LOD1", NodeKind::Mesh, None),
            ("Crate_LOD1", NodeKind::Mesh, None),
        ]),
        3
    );
}

/// Which parts are collision meshes is the profile's to say, so changing it
/// measures again rather than keeping what was found under the old names.
#[test]
fn renaming_the_collision_prefix_judges_the_parts_again() {
    let model = build(
        vec![mesh_node("Floor"), mesh_node("Floor_COL")],
        vec![quad(0, [0.0, 0.0, 0.0]), quad(1, [3.0, 0.0, 0.0])],
    );
    let input = AuditInput {
        model: &model,
        extras: None,
    };
    let mut profile = AuditProfile::builtin(Engine::Generic);
    let before = run(input, &profile, None, RunOptions::default()).unwrap();
    assert_eq!(total(&before, RuleId::MultipleRoots), 2);
    set_param(
        &mut profile,
        RuleId::CollisionPrefix,
        "prefixes",
        ParamValue::Patterns(vec!["*_COL".into()]),
    );
    let after = run(input, &profile, Some(&before), RunOptions::default()).unwrap();
    assert_eq!(total(&after, RuleId::MultipleRoots), 0);
    // And the report says which they were.
    let json = review_audit::report::to_value(
        &after,
        &model,
        None,
        &profile,
        &review_audit::report::ReportSource::default(),
    )
    .unwrap();
    assert_eq!(
        json["source"]["collision_meshes"],
        serde_json::json!(["Floor_COL"])
    );
}
