//! The hand-built models the tests audit, and how they audit them.

use std::collections::HashMap;

use glam::{Mat4, Vec2, Vec3, Vec4};
use review_audit::{
    AuditInput, AuditProfile, AuditReport, ElementSet, Engine, ParamValue, RuleId, RunOptions,
    Status, run,
};
use review_model::extras::{
    MeshExtras, SubdivisionBoundary, SubdivisionDisplayMode, SubdivisionExtras, UvSetExtras,
};
use review_model::{
    GltfNode, GltfSource, GltfVertices, ModelData, NodeKind, SceneNode, SkinCluster, SkinData,
    SourceExtras, TopologyFace, Vertex,
};

/// One polygon: its owning node and its corners as (position, uv).
pub struct Face {
    pub node: u32,
    pub corners: Vec<(Vec3, Vec2)>,
}

pub fn face(node: u32, corners: &[([f32; 3], [f32; 2])]) -> Face {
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
pub fn build(nodes: Vec<SceneNode>, faces: Vec<Face>) -> ModelData {
    let mut model = ModelData {
        nodes,
        ..Default::default()
    };
    let mut logical_of: HashMap<(u32, [u32; 3]), u32> = Default::default();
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

pub fn mesh_node(name: &str) -> SceneNode {
    SceneNode {
        name: name.to_owned(),
        kind: NodeKind::Mesh,
        mesh_part: Some(0),
        ..Default::default()
    }
}

pub fn quad(node: u32, origin: [f32; 3]) -> Face {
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
pub fn audit_one(
    model: &ModelData,
    rule: RuleId,
    tweak: impl FnOnce(&mut AuditProfile),
) -> AuditReport {
    audit_one_with(model, None, rule, tweak)
}

/// [`audit_one`], with the source properties a load would capture.
pub fn audit_one_with(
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
pub fn extras_with_geometric(model: &ModelData, geometric: impl Fn(usize) -> Mat4) -> SourceExtras {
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

pub fn total(report: &AuditReport, rule: RuleId) -> u64 {
    let result = report.result(rule).unwrap();
    assert!(
        matches!(result.status, Status::Pass | Status::Fail),
        "{} did not run: {:?}",
        rule.as_str(),
        result.status
    );
    result.total
}

/// A 1 m square of `n` x `n` quads on `node`, its corner at `origin`.
pub fn grid(node: u32, origin: [f32; 3], n: usize) -> Vec<Face> {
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

pub fn skinned(weights: &[(u32, f32)]) -> ModelData {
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

pub fn named(names: &[(&str, NodeKind, Option<usize>)]) -> ModelData {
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

/// Set one parameter of `rule` in `profile`.
pub fn set_param(profile: &mut AuditProfile, rule: RuleId, key: &str, value: ParamValue) {
    profile
        .rules
        .get_mut(&rule)
        .unwrap()
        .params
        .insert(key.into(), value);
}

/// Triangle indices a rule's offenders list, across every object.
pub fn offending_triangles(report: &AuditReport, rule: RuleId) -> Vec<u32> {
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

/// The offending nodes `rule` reports, in the report's order.
pub fn offending_nodes(report: &AuditReport, rule: RuleId) -> Vec<usize> {
    report
        .result(rule)
        .unwrap()
        .offenders
        .iter()
        .filter_map(|offender| offender.node.map(|node| node as usize))
        .collect()
}

/// A closed cube of 1 m sides on `node`, each side a quad over the whole UV tile.
pub fn cube(node: u32, origin: [f32; 3]) -> Vec<Face> {
    let corner = |x: u8, y: u8, z: u8| {
        [
            origin[0] + f32::from(x),
            origin[1] + f32::from(y),
            origin[2] + f32::from(z),
        ]
    };
    [
        [(0, 0, 1), (1, 0, 1), (1, 1, 1), (0, 1, 1)],
        [(1, 0, 0), (0, 0, 0), (0, 1, 0), (1, 1, 0)],
        [(1, 0, 1), (1, 0, 0), (1, 1, 0), (1, 1, 1)],
        [(0, 0, 0), (0, 0, 1), (0, 1, 1), (0, 1, 0)],
        [(0, 1, 1), (1, 1, 1), (1, 1, 0), (0, 1, 0)],
        [(0, 0, 0), (1, 0, 0), (1, 0, 1), (0, 0, 1)],
    ]
    .into_iter()
    .map(|side| {
        let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let corners: Vec<([f32; 3], [f32; 2])> = side
            .into_iter()
            .zip(uvs)
            .map(|((x, y, z), uv)| (corner(x, y, z), uv))
            .collect();
        face(node, &corners)
    })
    .collect()
}

/// `model` as a glTF file holds it: a vertex is a position *and* what is on it, so
/// the points along a hard edge or a UV seam are there once for each side.
pub fn as_gltf(mut model: ModelData) -> ModelData {
    let mut corner_node = vec![0; model.vertices.len()];
    for (triangle, corners) in model.indices.as_chunks::<3>().0.iter().enumerate() {
        for &corner in corners {
            corner_node[corner as usize] = model.triangles.node[triangle];
        }
    }
    let mut vertex_of: HashMap<Vec<u32>, u32> = HashMap::new();
    let mut vertices = GltfVertices {
        uvs: vec![Vec::new()],
        ..Default::default()
    };
    for node in &mut model.nodes {
        node.source_vertex_count = 0;
    }
    for (corner, vertex) in model.vertices.iter().enumerate() {
        let node = corner_node[corner];
        let mut key = vec![node];
        key.extend(vertex.position.to_array().map(f32::to_bits));
        key.extend(vertex.normal.to_array().map(f32::to_bits));
        key.extend(vertex.uv.to_array().map(f32::to_bits));
        let next = vertex_of.len() as u32;
        let id = *vertex_of.entry(key).or_insert(next);
        if id == next {
            let owner = &mut model.nodes[node as usize];
            owner.source_vertex_count += 1;
            let to_node = owner.transform.inverse();
            vertices
                .positions
                .push(to_node.transform_point3(vertex.position));
            vertices.normals.push(Some(vertex.normal));
            vertices.tangents.push(None);
            vertices.uvs[0].push(Some(vertex.uv));
            vertices.colored.push(false);
        }
        model.corner_to_logical[corner] = id;
    }
    model.stats.vertex_count = vertex_of.len();
    model.stats.source_axes = Some(review_model::CoordinateAxes {
        right: review_model::Axis::PositiveX,
        up: review_model::Axis::PositiveY,
        front: review_model::Axis::PositiveZ,
    });
    model.gltf = Some(Box::new(GltfSource {
        nodes: vec![GltfNode::default(); model.nodes.len()],
        vertices,
        ..Default::default()
    }));
    model
}

/// What a capture says of the part on `node`: normals and tangents, and the UV
/// sets named in `uv_sets`.
pub fn part_extras(node: u32, uv_sets: &[&str]) -> MeshExtras {
    MeshExtras {
        node,
        name: String::new(),
        props: Vec::new(),
        corner_first: 0,
        corner_count: 0,
        logical_first: 0,
        logical_count: 0,
        face_first: 0,
        face_count: 0,
        tangents_authored: true,
        normals_authored: true,
        uv_sets: uv_sets
            .iter()
            .enumerate()
            .map(|(index, &name)| UvSetExtras {
                name: name.to_owned(),
                index: index as u32,
                has_values: true,
            })
            .collect(),
        unused_vertices: Vec::new(),
        reversed_winding: false,
        color_sets: Vec::new(),
        edges: Vec::new(),
        edge_smoothing: Vec::new(),
        edge_crease: Vec::new(),
        edge_visibility: Vec::new(),
        face_smoothing: Vec::new(),
        face_hole: Vec::new(),
        face_group: Vec::new(),
        face_groups: Vec::new(),
        vertex_crease: Vec::new(),
        subdivision: SubdivisionExtras {
            preview_levels: 0,
            render_levels: 0,
            display_mode: SubdivisionDisplayMode::Disabled,
            boundary: SubdivisionBoundary::Default,
            uv_boundary: SubdivisionBoundary::Default,
        },
        extra_skins: Vec::new(),
        dq_weights: Vec::new(),
    }
}
