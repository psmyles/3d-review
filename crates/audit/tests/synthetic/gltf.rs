//! A glTF file read as what it is: a format that copies a point for every normal
//! and UV on it, says outright what each part has, and settles the scene's unit
//! and axes itself.

use super::*;
use review_audit::Skip;
use serde_json::json;

fn status(model: &ModelData, rule: RuleId) -> Status {
    audit_one(model, rule, |_| {}).result(rule).unwrap().status
}

/// The same cube saved both ways has the same twelve hard edges. Asked of its
/// vertices, the glTF one is six sheets that touch nowhere.
#[test]
fn a_cube_has_its_hard_edges_in_either_format() {
    let fbx = build(vec![mesh_node("Cube")], cube(0, [0.0, 0.0, 0.0]));
    let gltf = as_gltf(fbx.clone());
    assert_eq!(
        gltf.stats.vertex_count, 24,
        "a corner of the cube is there 3 times"
    );
    for model in [&fbx, &gltf] {
        let report = audit_one(model, RuleId::HardEdges, |profile| {
            set_param(
                profile,
                RuleId::HardEdges,
                "max_ratio",
                ParamValue::Number(0.0),
            );
        });
        assert_eq!(total(&report, RuleId::HardEdges), 12);
        for rule in [RuleId::NonManifoldEdges, RuleId::DuplicateVertices] {
            assert_eq!(total(&audit_one(model, rule, |_| {}), rule), 0);
        }
    }
}

/// Two sheets back to back, as leaves and flags are made, share every edge and
/// all their points. Neither a hard border nor more faces on an edge than it can
/// have. A fin on a surface is, in this format too.
#[test]
fn a_leaf_with_two_sides_is_not_a_broken_mesh() {
    let mut back = quad(0, [0.0, 0.0, 0.0]);
    back.corners.reverse();
    let right = quad(0, [1.0, 0.0, 0.0]);
    let mut right_back = quad(0, [1.0, 0.0, 0.0]);
    right_back.corners.reverse();
    let leaf = as_gltf(build(
        vec![mesh_node("Leaf")],
        vec![quad(0, [0.0, 0.0, 0.0]), right, back, right_back],
    ));
    for rule in [RuleId::NonManifoldEdges, RuleId::HardEdges] {
        assert_eq!(status(&leaf, rule), Status::Pass, "{}", rule.as_str());
    }

    let fin = face(
        0,
        &[
            ([1.0, 0.0, 0.0], [0.0, 0.0]),
            ([1.0, 1.0, 0.0], [1.0, 0.0]),
            ([1.0, 1.0, 1.0], [1.0, 1.0]),
            ([1.0, 0.0, 1.0], [0.0, 1.0]),
        ],
    );
    let finned = as_gltf(build(
        vec![mesh_node("Plate")],
        vec![quad(0, [0.0, 0.0, 0.0]), quad(0, [1.0, 0.0, 0.0]), fin],
    ));
    let report = audit_one(&finned, RuleId::NonManifoldEdges, |_| {});
    assert_eq!(total(&report, RuleId::NonManifoldEdges), 1);
}

/// What a part has is read from its own primitives. No capture is needed, and one
/// primitive without normals leaves the part without them.
#[test]
fn what_a_part_has_is_read_from_the_file() {
    let whole = as_gltf(build(
        vec![mesh_node("A"), mesh_node("B")],
        vec![
            quad(0, [0.0, 0.0, 0.0]),
            quad(0, [2.0, 0.0, 0.0]),
            quad(1, [4.0, 0.0, 0.0]),
        ],
    ));
    for rule in [RuleId::MissingNormals, RuleId::UvMissing] {
        assert_eq!(status(&whole, rule), Status::Pass, "{}", rule.as_str());
    }
    let missing =
        |model: &ModelData, rule: RuleId| offending_nodes(&audit_one(model, rule, |_| {}), rule);
    assert_eq!(missing(&whole, RuleId::MissingTangents), [0, 1]);
    assert_eq!(missing(&whole, RuleId::LightmapMissing), [0, 1]);

    let mut partly = whole.clone();
    let vertices = &mut partly.gltf.as_mut().unwrap().vertices;
    vertices.normals[4..8].fill(None);
    vertices.uvs[0][8..].fill(None);
    assert_eq!(missing(&partly, RuleId::MissingNormals), [0]);
    assert_eq!(missing(&partly, RuleId::UvMissing), [1]);
}

/// The points no triangle uses, by their own number within the part and where
/// they are in the scene.
#[test]
fn loose_points_are_numbered_within_their_part() {
    let mut model = as_gltf(build(
        vec![mesh_node("A"), mesh_node("B")],
        vec![quad(0, [0.0, 0.0, 0.0]), quad(1, [4.0, 0.0, 0.0])],
    ));
    model.nodes[1].transform = Mat4::from_translation(Vec3::new(0.0, 10.0, 0.0));
    model.nodes[1].source_vertex_count += 1;
    model.stats.vertex_count += 1;
    let gltf = model.gltf.as_mut().unwrap();
    gltf.vertices.positions.push(Vec3::new(1.0, 2.0, 3.0));
    gltf.vertices.normals.push(None);
    gltf.vertices.tangents.push(None);
    gltf.vertices.uvs[0].push(None);
    gltf.vertices.colored.push(false);

    let profile = AuditProfile::builtin(Engine::Generic);
    let input = AuditInput {
        model: &model,
        extras: None,
    };
    let report = run(input, &profile, None, RunOptions::default()).unwrap();
    assert_eq!(offending_nodes(&report, RuleId::IsolatedVertices), [1]);
    let json = review_audit::report::to_value(
        &report,
        &model,
        None,
        &profile,
        &review_audit::report::ReportSource::default(),
    )
    .unwrap();
    let loose = json["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|result| result["rule"] == "geometry.isolated_vertices")
        .unwrap();
    assert_eq!(
        loose["offenders"][0]["elements"]["points"],
        json!([{ "position": [1.0, 12.0, 3.0], "id": 4 }])
    );
    assert_eq!(json["source"]["up_axis"], json!("positive_y"));
}

#[test]
fn what_the_format_settles_is_not_asked() {
    let mut model = as_gltf(build(vec![mesh_node("A")], vec![quad(0, [0.0, 0.0, 0.0])]));
    for rule in [RuleId::Unit, RuleId::UpAxis] {
        assert_eq!(
            status(&model, rule),
            Status::NotEvaluated(Skip::FixedByFormat)
        );
    }
    // The file says a mesh is skinned even though its weights are not read, and
    // "no skin" would say otherwise.
    let skin_rules = [
        RuleId::Influences,
        RuleId::UnnormalizedWeights,
        RuleId::BonesPerMesh,
        RuleId::UnusedBones,
        RuleId::BindPoseMismatch,
    ];
    for rule in skin_rules {
        assert_eq!(status(&model, rule), Status::NotEvaluated(Skip::NoSkin));
    }
    model.gltf.as_mut().unwrap().nodes[0].skinned = true;
    for rule in skin_rules {
        assert_eq!(
            status(&model, rule),
            Status::NotEvaluated(Skip::SkinNotRead)
        );
    }
}
