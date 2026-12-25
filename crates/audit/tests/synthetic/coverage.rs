//! Every rule can find something. A check nobody has seen fail may be one that
//! never does.

use super::*;
use review_model::SkinCluster;
use review_model::extras::CoordinateAxis;

/// One file with something for every rule to report, and a profile that has them
/// all on.
fn everything_wrong() -> (ModelData, review_model::SourceExtras, AuditProfile) {
    // Body: a cube, and a problem per face added to it.
    let mut faces = cube(0, [0.0, 0.0, 0.0]);
    let line = [[0.0, 0.0], [0.5, 0.0], [1.0, 0.0]];
    let degenerate = [[0.0, 3.0, 0.0], [1.0, 3.0, 0.0], [2.0, 3.0, 0.0]];
    faces.push(face(0, &[0, 1, 2].map(|i| (degenerate[i], line[i]))));
    let fin = [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, -1.0, 2.0]];
    faces.push(face(0, &[0, 1, 2].map(|i| (fin[i], line[i]))));
    // A pentagon whose UVs leave the tile, run backwards and are squashed.
    faces.push(face(
        0,
        &[
            ([0.0, 5.0, 0.0], [0.0, 0.0]),
            ([1.0, 5.0, 0.0], [-3.0, 0.0]),
            ([1.0, 6.0, 0.0], [-3.0, 0.1]),
            ([0.5, 6.5, 0.0], [-1.5, 0.1]),
            ([0.0, 6.0, 0.0], [0.0, 0.1]),
        ],
    ));
    // Joined to the pentagon by eye, but by no point.
    faces.push(quad(0, [0.0, 4.0, 1.0e-6]));
    let inside_out = faces.len();
    faces.push(quad(0, [0.0, 8.0, 0.0]));
    let broken = faces.len();
    faces.push(quad(0, [0.0, 10.0, 0.0]));
    // Two parts with their triangles too close together: one for a distance, one
    // at any.
    faces.extend(grid(1, [20.0, 0.0, 0.0], 5));
    faces.extend(grid(2, [30.0, 0.0, 0.0], 20));
    faces.extend(cube(3, [40.0, 0.0, 0.0]));

    let node = |name: &str, kind: NodeKind, parent: Option<usize>| SceneNode {
        name: name.to_owned(),
        kind,
        parent,
        ..Default::default()
    };
    let mut model = build(
        vec![
            mesh_node("Body"),
            mesh_node("Wall_LOD0"),
            mesh_node("Wall_LOD2"),
            mesh_node("UCX_Barrel"),
            node("Hip", NodeKind::Bone, None),
            node("Toe", NodeKind::Bone, Some(4)),
            node("Lamp", NodeKind::Light, None),
            node("Body", NodeKind::Empty, None),
            node("bad name!", NodeKind::Empty, None),
        ],
        faces,
    );
    // The first level of a chain needs no LOD of its own while a second follows.
    model.nodes[1].name = "Wall".into();
    let corners = |model: &ModelData, face: usize| {
        let run = &model.faces[face];
        run.first_index as usize..(run.first_index + run.index_count) as usize
    };
    for corner in corners(&model, inside_out) {
        model.vertices[corner].normal *= -1.0;
    }
    let first = corners(&model, broken).start;
    model.vertices[first].position.y = f32::NAN;
    model.triangles.material[0] = 1;

    let body = &mut model.nodes[0];
    body.rest_local = LocalTransform {
        translation: Vec3::new(3.0, 0.0, 0.0),
        rotation: Quat::from_rotation_y(0.5),
        scale: Vec3::new(-2.0, 1.0, 1.0),
    };
    body.transform = body.rest_local.to_mat4();
    // Every point on five weights that add up to more than 1, held by a bone that
    // was somewhere else when they were painted.
    let mut skin = review_model::SkinData {
        clusters: vec![SkinCluster {
            bone: 4,
            mesh_node: 0,
            world_to_bone_bind: Mat4::IDENTITY,
            mesh_node_to_bone: Mat4::IDENTITY,
            bind_to_world: Mat4::from_translation(Vec3::new(0.0, 50.0, 0.0)),
            name: String::new(),
        }],
        ..Default::default()
    };
    skin.offsets.push(0);
    for _ in 0..model.stats.vertex_count {
        skin.bones.extend([4; 5]);
        skin.weights.extend([0.5; 5]);
        skin.influence_cluster.extend([0; 5]);
        skin.offsets.push(skin.bones.len() as u32);
    }
    model.skin = Some(skin);
    model.stats.source_unit_meters = 0.0254;

    let mut extras = extras_with_geometric(&model, |_| Mat4::IDENTITY);
    extras.scene.axes[1] = CoordinateAxis::PositiveX;
    let mut bare = part_extras(0, &[]);
    bare.normals_authored = false;
    bare.tangents_authored = false;
    bare.unused_vertices = vec![(7, Vec3::ONE)];
    extras.meshes = vec![bare, part_extras(1, &["UVMap"]), part_extras(2, &["UVMap"])];

    let mut profile = AuditProfile::builtin(Engine::Unreal);
    for config in profile.rules.values_mut() {
        config.enabled = true;
    }
    let number = ParamValue::Number;
    let names =
        |names: &[&str]| ParamValue::Patterns(names.iter().map(|&name| name.to_owned()).collect());
    for (rule, key, value) in [
        (RuleId::HardEdges, "max_ratio", number(0.0)),
        (RuleId::TriangleBudget, "max_per_object", number(1.0)),
        (RuleId::DrawCallBudget, "max", number(1.0)),
        (RuleId::LightmapMissing, "channel", number(0.0)),
        (RuleId::LightmapOverlap, "channel", number(0.0)),
        (RuleId::LightmapPadding, "channel", number(0.0)),
        (RuleId::LightmapOutOfRange, "channel", number(0.0)),
        (RuleId::Influences, "max", number(4.0)),
        (RuleId::BonesPerMesh, "max", number(0.0)),
        (RuleId::TexelDensity, "target", number(64.0)),
        (RuleId::TriangleLod, "screen_height", number(120.0)),
        (RuleId::NamePattern, "mesh", names(&["SM_*"])),
        (RuleId::MaterialsPerMesh, "max", number(1.0)),
        (RuleId::IndexedColor, "palette_size", number(4.0)),
        (RuleId::RequiredExtras, "objects", names(&["*"])),
        (RuleId::RequiredExtras, "keys", names(&["mass"])),
        (RuleId::ColliderVertices, "max", number(4.0)),
        (RuleId::LodBudget, "lod0", number(1.0)),
    ] {
        set_param(&mut profile, rule, key, value);
    }
    (model, extras, profile)
}

#[test]
fn every_rule_has_something_to_find() {
    let (model, extras, profile) = everything_wrong();
    let report = run(
        AuditInput {
            model: &model,
            extras: Some(&extras),
        },
        &profile,
        None,
        RunOptions::default(),
    )
    .unwrap();
    let silent: Vec<String> = report
        .results
        .iter()
        .filter(|result| !result.failed())
        .map(|result| format!("{}: {:?}", result.rule.as_str(), result.status))
        .collect();
    assert!(
        silent.is_empty(),
        "nothing in `everything_wrong` breaks these: {silent:#?}"
    );
}

/// A point that is not a number is named, with the part it breaks, and no other
/// check measures anything with it: whichever corner, axis and value it is, they
/// all say what they said without it.
#[test]
fn a_broken_point_is_named_and_spoils_nothing_else() {
    // A sheet dense enough to need a LOD, with too few pixels on it, and one
    // triangle that leans every way.
    let mut faces = grid(1, [3.0, 0.0, 0.0], 5);
    faces.push(face(
        1,
        &[
            ([3.0, 0.5, 3.5], [0.0, 0.0]),
            ([4.0, 0.0, 3.0], [1.0, 0.0]),
            ([5.0, 1.0, 4.0], [0.0, 1.0]),
        ],
    ));
    let leaning = 4 * 25;
    faces.push(quad(0, [0.0, 0.0, 0.0]));
    let clean = build(vec![mesh_node("A"), mesh_node("B")], faces);
    let mut profile = AuditProfile::builtin(Engine::Generic);
    set_param(
        &mut profile,
        RuleId::TriangleLod,
        "screen_height",
        ParamValue::Number(200.0),
    );
    set_param(
        &mut profile,
        RuleId::TexelDensity,
        "target",
        ParamValue::Number(64.0),
    );
    let audit = |model: &ModelData| {
        let input = AuditInput {
            model,
            extras: None,
        };
        run(input, &profile, None, RunOptions::default()).unwrap()
    };
    let expected = audit(&clean);
    assert_eq!(offending_nodes(&expected, RuleId::TriangleLod), [1]);
    assert_eq!(offending_nodes(&expected, RuleId::TexelDensity), [0, 1]);

    for corner in leaning..leaning + 3 {
        for axis in 0..3 {
            for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                let mut broken = clean.clone();
                broken.vertices[corner].position[axis] = value;
                let report = audit(&broken);
                let points = report.result(RuleId::InvalidPositions).unwrap();
                assert_eq!(points.severity, review_audit::Severity::Error);
                assert_eq!(points.offenders.len(), 1);
                assert_eq!(points.offenders[0].node, Some(1));
                assert_eq!(
                    points.offenders[0].elements,
                    ElementSet::Vertices(vec![corner as u32])
                );
                for (was, is) in expected.results.iter().zip(&report.results) {
                    if is.rule != RuleId::InvalidPositions {
                        assert_eq!(
                            offending_nodes(&expected, was.rule),
                            offending_nodes(&report, is.rule),
                            "{} with corner {corner}'s axis {axis} at {value}",
                            is.rule.as_str()
                        );
                    }
                }
            }
        }
    }
}
