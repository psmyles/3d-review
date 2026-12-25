//! A glTF source written as FBX, checked by reading the FBX back.
//!
//! The scene is written here as `.gltf` text so that it can hold one of each
//! thing a glTF node can be; no fixture has them all.

#![cfg(all(has_meshopt, has_ufbxw))]

use std::path::Path;

use glam::{Mat4, Vec3, Vec4};
use review_model::extras::{MeshExtras, Prop, PropType};
use review_model::{ModelData, NodeKind, SourceExtras};
use review_optimize::{
    ExportNote, ExportOptions, ExportReport, FbxFormat, HierarchyMode, LodLevel, LodParams, OpKind,
    OptStack, UnwrapParams, export,
};

mod common;

use common::{load_full, reimport, run, temp_dir};

/// A rig as a pipeline exports one: a root with no name, a group turned, scaled
/// and holding a mesh with a socket on it, a camera, a light and two bones, and
/// a second mesh mirrored in Y a quarter turn about it, where neither the scale
/// nor the Euler angles have only one answer. The first mesh has tangents and a
/// CAD face id, and custom properties are on everything that can have them.
const SCENE: &str = r#"{
  "asset": { "version": "2.0" },
  "extensionsUsed": ["KHR_lights_punctual"],
  "extensions": { "KHR_lights_punctual": { "lights": [{ "type": "point" }] } },
  "scene": 0,
  "scenes": [{ "nodes": [0] }],
  "nodes": [
    { "translation": [1, 2, 3], "children": [1, 7] },
    {
      "name": "Rig",
      "rotation": [0.1830127, 0.6830127, 0.1830127, 0.6830127],
      "scale": [2, 2, 2],
      "children": [2, 4, 5, 6]
    },
    {
      "name": "Body",
      "mesh": 0,
      "translation": [0, 0.5, 0],
      "children": [3],
      "extras": { "part": "the \"left\" <arm> & more", "Visibility": 0, "hp": 12.1 }
    },
    { "name": "SOCKET_Hand", "translation": [0.25, 0, 0.125], "extras": { "slot": 3 } },
    { "name": "Cam", "camera": 0, "translation": [0, 1, 5] },
    { "name": "Lamp", "extensions": { "KHR_lights_punctual": { "light": 0 } } },
    { "name": "Hips", "translation": [0, 1, 0], "children": [8] },
    {
      "name": "Sign",
      "mesh": 1,
      "rotation": [0, 0.70710677, 0, 0.70710677],
      "scale": [1, -3, 1]
    },
    { "name": "Spine", "translation": [0, 0.25, 0] }
  ],
  "cameras": [{ "type": "perspective", "perspective": { "yfov": 0.8, "znear": 0.1 } }],
  "skins": [{ "joints": [6, 8] }],
  "materials": [{ "name": "Paint", "extras": { "surface": "metal", "DiffuseColor": "red" } }],
  "meshes": [
    {
      "name": "torso",
      "extras": { "aim": [0, 0.5, -1] },
      "primitives": [{
        "attributes": { "POSITION": 0, "TEXCOORD_0": 1, "TANGENT": 2, "_CAD_FACE": 3 },
        "material": 0
      }]
    },
    { "name": "board", "primitives": [{ "attributes": { "POSITION": 0, "TEXCOORD_0": 1 } }] }
  ],
  "accessors": [
    {
      "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
      "min": [0, 0, 0], "max": [1, 1, 0]
    },
    { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2" },
    { "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC4" },
    { "bufferView": 3, "componentType": 5126, "count": 3, "type": "SCALAR" }
  ],
  "bufferViews": [
    { "buffer": 0, "byteLength": 36 },
    { "buffer": 0, "byteOffset": 36, "byteLength": 24 },
    { "buffer": 0, "byteOffset": 60, "byteLength": 48 },
    { "buffer": 0, "byteOffset": 108, "byteLength": 12 }
  ],
  "buffers": [{ "byteLength": 120, "uri": "scene.bin" }]
}"#;

const POSITIONS: [f32; 9] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
const UVS: [f32; 6] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
/// Along Y, where the UVs would have them along X.
const TANGENTS: [f32; 12] = [
    0.0, 1.0, 0.0, -1.0, 0.0, 1.0, 0.0, -1.0, 0.0, 1.0, 0.0, -1.0,
];
const CAD_FACES: [f32; 3] = [7.0, 7.0, 7.0];

/// [`SCENE`], read.
fn scene(dir: &Path) -> ModelData {
    read(dir, SCENE)
}

/// `text`, [`SCENE`] or a change of it, read.
fn read(dir: &Path, text: &str) -> ModelData {
    let bytes: Vec<u8> = POSITIONS
        .iter()
        .chain(&UVS)
        .chain(&TANGENTS)
        .chain(&CAD_FACES)
        .flat_map(|value| value.to_le_bytes())
        .collect();
    std::fs::write(dir.join("scene.bin"), bytes).expect("write the buffer");
    let path = dir.join("scene.gltf");
    std::fs::write(&path, text).expect("write the scene");
    reimport(&path)
}

/// A stack that changes nothing: one triangle has no order to improve, and a
/// reorder keeps the tangents a file had.
fn no_op() -> OptStack {
    let mut stack = OptStack::default();
    stack.push_op(OpKind::VertexCache);
    stack
}

/// `source` through `stack` as FBX, read back.
fn as_fbx(
    source: &ModelData,
    stack: &OptStack,
    hierarchy: HierarchyMode,
    path: &Path,
) -> (ExportReport, ModelData, SourceExtras) {
    let options = ExportOptions {
        hierarchy,
        ..ExportOptions::default()
    };
    let report = export(&run(source, stack).lods, source, None, path, &options)
        .expect("the export succeeds");
    let (written, extras) = load_full(path).expect("the FBX reads back");
    (report, written, extras)
}

/// The nodes of a written FBX without the root the reader adds, whose children
/// are then the file's own top level.
fn nodes(written: &ModelData) -> impl Iterator<Item = &review_model::SceneNode> {
    written.nodes.iter().skip(1)
}

#[test]
fn every_node_is_written_where_it_was() {
    let dir = temp_dir("gltf_to_fbx_rebuilt");
    let source = scene(&dir);
    let (_, written, _) = as_fbx(
        &source,
        &no_op(),
        HierarchyMode::Rebuild,
        &dir.join("out.fbx"),
    );

    assert_eq!(nodes(&written).count(), source.nodes.len());
    for node in &source.nodes {
        // FBX has to call a node something.
        let name = |node: &review_model::SceneNode| match node.name.as_str() {
            "" => "Node".to_owned(),
            name => name.to_owned(),
        };
        let what = name(node);
        let back = nodes(&written)
            .find(|back| back.name == what)
            .unwrap_or_else(|| panic!("{what} was not written"));
        assert_eq!(
            node.parent.map(|parent| name(&source.nodes[parent])),
            back.parent
                .filter(|&parent| parent != 0)
                .map(|parent| written.nodes[parent].name.clone()),
            "{what}'s parent"
        );
        assert!(
            node.transform.abs_diff_eq(back.transform, 1e-5),
            "{what} is at {:?}, was at {:?}",
            back.transform,
            node.transform
        );
        // Its own transform too, not only where it adds up to: the artist
        // finds the numbers the file had.
        let (was, is) = (node.rest_local, back.rest_local);
        assert!(
            was.translation.abs_diff_eq(is.translation, 1e-5)
                && was.scale.abs_diff_eq(is.scale, 1e-5)
                && was.rotation.dot(is.rotation).abs() > 0.99999,
            "{what}'s own transform is {is:?}, was {was:?}"
        );
        // A camera or a light has no settings to write, so it is an empty.
        let kind = match node.kind {
            NodeKind::Camera | NodeKind::Light => NodeKind::Empty,
            kind => kind,
        };
        assert_eq!(back.kind, kind, "{what}");
    }
}

/// Where each corner of the mesh on the node called `name` is.
fn corners(model: &ModelData, name: &str) -> Vec<Vec3> {
    let (triangles, _) = model.indices.as_chunks::<3>();
    let triangles = triangles.iter().zip(&model.triangles.node);
    triangles
        .filter(|&(_, &node)| model.nodes[node as usize].name == name)
        .flat_map(|(triangle, _)| triangle)
        .map(|&index| model.vertices[index as usize].position)
        .collect()
}

#[test]
fn the_meshes_are_where_they_were_either_way() {
    let dir = temp_dir("gltf_to_fbx_geometry");
    let source = scene(&dir);
    for hierarchy in [HierarchyMode::Rebuild, HierarchyMode::FlatBaked] {
        let path = dir.join(format!("{hierarchy:?}.fbx"));
        let (_, written, _) = as_fbx(&source, &no_op(), hierarchy, &path);
        for name in ["Body", "Sign"] {
            let expected = corners(&source, name);
            let back = corners(&written, name);
            assert_eq!((back.len(), expected.len()), (3, 3), "{hierarchy:?} {name}");
            for (back, expected) in back.iter().zip(&expected) {
                assert!(
                    back.abs_diff_eq(*expected, 1e-5),
                    "{hierarchy:?}: a corner of {name} is at {back}, was at {expected}"
                );
            }
        }
        if hierarchy == HierarchyMode::FlatBaked {
            // The meshes and nothing else, each a root of its own.
            let written: Vec<_> = nodes(&written)
                .map(|node| (node.name.as_str(), node.parent, node.transform))
                .collect();
            assert_eq!(
                written,
                [
                    ("Body", Some(0), Mat4::IDENTITY),
                    ("Sign", Some(0), Mat4::IDENTITY)
                ]
            );
        }
    }
}

/// The nodes around the meshes are in the file once however many levels it
/// holds, and what hangs off a mesh hangs off its first level.
#[test]
fn a_chain_keeps_one_of_every_other_node() {
    let dir = temp_dir("gltf_to_fbx_chain");
    let source = scene(&dir);
    let mut chain = OptStack::default();
    chain.push_op(OpKind::SimplifyLod(LodParams {
        levels: vec![LodLevel::default()],
        ..LodParams::default()
    }));
    let (_, written, _) = as_fbx(
        &source,
        &chain,
        HierarchyMode::Rebuild,
        &dir.join("out.fbx"),
    );
    let mut listed: Vec<String> = nodes(&written)
        .map(|node| {
            let parent = &written.nodes[node.parent.expect("the reader's root is above")];
            format!("{} < {}", node.name, parent.name)
        })
        .collect();
    listed.sort();
    assert_eq!(
        listed,
        [
            "Body_LOD0 < Rig",
            "Body_LOD1 < Rig",
            "Cam < Rig",
            "Hips < Rig",
            "Lamp < Rig",
            "Node < ",
            "Rig < Node",
            "SOCKET_Hand < Body_LOD0",
            "Sign_LOD0 < Node",
            "Sign_LOD1 < Node",
            "Spine < Hips"
        ]
    );
}

/// Each of `props` the artist made, and its value.
fn custom(props: &[Prop]) -> Vec<String> {
    props
        .iter()
        .filter(|prop| prop.user_defined())
        .map(|prop| {
            let value = match prop.kind {
                PropType::Text => prop.value_str.clone(),
                PropType::Vector => format!("{:?}", &prop.value_real[..3]),
                PropType::Number => format!("{}", prop.value_real[0]),
                _ => prop.value_int.to_string(),
            };
            format!("{} = {value}", prop.name)
        })
        .collect()
}

/// The capture of the mesh on the node called `name`.
fn mesh<'a>(written: &ModelData, extras: &'a SourceExtras, name: &str) -> &'a MeshExtras {
    let node = written.nodes.iter().position(|node| node.name == name);
    extras
        .mesh_of_node(node.expect("the node was written") as u32)
        .expect("a mesh is on it")
}

/// A custom property is on the element it was on, in the type and with the value
/// it had, and one named like a property of FBX's own is not taken for it.
#[test]
fn custom_properties_stay_where_they_were() {
    let dir = temp_dir("gltf_to_fbx_properties");
    let source = scene(&dir);
    for hierarchy in HierarchyMode::ALL {
        for format in FbxFormat::ALL {
            let path = dir.join(format!("{hierarchy:?}_{format:?}.fbx"));
            let options = ExportOptions {
                hierarchy,
                format,
                ..ExportOptions::default()
            };
            export(&run(&source, &no_op()).lods, &source, None, &path, &options)
                .expect("the export succeeds");
            let (written, extras) = load_full(&path).expect("the FBX reads back");
            let mut properties = Vec::new();
            for (node, authored) in written.nodes.iter().zip(&extras.nodes) {
                assert!(authored.visible, "{} is hidden", node.name);
                for property in custom(&authored.props) {
                    properties.push(format!("{}: {property}", node.name));
                }
            }
            let mut expected = vec![
                "Body: Visibility_custom = 0",
                "Body: hp = 12.1",
                r#"Body: part = the "left" <arm> & more"#,
            ];
            if hierarchy == HierarchyMode::Rebuild {
                expected.push("SOCKET_Hand: slot = 3");
            }
            properties.sort();
            assert_eq!(properties, expected, "{hierarchy:?} {format:?}");
            assert_eq!(
                custom(&mesh(&written, &extras, "Body").props),
                ["aim = [0.0, 0.5, -1.0]"]
            );
            assert!(custom(&mesh(&written, &extras, "Sign").props).is_empty());
            assert_eq!(
                custom(&extras.materials[0].props),
                ["DiffuseColor_custom = red", "surface = metal"]
            );
        }
    }
}

/// A mesh is named apart from its node in both formats, and has the tangents it
/// had: only where the file gave it some.
#[test]
fn a_mesh_keeps_its_name_and_its_tangents() {
    let dir = temp_dir("gltf_to_fbx_meshes");
    let source = scene(&dir);
    let (_, written, extras) = as_fbx(
        &source,
        &no_op(),
        HierarchyMode::Rebuild,
        &dir.join("out.fbx"),
    );
    let (body, sign) = (
        mesh(&written, &extras, "Body"),
        mesh(&written, &extras, "Sign"),
    );
    assert_eq!((body.name.as_str(), sign.name.as_str()), ("torso", "board"));
    assert!(body.tangents_authored && !sign.tangents_authored);
    let tangents = |model: &ModelData| -> Vec<Vec4> {
        let node = model.nodes.iter().position(|node| node.name == "Body");
        let first = 3
            * (model.triangles.node.iter())
                .position(|&at| Some(at as usize) == node)
                .expect("Body has a triangle");
        model.indices[first..first + 3]
            .iter()
            .map(|&index| model.vertices[index as usize].tangent)
            .collect()
    };
    for (back, was) in tangents(&written).iter().zip(tangents(&source)) {
        assert!(back.abs_diff_eq(was, 1e-5), "{back}, was {was}");
    }
}

#[test]
fn a_part_without_uvs_gets_none_until_it_is_unwrapped() {
    const BOARD: &str = r#""POSITION": 0, "TEXCOORD_0": 1 } }]"#;
    assert_eq!(SCENE.matches(BOARD).count(), 1);
    let dir = temp_dir("gltf_to_fbx_uvs");
    let source = read(&dir, &SCENE.replace(BOARD, r#""POSITION": 0 } }]"#));
    let mut unwrap = no_op();
    unwrap.push_op(OpKind::Unwrap(UnwrapParams::default()));
    for (stack, sets) in [(no_op(), 0), (unwrap, 1)] {
        let path = dir.join("scene.fbx");
        let (_, written, extras) = as_fbx(&source, &stack, HierarchyMode::Rebuild, &path);
        assert_eq!(mesh(&written, &extras, "Body").uv_sets.len(), 1);
        assert_eq!(mesh(&written, &extras, "Sign").uv_sets.len(), sets);
    }
}

#[test]
fn the_custom_attributes_left_behind_are_named() {
    let dir = temp_dir("gltf_to_fbx_attributes");
    let source = scene(&dir);
    let (report, _, _) = as_fbx(
        &source,
        &no_op(),
        HierarchyMode::Rebuild,
        &dir.join("out.fbx"),
    );
    assert!(
        report.notes.contains(&ExportNote::CustomAttributesLeftOut {
            names: vec!["_CAD_FACE".to_owned()]
        }),
        "{:?}",
        report.notes
    );
}
