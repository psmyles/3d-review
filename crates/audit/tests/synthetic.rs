//! One small hand-built model per rule: each test builds exactly the defect a
//! rule exists for (and, where it matters, the look-alike it must not flag) and
//! checks what the audit reports.

use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use review_audit::{
    AuditInput, AuditProfile, AuditReport, ElementSet, Engine, Measured, ParamValue, RuleId,
    RunOptions, Status, run,
};
use review_model::{
    LocalTransform, ModelData, NodeKind, SceneNode, SkinCluster, SkinData, SourceExtras,
    TopologyFace, Vertex,
};

/// One polygon: its owning node and its corners as (position, uv).
struct Face {
    node: u32,
    corners: Vec<(Vec3, Vec2)>,
}

fn face(node: u32, corners: &[([f32; 3], [f32; 2])]) -> Face {
    Face {
        node,
        corners: corners
            .iter()
            .map(|&(p, uv)| (Vec3::from_array(p), Vec2::from_array(uv)))
            .collect(),
    }
}

/// A corner-split model the way import builds one: one render vertex per face
/// corner, fan-triangulated polygons, logical vertices shared by position
/// within a node, and flat normals from each face's winding.
fn build(nodes: Vec<SceneNode>, faces: Vec<Face>) -> ModelData {
    let mut model = ModelData {
        nodes,
        ..Default::default()
    };
    let mut logical_of: std::collections::HashMap<(u32, [u32; 3]), u32> = Default::default();
    for face in &faces {
        let positions: Vec<Vec3> = face.corners.iter().map(|c| c.0).collect();
        let normal = (positions[1] - positions[0])
            .cross(positions[2] - positions[0])
            .normalize_or_zero();
        let first = model.vertices.len() as u32;
        for &(position, uv) in &face.corners {
            model.vertices.push(Vertex {
                position,
                normal,
                uv,
                tangent: Vec4::new(1.0, 0.0, 0.0, 1.0),
                vertex_color: Vec4::ONE,
            });
            let key = (face.node, position.to_array().map(f32::to_bits));
            let next = logical_of.len() as u32;
            model
                .corner_to_logical
                .push(*logical_of.entry(key).or_insert(next));
        }
        let face_index = model.faces.len() as u32;
        model.faces.push(TopologyFace {
            first_index: first,
            index_count: face.corners.len() as u32,
        });
        for i in 1..face.corners.len() as u32 - 1 {
            model.indices.extend([first, first + i, first + i + 1]);
            model.triangles.to_face.push(face_index);
            model.triangles.material.push(0);
            model.triangles.node.push(face.node);
        }
    }
    model.stats.vertex_count = logical_of.len();
    model.stats.triangle_count = model.indices.len() / 3;
    model.stats.polygon_count = model.faces.len();
    model.stats.uv_set_count = 1;
    model.stats.source_unit_meters = 1.0;
    model.recompute_bounds();
    model
}

fn mesh_node(name: &str) -> SceneNode {
    SceneNode {
        name: name.to_owned(),
        kind: NodeKind::Mesh,
        mesh_part: Some(0),
        ..Default::default()
    }
}

fn quad(node: u32, origin: [f32; 3]) -> Face {
    let [x, y, z] = origin;
    face(
        node,
        &[
            ([x, y, z], [0.0, 0.0]),
            ([x + 1.0, y, z], [1.0, 0.0]),
            ([x + 1.0, y + 1.0, z], [1.0, 1.0]),
            ([x, y + 1.0, z], [0.0, 1.0]),
        ],
    )
}

/// Audit `model` with only `rule` switched on (everything else off), so each
/// test reads one result.
fn audit_one(
    model: &ModelData,
    rule: RuleId,
    tweak: impl FnOnce(&mut AuditProfile),
) -> AuditReport {
    audit_one_with(model, None, rule, tweak)
}

/// [`audit_one`], with the source properties a load would capture.
fn audit_one_with(
    model: &ModelData,
    extras: Option<&SourceExtras>,
    rule: RuleId,
    tweak: impl FnOnce(&mut AuditProfile),
) -> AuditReport {
    let mut profile = AuditProfile::builtin(Engine::Generic);
    for config in profile.rules.values_mut() {
        config.enabled = false;
    }
    profile.rules.get_mut(&rule).unwrap().enabled = true;
    tweak(&mut profile);
    run(
        AuditInput { model, extras },
        &profile,
        None,
        RunOptions::default(),
    )
    .unwrap()
}

/// Source properties for `model` with nothing on its nodes but the geometric
/// transform `geometric` gives each.
fn extras_with_geometric(model: &ModelData, geometric: impl Fn(usize) -> Mat4) -> SourceExtras {
    use review_model::extras::{
        Application, CoordinateAxis, InheritMode, NodeExtras, RotationOrder, SceneExtras, SnapMode,
        Synthetic, TimeMode, TimeProtocol,
    };
    SourceExtras {
        scene: SceneExtras {
            creator: String::new(),
            filename: String::new(),
            original_file_path: String::new(),
            version: 7700,
            ascii: false,
            original_application: Application::default(),
            latest_application: Application::default(),
            scene_props: Vec::new(),
            settings_props: Vec::new(),
            axes: [CoordinateAxis::Unknown; 3],
            original_axis_up: CoordinateAxis::Unknown,
            unit_meters: 1.0,
            original_unit_meters: 1.0,
            frames_per_second: 30.0,
            ambient_color: Vec3::ZERO,
            default_camera: String::new(),
            time_mode: TimeMode::Fps30,
            time_protocol: TimeProtocol::Default,
            snap_mode: SnapMode::None,
        },
        nodes: (0..model.nodes.len())
            .map(|index| NodeExtras {
                props: Vec::new(),
                rotation_order: RotationOrder::Xyz,
                inherit_mode: InheritMode::Normal,
                original_inherit_mode: InheritMode::Normal,
                geometry_to_node: geometric(index),
                synthetic: Synthetic::None,
                visible: true,
                attribute: None,
            })
            .collect(),
        materials: Vec::new(),
        textures: Vec::new(),
        videos: Vec::new(),
        meshes: Vec::new(),
        poses: Vec::new(),
        display_layers: Vec::new(),
        selection_sets: Vec::new(),
        anim_layers: Vec::new(),
        animations: Vec::new(),
    }
}

fn total(report: &AuditReport, rule: RuleId) -> u64 {
    let result = report.result(rule).unwrap();
    assert!(
        matches!(result.status, Status::Pass | Status::Fail),
        "{} did not run: {:?}",
        rule.as_str(),
        result.status
    );
    result.total
}

#[test]
fn degenerate_triangles_are_found_and_healthy_ones_are_not() {
    let model = build(
        vec![mesh_node("M")],
        vec![
            quad(0, [0.0, 0.0, 0.0]),
            // Three collinear points.
            face(
                0,
                &[
                    ([0.0, 3.0, 0.0], [0.0, 0.0]),
                    ([1.0, 3.0, 0.0], [0.5, 0.0]),
                    ([2.0, 3.0, 0.0], [1.0, 0.0]),
                ],
            ),
        ],
    );
    assert_eq!(
        total(
            &audit_one(&model, RuleId::DegenerateTriangles, |_| {}),
            RuleId::DegenerateTriangles
        ),
        1
    );
}

#[test]
fn a_fin_is_a_non_manifold_edge() {
    let base = [
        quad(0, [0.0, 0.0, 0.0]),
        // Shares the quad's edge (1,0,0)-(1,1,0).
        face(
            0,
            &[
                ([1.0, 0.0, 0.0], [0.0, 0.0]),
                ([2.0, 0.0, 0.0], [1.0, 0.0]),
                ([2.0, 1.0, 0.0], [1.0, 1.0]),
                ([1.0, 1.0, 0.0], [0.0, 1.0]),
            ],
        ),
    ];
    let manifold = build(vec![mesh_node("M")], base.into_iter().collect());
    assert_eq!(
        total(
            &audit_one(&manifold, RuleId::NonManifoldEdges, |_| {}),
            RuleId::NonManifoldEdges
        ),
        0
    );

    let mut faces: Vec<Face> = vec![
        quad(0, [0.0, 0.0, 0.0]),
        face(
            0,
            &[
                ([1.0, 0.0, 0.0], [0.0, 0.0]),
                ([2.0, 0.0, 0.0], [1.0, 0.0]),
                ([2.0, 1.0, 0.0], [1.0, 1.0]),
                ([1.0, 1.0, 0.0], [0.0, 1.0]),
            ],
        ),
    ];
    // A third face standing on the same edge.
    faces.push(face(
        0,
        &[
            ([1.0, 1.0, 0.0], [0.0, 0.0]),
            ([1.0, 0.0, 0.0], [1.0, 0.0]),
            ([1.0, 0.0, 1.0], [1.0, 1.0]),
        ],
    ));
    let fin = build(vec![mesh_node("M")], faces);
    let report = audit_one(&fin, RuleId::NonManifoldEdges, |_| {});
    assert_eq!(total(&report, RuleId::NonManifoldEdges), 1);
    let offender = &report.result(RuleId::NonManifoldEdges).unwrap().offenders[0];
    assert!(matches!(&offender.elements, ElementSet::Edges(edges) if edges.len() == 1));
}

#[test]
fn coincident_unwelded_points_are_duplicates() {
    // Two quads side by side whose shared edge is two separate control points
    // each — what an unwelded mesh looks like.
    let mut model = build(
        vec![mesh_node("M")],
        vec![quad(0, [0.0, 0.0, 0.0]), quad(0, [1.0, 0.0, 0.0])],
    );
    // Split the logical ids of the second quad entirely.
    let offset = 100;
    for logical in &mut model.corner_to_logical[4..] {
        *logical += offset;
    }
    model.stats.vertex_count += offset as usize;
    let report = audit_one(&model, RuleId::DuplicateVertices, |_| {});
    assert_eq!(
        total(&report, RuleId::DuplicateVertices),
        4,
        "both ends of the seam, on both sides"
    );
}

/// The headline figure is reported beside the bound it broke: the whole file
/// against the file's budget, or the largest part against the per-part one -
/// never the file's total beside the per-part bound, which reads as one part
/// that big.
#[test]
fn a_triangle_budget_names_the_bound_it_broke() {
    let model = build(
        vec![mesh_node("A"), mesh_node("B")],
        vec![
            quad(0, [0.0, 0.0, 0.0]),
            quad(0, [1.0, 0.0, 0.0]),
            quad(1, [0.0, 2.0, 0.0]),
        ],
    );
    let budget = |per_object: f64, total: f64| {
        let report = audit_one(&model, RuleId::TriangleBudget, |profile| {
            let params = &mut profile
                .rules
                .get_mut(&RuleId::TriangleBudget)
                .unwrap()
                .params;
            params.insert("max_per_object".into(), ParamValue::Number(per_object));
            params.insert("max_total".into(), ParamValue::Number(total));
        });
        report.result(RuleId::TriangleBudget).unwrap().clone()
    };
    let count = |n: u64| review_audit::Measured::Count(n);

    // Only the file is over: 6 triangles against a budget of 5.
    let file = budget(100.0, 5.0);
    assert_eq!(file.status, Status::Fail);
    assert_eq!(file.measured, Some(count(6)));
    assert_eq!(file.threshold, review_audit::Threshold::Max(count(5)));

    // Only a part is over: A's 4 triangles against 3 a part.
    let part = budget(3.0, 100.0);
    assert_eq!(part.measured, Some(count(4)));
    assert_eq!(part.threshold, review_audit::Threshold::Max(count(3)));

    // Both: the file's figure leads, so it is the file's bound beside it.
    let both = budget(3.0, 5.0);
    assert_eq!(both.measured, Some(count(6)));
    assert_eq!(both.threshold, review_audit::Threshold::Max(count(5)));
    assert_eq!(both.offenders.len(), 2, "the file, then part A");
}

/// A 1 m square of `n` x `n` quads on `node`, its corner at `origin`.
fn grid(node: u32, origin: [f32; 3], n: usize) -> Vec<Face> {
    let step = 1.0 / n as f32;
    let [x, y, z] = origin;
    (0..n * n)
        .map(|i| {
            let (u, v) = ((i % n) as f32 * step, (i / n) as f32 * step);
            let corner = |du: f32, dv: f32| ([x + u + du, y + v + dv, z], [u + du, v + dv]);
            face(
                node,
                &[
                    corner(0.0, 0.0),
                    corner(step, 0.0),
                    corner(step, step),
                    corner(0.0, step),
                ],
            )
        })
        .collect()
}

/// A part too dense even at full screen belongs to Too dense for its size —
/// but while that rule is off, Needs a LOD reports it rather than passing it.
#[test]
fn needs_a_lod_takes_over_too_dense_parts_while_that_rule_is_off() {
    // At a 120 px screen and the default 10 px², a 1 m square of n x n quads
    // switches at S = (√2 / 120)·√(40·n²): about 0.37 for n = 5 (needs a
    // LOD) and 1.49 for n = 20 (too dense).
    let mut faces = grid(0, [0.0, 0.0, 0.0], 5);
    faces.extend(grid(1, [3.0, 0.0, 0.0], 20));
    let model = build(vec![mesh_node("Light"), mesh_node("Dense")], faces);
    let profile = |reduce: bool| {
        let mut profile = AuditProfile::builtin(Engine::Generic);
        for (rule, config) in &mut profile.rules {
            config.enabled =
                *rule == RuleId::TriangleLod || (reduce && *rule == RuleId::TriangleReduce);
        }
        profile
            .rules
            .get_mut(&RuleId::TriangleLod)
            .unwrap()
            .params
            .insert("screen_height".into(), ParamValue::Number(120.0));
        profile
    };
    let audit = |profile: &AuditProfile, reuse: Option<&AuditReport>| {
        let input = AuditInput {
            model: &model,
            extras: None,
        };
        run(input, profile, reuse, RunOptions::default()).unwrap()
    };
    let nodes = |report: &AuditReport, rule: RuleId| -> Vec<Option<u32>> {
        let result = report.result(rule).unwrap();
        result
            .offenders
            .iter()
            .map(|offender| offender.node)
            .collect()
    };

    let both = audit(&profile(true), None);
    assert_eq!(nodes(&both, RuleId::TriangleLod), [Some(0)]);
    assert_eq!(nodes(&both, RuleId::TriangleReduce), [Some(1)]);

    let lod_only = audit(&profile(false), None);
    assert_eq!(nodes(&lod_only, RuleId::TriangleLod), [Some(0), Some(1)]);

    // Switching the reduce rule off re-measures the LOD rule rather than
    // reusing its narrower result, and switching it back narrows it again.
    let reused = audit(&profile(false), Some(&both));
    assert_eq!(nodes(&reused, RuleId::TriangleLod), [Some(0), Some(1)]);
    let restored = audit(&profile(true), Some(&reused));
    assert_eq!(nodes(&restored, RuleId::TriangleLod), [Some(0)]);
}

#[test]
fn ngons_are_counted_by_polygon() {
    let pentagon = face(
        0,
        &[
            ([0.0, 0.0, 0.0], [0.0, 0.0]),
            ([1.0, 0.0, 0.0], [1.0, 0.0]),
            ([1.5, 0.8, 0.0], [1.0, 0.5]),
            ([0.5, 1.5, 0.0], [0.5, 1.0]),
            ([-0.5, 0.8, 0.0], [0.0, 0.5]),
        ],
    );
    let model = build(
        vec![mesh_node("M")],
        vec![pentagon, quad(0, [3.0, 0.0, 0.0])],
    );
    let report = audit_one(&model, RuleId::Ngons, |_| {});
    let result = report.result(RuleId::Ngons).unwrap();
    assert_eq!(result.total, 1, "one polygon");
    assert!(matches!(&result.offenders[0].elements, ElementSet::Triangles(set) if set.len() == 3));
}

/// The model's faces are wound in the world, so whether an object's transform
/// mirrors makes no difference to which of them are inside out.
#[test]
fn a_flipped_face_is_inverted_whether_or_not_its_object_is_mirrored() {
    let inverted = |model: &ModelData| {
        total(
            &audit_one(model, RuleId::InvertedNormals, |_| {}),
            RuleId::InvertedNormals,
        )
    };
    let healthy = build(vec![mesh_node("M")], vec![quad(0, [0.0, 0.0, 0.0])]);
    let mut flipped = healthy.clone();
    for vertex in &mut flipped.vertices {
        vertex.normal = -vertex.normal;
    }
    assert_eq!(inverted(&healthy), 0);
    assert_eq!(inverted(&flipped), 1);

    for model in [&healthy, &flipped] {
        let mut mirrored = model.clone();
        mirrored.nodes[0].transform = Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0));
        assert_eq!(inverted(&mirrored), inverted(model));
    }
}

/// An object mirrored by its transform is reported for that, not for its UVs:
/// the same unwrap on the same mesh is no more flipped than it was.
#[test]
fn mirroring_an_object_does_not_flip_its_uvs() {
    let flipped = |model: &ModelData| {
        total(
            &audit_one(model, RuleId::UvFlipped, |_| {}),
            RuleId::UvFlipped,
        )
    };
    let mut model = build(vec![mesh_node("M")], vec![quad(0, [0.0, 0.0, 0.0])]);
    assert_eq!(flipped(&model), 0);

    // As import hands over a mirroring node: the corners moved, and each face
    // turned back the right way out.
    let mirror = Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0));
    model.nodes[0].transform = mirror;
    for vertex in &mut model.vertices {
        vertex.position = mirror.transform_point3(vertex.position);
    }
    for corners in model.indices.as_chunks_mut::<3>().0 {
        corners.swap(1, 2);
    }
    assert_eq!(
        flipped(&model),
        0,
        "the mesh is unwrapped the right way round"
    );

    for vertex in &mut model.vertices {
        vertex.uv.x = 1.0 - vertex.uv.x;
    }
    assert_eq!(flipped(&model), 2, "and here its UVs really are mirrored");
}

#[test]
fn uv_overlap_and_flipped_islands() {
    // Two separate quads on the same UVs: they overlap.
    let stacked = build(
        vec![mesh_node("M")],
        vec![quad(0, [0.0, 0.0, 0.0]), quad(0, [5.0, 0.0, 0.0])],
    );
    let report = audit_one(&stacked, RuleId::UvOverlap, |profile| {
        profile
            .rules
            .get_mut(&RuleId::UvOverlap)
            .unwrap()
            .params
            .insert("resolution".into(), ParamValue::Number(32.0));
    });
    assert_eq!(
        total(&report, RuleId::UvOverlap),
        4,
        "every triangle of both quads"
    );
    assert_eq!(
        total(
            &audit_one(&stacked, RuleId::UvFlipped, |_| {}),
            RuleId::UvFlipped
        ),
        0
    );

    // Mirror one quad's UVs: one island is flipped.
    let mut mirrored = stacked.clone();
    for vertex in &mut mirrored.vertices[4..] {
        vertex.uv.x = 1.0 - vertex.uv.x;
    }
    assert_eq!(
        total(
            &audit_one(&mirrored, RuleId::UvFlipped, |_| {}),
            RuleId::UvFlipped
        ),
        2
    );
}

/// The padding is a distance in the lightmap's pixels, not a count of
/// anything.
#[test]
fn lightmap_padding_is_judged_in_pixels() {
    let mut model = build(vec![mesh_node("M")], vec![quad(0, [0.0, 0.0, 0.0])]);
    model.stats.uv_set_count = 2;
    let report = audit_one(&model, RuleId::LightmapPadding, |_| {});
    let result = report.result(RuleId::LightmapPadding).unwrap();
    assert_eq!(result.status, Status::Pass);
    assert_eq!(
        result.threshold,
        review_audit::Threshold::Min(review_audit::Measured::Pixels(2.0))
    );
}

#[test]
fn uvs_outside_the_tile() {
    let mut model = build(vec![mesh_node("M")], vec![quad(0, [0.0, 0.0, 0.0])]);
    model.vertices[2].uv = Vec2::new(1.5, 1.0);
    // Corner 2 is shared by both triangles of the fan.
    assert_eq!(
        total(
            &audit_one(&model, RuleId::UvOutOfRange, |_| {}),
            RuleId::UvOutOfRange
        ),
        2
    );
}

fn skinned(weights: &[(u32, f32)]) -> ModelData {
    let mut nodes = vec![mesh_node("Body")];
    for bone in 0..9 {
        nodes.push(SceneNode {
            name: format!("Bone{bone}"),
            kind: NodeKind::Bone,
            parent: (bone > 0).then_some(bone),
            ..Default::default()
        });
    }
    let mut model = build(nodes, vec![quad(0, [0.0, 0.0, 0.0])]);
    let logical = model.stats.vertex_count;
    let clusters: Vec<SkinCluster> = (1..10)
        .map(|bone| SkinCluster {
            bone,
            mesh_node: 0,
            world_to_bone_bind: Mat4::IDENTITY,
            mesh_node_to_bone: Mat4::IDENTITY,
            bind_to_world: Mat4::IDENTITY,
            name: String::new(),
        })
        .collect();
    let mut skin = SkinData {
        clusters,
        ..Default::default()
    };
    skin.offsets.push(0);
    for vertex in 0..logical {
        // Vertex 0 gets every listed weight; the rest ride bone 1 fully.
        let row: Vec<(u32, f32)> = if vertex == 0 {
            weights.to_vec()
        } else {
            vec![(1, 1.0)]
        };
        for (bone, weight) in row {
            skin.bones.push(bone);
            skin.weights.push(weight);
            skin.influence_cluster.push(bone - 1);
        }
        skin.offsets.push(skin.bones.len() as u32);
    }
    model.skin = Some(skin);
    model
}

#[test]
fn too_many_and_unnormalized_influences() {
    let nine: Vec<(u32, f32)> = (1..10).map(|bone| (bone, 1.0 / 9.0)).collect();
    let model = skinned(&nine);
    let report = audit_one(&model, RuleId::Influences, |profile| {
        profile
            .rules
            .get_mut(&RuleId::Influences)
            .unwrap()
            .params
            .insert("max".into(), ParamValue::Number(8.0));
    });
    assert_eq!(total(&report, RuleId::Influences), 1);
    assert_eq!(
        total(
            &audit_one(&model, RuleId::UnnormalizedWeights, |_| {}),
            RuleId::UnnormalizedWeights
        ),
        0
    );

    let heavy = skinned(&[(1, 0.7), (2, 0.7)]);
    assert_eq!(
        total(
            &audit_one(&heavy, RuleId::UnnormalizedWeights, |_| {}),
            RuleId::UnnormalizedWeights
        ),
        1
    );
}

#[test]
fn unused_bones_are_the_unweighted_leaves() {
    // Bones 1..=9 in a chain; only bone 1 and bone 2 carry weight, so 3..=9
    // are unused (each has no weighted bone below it).
    let model = skinned(&[(1, 0.5), (2, 0.5)]);
    assert_eq!(
        total(
            &audit_one(&model, RuleId::UnusedBones, |_| {}),
            RuleId::UnusedBones
        ),
        7
    );
}

fn named(names: &[(&str, NodeKind, Option<usize>)]) -> ModelData {
    ModelData {
        nodes: names
            .iter()
            .map(|&(name, kind, parent)| SceneNode {
                name: name.to_owned(),
                kind,
                parent,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

#[test]
fn lod_chains_with_gaps_or_a_bare_base() {
    let ok = named(&[
        ("Wall_LOD0", NodeKind::Mesh, None),
        ("Wall_LOD1", NodeKind::Mesh, None),
    ]);
    assert_eq!(
        total(
            &audit_one(&ok, RuleId::LodSuffix, |_| {}),
            RuleId::LodSuffix
        ),
        0
    );
    let gap = named(&[
        ("Wall_LOD0", NodeKind::Mesh, None),
        ("Wall_LOD2", NodeKind::Mesh, None),
    ]);
    assert_eq!(
        total(
            &audit_one(&gap, RuleId::LodSuffix, |_| {}),
            RuleId::LodSuffix
        ),
        2
    );
    let bare = named(&[
        ("Wall", NodeKind::Mesh, None),
        ("Wall_LOD0", NodeKind::Mesh, None),
    ]);
    assert_eq!(
        total(
            &audit_one(&bare, RuleId::LodSuffix, |_| {}),
            RuleId::LodSuffix
        ),
        2
    );
}

#[test]
fn collision_meshes_must_name_a_render_mesh() {
    let model = named(&[
        ("Crate", NodeKind::Mesh, None),
        ("UCX_Crate_01", NodeKind::Mesh, None),
        ("UCX_Barrel_00", NodeKind::Mesh, None),
    ]);
    let report = audit_one(&model, RuleId::CollisionPrefix, |_| {});
    let result = report.result(RuleId::CollisionPrefix).unwrap();
    assert_eq!(result.total, 1);
    assert_eq!(result.offenders[0].node, Some(2));
}

/// A prefix written with a class or a `?` stands for as many characters as it
/// matched: `UC[XP]_*` against `UCX_Crate` names `Crate`, not `X_Crate`.
#[test]
fn a_collision_pattern_with_wildcards_in_its_prefix_strips_what_it_matched() {
    let model = named(&[
        ("Crate", NodeKind::Mesh, None),
        ("UCX_Crate_01", NodeKind::Mesh, None),
        ("UCP_Crate", NodeKind::Mesh, None),
        ("UCX_Barrel_00", NodeKind::Mesh, None),
    ]);
    for prefixes in [vec!["UC[XP]_*"], vec!["UC?_*"], vec!["U[A-Z][A-Z]_*"]] {
        let report = audit_one(&model, RuleId::CollisionPrefix, |profile| {
            profile
                .rules
                .get_mut(&RuleId::CollisionPrefix)
                .unwrap()
                .params
                .insert(
                    "prefixes".into(),
                    ParamValue::Patterns(prefixes.iter().map(|p| (*p).to_owned()).collect()),
                );
        });
        let result = report.result(RuleId::CollisionPrefix).unwrap();
        let offenders: Vec<Option<u32>> = result.offenders.iter().map(|o| o.node).collect();
        assert_eq!(
            offenders,
            [Some(3)],
            "{prefixes:?}: only the barrel names nothing"
        );
        assert_eq!(
            result.offenders[0].measured,
            Some(review_audit::Measured::Text("Barrel".into())),
            "{prefixes:?}"
        );
    }
}

#[test]
fn hierarchy_rules() {
    let model = named(&[
        ("Root", NodeKind::Empty, None),
        ("Body", NodeKind::Mesh, Some(0)),
        ("Group", NodeKind::Empty, Some(0)),
        ("SOCKET_Hand", NodeKind::Empty, Some(0)),
        ("Lamp", NodeKind::Light, Some(0)),
        ("Body", NodeKind::Mesh, None),
    ]);
    assert_eq!(
        total(
            &audit_one(&model, RuleId::EmptyNodes, |_| {}),
            RuleId::EmptyNodes
        ),
        1,
        "only Group: Root has children that render, sockets are ignored"
    );
    assert_eq!(
        total(
            &audit_one(&model, RuleId::DuplicateNames, |_| {}),
            RuleId::DuplicateNames
        ),
        2
    );
    assert_eq!(
        total(
            &audit_one(&model, RuleId::MultipleRoots, |_| {}),
            RuleId::MultipleRoots
        ),
        2
    );
    assert_eq!(
        total(
            &audit_one(&model, RuleId::LightsCameras, |_| {}),
            RuleId::LightsCameras
        ),
        1
    );
}

#[test]
fn naming_patterns_are_globs_per_kind() {
    let model = named(&[
        ("SM_Crate", NodeKind::Mesh, None),
        ("crate_lid", NodeKind::Mesh, None),
        ("bad name!", NodeKind::Empty, None),
    ]);
    let report = audit_one(&model, RuleId::NamePattern, |profile| {
        profile
            .rules
            .get_mut(&RuleId::NamePattern)
            .unwrap()
            .params
            .insert("mesh".into(), ParamValue::Patterns(vec!["SM_*".into()]));
    });
    let result = report.result(RuleId::NamePattern).unwrap();
    assert_eq!(result.offenders.len(), 1);
    assert_eq!(result.offenders[0].node, Some(1));
    assert_eq!(
        total(
            &audit_one(&model, RuleId::InvalidCharacters, |_| {}),
            RuleId::InvalidCharacters
        ),
        1
    );

    let broken = audit_one(&model, RuleId::NamePattern, |profile| {
        profile
            .rules
            .get_mut(&RuleId::NamePattern)
            .unwrap()
            .params
            .insert("mesh".into(), ParamValue::Patterns(vec!["SM_[".into()]));
    });
    assert_eq!(
        broken.result(RuleId::NamePattern).unwrap().status,
        Status::NotEvaluated(review_audit::Skip::InvalidPattern)
    );
}

#[test]
fn scale_and_mirroring() {
    let mut model = named(&[("A", NodeKind::Mesh, None), ("B", NodeKind::Mesh, Some(0))]);
    model.nodes[0].rest_local = LocalTransform {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::new(-1.0, 1.0, 1.0),
    };
    model.nodes[0].transform = model.nodes[0].rest_local.to_mat4();
    model.nodes[1].transform = model.nodes[0].transform;
    assert_eq!(
        total(&audit_one(&model, RuleId::Scale, |_| {}), RuleId::Scale),
        1
    );
    // B inherits A's mirror; only A, where it starts, is reported.
    let report = audit_one(&model, RuleId::NegativeScale, |_| {});
    let result = report.result(RuleId::NegativeScale).unwrap();
    assert_eq!(result.offenders.len(), 1);
    assert_eq!(result.offenders[0].node, Some(0));
}

#[test]
fn an_unfrozen_object_states_its_rotation_only_when_it_has_one() {
    // A is rotated 30 degrees; B has no rotation, only a geometric transform.
    let mut model = build(
        vec![mesh_node("A"), mesh_node("B")],
        vec![quad(0, [0.0, 0.0, 0.0]), quad(1, [3.0, 0.0, 0.0])],
    );
    model.nodes[0].rest_local = LocalTransform {
        translation: Vec3::ZERO,
        rotation: Quat::from_rotation_y(30f32.to_radians()),
        scale: Vec3::ONE,
    };
    let extras = extras_with_geometric(&model, |index| {
        if index == 1 {
            Mat4::from_translation(Vec3::new(0.0, 0.5, 0.0))
        } else {
            Mat4::IDENTITY
        }
    });
    let report = audit_one_with(&model, Some(&extras), RuleId::Unfrozen, |_| {});
    let result = report.result(RuleId::Unfrozen).unwrap();
    assert_eq!(result.offenders.len(), 2);
    assert_eq!(result.offenders[0].node, Some(0));
    assert!(
        matches!(result.offenders[0].measured, Some(Measured::Degrees(d)) if (d - 30.0).abs() < 0.01),
        "{:?}",
        result.offenders[0].measured
    );
    assert_eq!(result.offenders[1].node, Some(1));
    assert_eq!(
        result.offenders[1].measured, None,
        "no rotation, so no angle"
    );
}

#[test]
fn rules_that_need_source_properties_say_so() {
    let model = build(vec![mesh_node("M")], vec![quad(0, [0.0, 0.0, 0.0])]);
    let report = audit_one(&model, RuleId::MissingNormals, |_| {});
    assert_eq!(
        report.result(RuleId::MissingNormals).unwrap().status,
        Status::NotEvaluated(review_audit::Skip::SourcePropertiesUnavailable)
    );
}

#[test]
fn disabled_rules_are_not_evaluated_and_the_summary_counts_failures() {
    let model = named(&[("A", NodeKind::Light, None), ("A", NodeKind::Camera, None)]);
    let report = audit_one(&model, RuleId::LightsCameras, |profile| {
        profile
            .rules
            .get_mut(&RuleId::LightsCameras)
            .unwrap()
            .severity = review_audit::Severity::Warning;
    });
    assert_eq!(
        report.result(RuleId::Ngons).unwrap().status,
        Status::NotEvaluated(review_audit::Skip::Disabled)
    );
    assert_eq!(report.summary.attention_count(), 1);
    assert_eq!(
        report.summary.node_worst,
        vec![Some(review_audit::Severity::Warning); 2]
    );
}

#[test]
fn the_json_report_names_polygons_the_way_the_dcc_does() {
    let pentagon = face(
        0,
        &[
            ([0.0, 0.0, 0.0], [0.0, 0.0]),
            ([1.0, 0.0, 0.0], [1.0, 0.0]),
            ([1.5, 0.8, 0.0], [1.0, 0.5]),
            ([0.5, 1.5, 0.0], [0.5, 1.0]),
            ([-0.5, 0.8, 0.0], [0.0, 0.5]),
        ],
    );
    let mut model = build(
        vec![mesh_node("Crate")],
        vec![quad(0, [3.0, 0.0, 0.0]), pentagon],
    );
    model.stats.source_unit_meters = 0.01;
    let profile = AuditProfile::builtin(Engine::Generic);
    let report = run(
        AuditInput {
            model: &model,
            extras: None,
        },
        &profile,
        None,
        RunOptions::default(),
    )
    .unwrap();
    let json = review_audit::report::to_json(
        &report,
        &model,
        None,
        &profile,
        &review_audit::report::ReportSource {
            file: "crate.fbx".into(),
            generator: "test".into(),
            created_unix: 0,
        },
    )
    .unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["schema"], "3d-review.audit-report");
    assert_eq!(value["version"], 1);
    assert_eq!(value["source"]["file"], "crate.fbx");
    // A centimetre is 0.01, not the seventeen digits of the f32 widened.
    assert_eq!(value["source"]["unit_meters"], serde_json::json!(0.01));
    assert_eq!(value["source"]["up_axis"], serde_json::Value::Null);
    let ngons = value["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|result| result["rule"] == "geometry.ngons")
        .unwrap();
    assert_eq!(ngons["status"]["status"], "fail");
    // The pentagon is polygon 1 of its mesh, reported once, not per triangle.
    assert_eq!(ngons["offenders"][0]["name"], "Crate");
    assert_eq!(
        ngons["offenders"][0]["elements"]["polygons"],
        serde_json::json!([1])
    );
}

/// Set one parameter of `rule` in `profile`.
fn set_param(profile: &mut AuditProfile, rule: RuleId, key: &str, value: ParamValue) {
    profile
        .rules
        .get_mut(&rule)
        .unwrap()
        .params
        .insert(key.into(), value);
}

/// Triangle indices a rule's offenders list, across every object.
fn offending_triangles(report: &AuditReport, rule: RuleId) -> Vec<u32> {
    let mut triangles: Vec<u32> = report
        .result(rule)
        .unwrap()
        .offenders
        .iter()
        .flat_map(|offender| match &offender.elements {
            ElementSet::Triangles(set) => set.iter().collect::<Vec<u32>>(),
            _ => Vec::new(),
        })
        .collect();
    triangles.sort_unstable();
    triangles
}

#[test]
fn uv_stretch_flags_faces_stretched_past_the_limit() {
    // A square mapped to a square, and one squashed to a third of its height.
    let mut squashed = quad(0, [2.0, 0.0, 0.0]);
    for corner in &mut squashed.corners {
        corner.1.y /= 3.0;
    }
    let model = build(
        vec![mesh_node("A")],
        vec![quad(0, [0.0, 0.0, 0.0]), squashed],
    );
    let report = audit_one(&model, RuleId::UvStretch, |_| {});
    assert_eq!(offending_triangles(&report, RuleId::UvStretch), [2, 3]);
    let result = report.result(RuleId::UvStretch).unwrap();
    let Some(Measured::Ratio(worst)) = result.measured else {
        panic!("{:?}", result.measured);
    };
    assert!((worst - 3.0).abs() < 1e-3, "{worst}");
    // A limit above 3 lets it through.
    let report = audit_one(&model, RuleId::UvStretch, |profile| {
        set_param(profile, RuleId::UvStretch, "limit", ParamValue::Number(3.5));
    });
    assert_eq!(total(&report, RuleId::UvStretch), 0);
}

#[test]
fn indexed_color_wants_one_whole_index_below_the_palette_per_face() {
    let mut model = build(
        vec![mesh_node("A")],
        (0..5)
            .map(|i| quad(0, [i as f32 * 2.0, 0.0, 0.0]))
            .collect(),
    );
    // Per face (4 corners each): its corners' red channel.
    let reds: [[f32; 4]; 5] = [
        [3.0 / 255.0; 4],                                     // index 3: fine
        [3.0 / 255.0, 3.0 / 255.0, 4.0 / 255.0, 3.0 / 255.0], // corners disagree
        [0.5; 4],                                             // 127.5: between two
        [5.0 / 255.0; 4],                                     // past a palette of 4
        [(3.0f32 / 255.0 * 65535.0).round() / 65535.0; 4],    // 16-bit index 3: fine
    ];
    for (face, red) in reds.iter().enumerate() {
        for (corner, &value) in red.iter().enumerate() {
            model.vertices[face * 4 + corner].vertex_color.x = value;
        }
    }
    let report = audit_one(&model, RuleId::IndexedColor, |profile| {
        set_param(
            profile,
            RuleId::IndexedColor,
            "palette_size",
            ParamValue::Number(4.0),
        );
    });
    assert_eq!(
        offending_triangles(&report, RuleId::IndexedColor),
        [2, 3, 4, 5, 6, 7]
    );
    // Index 1 painted in sRGB and stored linear in 16 bits, as Blender writes
    // a byte color: an index only when read back through the sRGB curve.
    let painted = (review_model::color::srgb_to_linear(1.0 / 255.0) * 65535.0).round() / 65535.0;
    let mut srgb = model.clone();
    for vertex in &mut srgb.vertices {
        vertex.vertex_color.x = painted;
    }
    let indexed = |srgb_on: bool| {
        let report = audit_one(&srgb, RuleId::IndexedColor, |profile| {
            set_param(
                profile,
                RuleId::IndexedColor,
                "srgb",
                ParamValue::Flag(srgb_on),
            );
        });
        total(&report, RuleId::IndexedColor)
    };
    assert_eq!(indexed(true), 0);
    assert_eq!(indexed(false), 10);

    // The green channel is all 1.0, index 255: fine in a palette of 256.
    let report = audit_one(&model, RuleId::IndexedColor, |profile| {
        set_param(
            profile,
            RuleId::IndexedColor,
            "channel",
            ParamValue::Number(1.0),
        );
    });
    assert_eq!(total(&report, RuleId::IndexedColor), 0);
}

#[test]
fn required_extras_are_read_from_gltf_extras_and_fbx_user_properties() {
    use review_model::extras::{Prop, PropFlags, PropType};
    let mut model = named(&[
        ("Wheel", NodeKind::Mesh, None),
        ("Axle", NodeKind::Mesh, None),
        ("Bolt", NodeKind::Mesh, None),
        ("Decor", NodeKind::Mesh, None),
    ]);
    model.gltf = Some(Box::new(review_model::GltfSource {
        nodes: vec![
            review_model::GltfNode {
                extras: Some(r#"{"mass": 2.5, "joint": "hinge"}"#.into()),
                ..Default::default()
            },
            review_model::GltfNode {
                extras: Some(r#"{"mass": "heavy"}"#.into()),
                ..Default::default()
            },
            review_model::GltfNode::default(),
            review_model::GltfNode::default(),
        ],
        ..Default::default()
    }));
    let profile = |profile: &mut AuditProfile| {
        set_param(
            profile,
            RuleId::RequiredExtras,
            "objects",
            ParamValue::Patterns(vec!["Wheel".into(), "Axle".into(), "Bolt".into()]),
        );
        set_param(
            profile,
            RuleId::RequiredExtras,
            "keys",
            ParamValue::Patterns(vec!["mass:number".into(), "joint".into()]),
        );
    };
    let report = audit_one(&model, RuleId::RequiredExtras, profile);
    let result = report.result(RuleId::RequiredExtras).unwrap();
    let found: Vec<(Option<u32>, Option<Measured>)> = result
        .offenders
        .iter()
        .map(|offender| (offender.node, offender.detail.clone()))
        .collect();
    assert_eq!(
        found,
        [
            (Some(1), Some(Measured::Text("mass:number, joint".into()))),
            (Some(2), Some(Measured::Text("mass:number, joint".into()))),
        ]
    );

    // From an FBX file, the same keys as user properties.
    model.gltf = None;
    let mut extras = extras_with_geometric(&model, |_| Mat4::IDENTITY);
    let prop = |name: &str, kind: PropType| Prop {
        name: name.into(),
        kind,
        flags: PropFlags(PropFlags::USER_DEFINED),
        value_int: 0,
        value_real: [0.0; 4],
        value_str: String::new(),
        value_blob: Vec::new(),
    };
    extras.nodes[0].props = vec![
        prop("mass", PropType::Number),
        prop("joint", PropType::Text),
    ];
    extras.nodes[1].props = vec![prop("mass", PropType::Integer)];
    let report = audit_one_with(&model, Some(&extras), RuleId::RequiredExtras, profile);
    let result = report.result(RuleId::RequiredExtras).unwrap();
    let nodes: Vec<Option<u32>> = result.offenders.iter().map(|o| o.node).collect();
    assert_eq!(nodes, [Some(1), Some(2)]);

    // A type the rule does not know is a broken profile, not a finding.
    let report = audit_one(&model, RuleId::RequiredExtras, |profile| {
        set_param(
            profile,
            RuleId::RequiredExtras,
            "keys",
            ParamValue::Patterns(vec!["mass:float".into()]),
        );
    });
    assert_eq!(
        report.result(RuleId::RequiredExtras).unwrap().status,
        Status::NotEvaluated(review_audit::Skip::InvalidPattern)
    );
}

#[test]
fn collider_vertices_count_distinct_positions_of_colliders_only() {
    let mut faces = grid(0, [0.0, 0.0, 0.0], 3);
    // Offset in z, so the grid's sums round the same as at the origin.
    faces.extend(grid(1, [0.0, 0.0, 2.0], 3));
    faces.push(quad(2, [0.0, 4.0, 0.0]));
    let model = build(
        vec![
            mesh_node("Box"),
            mesh_node("Box_hull"),
            mesh_node("UCX_Box"),
        ],
        faces,
    );
    let report = audit_one(&model, RuleId::ColliderVertices, |profile| {
        set_param(
            profile,
            RuleId::ColliderVertices,
            "max",
            ParamValue::Number(8.0),
        );
    });
    let result = report.result(RuleId::ColliderVertices).unwrap();
    assert_eq!(result.offenders.len(), 1);
    assert_eq!(result.offenders[0].node, Some(1));
    assert_eq!(result.measured, Some(Measured::Count(16)));
}

#[test]
fn lod_budgets_apply_by_level_and_the_last_holds_for_the_rest() {
    let model = build(
        vec![
            mesh_node("Crate"),
            mesh_node("Crate_LOD1"),
            mesh_node("Crate_LOD4"),
        ],
        vec![
            quad(0, [0.0, 0.0, 0.0]),
            quad(0, [1.0, 0.0, 0.0]),
            quad(1, [0.0, 2.0, 0.0]),
            quad(1, [1.0, 2.0, 0.0]),
            quad(2, [0.0, 4.0, 0.0]),
        ],
    );
    let budgets = |lod0: f64, lod1: f64, lod3: f64| {
        let report = audit_one(&model, RuleId::LodBudget, |profile| {
            for (key, value) in [("lod0", lod0), ("lod1", lod1), ("lod3", lod3)] {
                set_param(profile, RuleId::LodBudget, key, ParamValue::Number(value));
            }
        });
        let result = report.result(RuleId::LodBudget).unwrap().clone();
        result.offenders.iter().map(|o| o.node).collect::<Vec<_>>()
    };
    // No budgets, no findings.
    assert!(budgets(0.0, 0.0, 0.0).is_empty());
    // Level 0 (no suffix) has 4 triangles, level 1 has 4, level 4 has 2.
    assert_eq!(budgets(3.0, 0.0, 0.0), [Some(0)]);
    assert_eq!(budgets(4.0, 3.0, 1.0), [Some(1), Some(2)]);
}
