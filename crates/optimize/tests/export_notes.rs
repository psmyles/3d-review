//! What an export says it left behind: everything it did, once, and nothing it
//! did not. Each scene is written here as text, one with one of everything a
//! file can lose and one with none, and the whole list of notes is compared.

#![cfg(all(has_meshopt, has_ufbxw))]

use std::path::Path;

use review_model::{ModelData, SourceExtras};
use review_optimize::{
    ExportFileType, ExportNote, ExportOptions, HierarchyMode, Lost, OpKind, OptStack, export,
};

mod common;

use common::ascii_fbx::{import, links, model, quad, scaling, scene, uv_layer};
use common::{fixture_full, reimport, run, run_with_extras, temp_dir};

use ExportFileType::{Fbx, Glb};
use HierarchyMode::{FlatBaked, Rebuild};

/// A stack that changes nothing the notes are about.
fn no_op() -> OptStack {
    let mut stack = OptStack::default();
    stack.push_op(OpKind::VertexCache);
    stack
}

/// The notes of `source` written as `file_type` laid out as `hierarchy`.
fn notes(
    dir: &Path,
    source: &ModelData,
    extras: Option<&SourceExtras>,
    file_type: ExportFileType,
    hierarchy: HierarchyMode,
) -> Vec<ExportNote> {
    let result = match extras {
        Some(extras) => run_with_extras(source, extras, &no_op()),
        None => run(source, &no_op()),
    };
    let options = ExportOptions {
        file_type,
        hierarchy,
        ..ExportOptions::default()
    };
    let path = dir.join("out").with_extension(file_type.extension());
    let report = export(&result.lods, source, extras, &path, &options);
    report.expect("the export succeeds").notes
}

/// Every layout and file type there is.
const ALL: [(ExportFileType, HierarchyMode); 4] = [
    (Fbx, Rebuild),
    (Fbx, FlatBaked),
    (Glb, Rebuild),
    (Glb, FlatBaked),
];

/// A layer element of the one quad, with a value per edge or polygon.
fn element(kind: &str, mapping: &str, array: &str, values: &str) -> String {
    format!(
        r#"		LayerElement{kind}: 0 {{
			Version: 101
			Name: ""
			MappingInformationType: "{mapping}"
			ReferenceInformationType: "Direct"
			{array}: *{count} {{
				a: {values}
			}}
		}}
"#,
        count = values.split(',').count(),
    )
}

/// A node that is no mesh, of `kind`, with its attribute.
fn special(id: u64, name: &str, kind: &str) -> String {
    format!(
        r#"	NodeAttribute: {attribute}, "NodeAttribute::{name}", "{kind}" {{
	}}
	Model: {id}, "Model::{name}", "{kind}" {{
		Version: 232
	}}
"#,
        attribute = id + 100,
    )
}

/// A hidden quad with every layer FBX has, a loose point and a smooth preview,
/// under an LOD group, beside a light, a camera and a rig control, with a
/// see-through textured material, a display layer and a selection set.
fn everything(dir: &Path) -> Option<(ModelData, SourceExtras)> {
    let mesh = format!(
        r#"	Geometry: 1000, "Geometry::Panel", "Mesh" {{
		Vertices: *15 {{
			a: 0,0,0,1,0,0,1,1,0,0,1,0,5,5,5
		}}
		PolygonVertexIndex: *4 {{
			a: 0,1,2,-4
		}}
		Edges: *4 {{
			a: 0,1,2,3
		}}
		Smoothness: 2
{}{}{}{}{}{}{}	}}
"#,
        uv_layer(0, "map1"),
        uv_layer(1, "lightmap"),
        element("Smoothing", "ByEdge", "Smoothing", "0,1,1,1"),
        element("EdgeCrease", "ByEdge", "EdgeCrease", "0,0.5,0,0"),
        element("Visibility", "ByEdge", "Visibility", "1,1,1,0"),
        element("Hole", "ByPolygon", "Hole", "1"),
        element("PolygonGroup", "ByPolygon", "PolygonGroup", "3"),
    );
    let properties = "\t\t\tP: \"Visibility\", \"Visibility\", \"\", \"A\",0\n\
                      \t\t\tP: \"RotationPivot\", \"Vector3D\", \"Vector\", \"\",0,0,2\n\
                      \t\t\tP: \"part\", \"KString\", \"\", \"U\", \"weapon\"\n";
    let objects = mesh
        + &model(2000, "Panel", properties)
        + &special(3000, "Levels", "LodGroup")
        + &special(3001, "Key", "Light")
        + &special(3002, "Shot", "Camera")
        + &special(3003, "Handle", "FKEffector")
        + r#"	Material: 7000, "Material::Glass", "" {
		Version: 102
		ShadingModel: "phong"
		Properties70:  {
			P: "Opacity", "double", "Number", "",0.25
		}
	}
	Texture: 6000, "Texture::Glass", "" {
		Type: "TextureVideoClip"
		FileName: "glass.png"
		RelativeFilename: "glass.png"
	}
	CollectionExclusive: 8000, "DisplayLayer::Props", "DisplayLayer" {
		Properties70:  {
			P: "Show", "bool", "", "",1
		}
	}
	Collection: 9000, "SelectionSet::Picked", "SelectionSet" {
	}
	SelectionNode: 9001, "SelectionNode::", "" {
		IsTheNodeInSet: 1
	}
"#;
    let connections = links(&[
        (1000, 2000),
        (2000, 3000),
        (3000, 0),
        (3100, 3000),
        (3001, 0),
        (3101, 3001),
        (3002, 0),
        (3102, 3002),
        (3003, 0),
        (3103, 3003),
        (7000, 2000),
        (2000, 8000),
        (2000, 9001),
        (9001, 9000),
    ]) + "\tC: \"OP\",6000,7000, \"DiffuseColor\"\n";
    import(dir, "everything", &scene(100.0, &objects, &connections))
}

#[test]
fn an_fbx_says_what_each_kind_of_file_has_no_place_for() {
    use Lost::*;

    let dir = temp_dir("notes_everything");
    let Some((source, extras)) = everything(&dir) else {
        return;
    };
    let of = |file_type, hierarchy| notes(&dir, &source, Some(&extras), file_type, hierarchy);
    assert_eq!(
        of(Fbx, Rebuild),
        [
            ExportNote::PlainNodes {
                lost: vec![SpecialObjects]
            },
            ExportNote::NotWritten {
                lost: vec![SmoothPreview, LoosePoints]
            },
        ]
    );
    // The LOD group holds the mesh, so what is left of it is not a loss.
    let flat = [
        ExportNote::FlatNodesLeftOut { count: 3 },
        ExportNote::HiddenPartsShown { count: 1 },
        ExportNote::NotWritten {
            lost: vec![DisplayLayers, SelectionSets, SmoothPreview, LoosePoints],
        },
    ];
    assert_eq!(of(Fbx, FlatBaked), flat);
    assert_eq!(
        of(Glb, Rebuild),
        [
            ExportNote::FbxIntoGlb {
                lost: vec![
                    Textures,
                    MaterialSettings,
                    CustomProperties,
                    Pivots,
                    Smoothing,
                    Creases,
                    Holes,
                    PolygonGroups,
                    HiddenEdges,
                    UvSetNames,
                    DisplayLayers,
                    SelectionSets,
                ]
            },
            ExportNote::GlbTriangles,
            ExportNote::PlainNodes {
                lost: vec![Lights, Cameras, LodGroups, SpecialObjects]
            },
            ExportNote::HiddenPartsShown { count: 1 },
            ExportNote::NotWritten {
                lost: vec![SmoothPreview, LoosePoints]
            },
        ]
    );
    let [left_out, hidden, not_written] = flat;
    assert_eq!(
        of(Glb, FlatBaked),
        [
            ExportNote::FbxIntoGlb {
                lost: vec![
                    Textures,
                    MaterialSettings,
                    CustomProperties,
                    Smoothing,
                    Creases,
                    Holes,
                    PolygonGroups,
                    HiddenEdges,
                    UvSetNames,
                ]
            },
            ExportNote::GlbTriangles,
            left_out,
            hidden,
            not_written,
        ]
    );
}

/// Without the capture only what the viewer has can be told, and that the rest,
/// the quads among it, may be missing.
#[test]
fn an_export_without_the_sources_properties_says_so() {
    let dir = temp_dir("notes_no_capture");
    let Some((source, _)) = everything(&dir) else {
        return;
    };
    let plain = ExportNote::PlainNodes {
        lost: vec![Lost::Lights, Lost::Cameras],
    };
    assert_eq!(
        notes(&dir, &source, None, Fbx, Rebuild),
        [ExportNote::CaptureNotLoaded, plain.clone()]
    );
    assert_eq!(
        notes(&dir, &source, None, Glb, Rebuild),
        [
            ExportNote::FbxIntoGlb {
                lost: vec![Lost::Textures]
            },
            ExportNote::CaptureNotLoaded,
            plain,
        ]
    );
}

/// A mesh as most are: soft edges, one UV set, a plain material, an empty take,
/// a group above it, and the property Maya puts on every mesh.
#[test]
fn a_plain_fbx_loses_nothing_but_its_quads() {
    let maya = "\t\t\tP: \"currentUVSet\", \"KString\", \"\", \"U\", \"map1\"\n";
    let layers = uv_layer(0, "map1") + &element("Smoothing", "ByPolygon", "Smoothing", "1");
    let objects = quad(1000, &layers, &[])
        + &model(2000, "Panel", maya)
        + &special(3000, "Group", "Null")
        + r#"	Material: 7000, "Material::Paint", "" {
		Version: 102
		ShadingModel: "lambert"
		Properties70:  {
			P: "Opacity", "double", "Number", "",1
		}
	}
	AnimationStack: 8000, "AnimStack::Take 001", "" {
	}
	AnimationLayer: 8001, "AnimLayer::BaseLayer", "" {
	}
"#;
    let connections = links(&[
        (1000, 2000),
        (2000, 3000),
        (3000, 0),
        (3100, 3000),
        (7000, 2000),
        (8001, 8000),
    ]);
    let dir = temp_dir("notes_plain_fbx");
    let Some((source, extras)) = import(&dir, "plain", &scene(100.0, &objects, &connections))
    else {
        return;
    };
    for (file_type, hierarchy) in ALL {
        let expected: &[ExportNote] = match file_type {
            Fbx => &[],
            Glb => &[ExportNote::GlbTriangles],
        };
        let raised = notes(&dir, &source, Some(&extras), file_type, hierarchy);
        assert_eq!(raised, expected, "{file_type:?} {hierarchy:?}");
    }
}

/// Four parts, the first three hidden: on its own, by the group it is in, and by
/// the display layer it is on.
#[test]
fn a_part_can_be_hidden_by_itself_its_group_or_its_layer() {
    const HIDDEN: &str = "\t\t\tP: \"Visibility\", \"Visibility\", \"\", \"A\",0\n";
    let mut objects: String = (1000..1004).map(|id| quad(id, "", &[])).collect();
    objects += &model(2000, "Alone", HIDDEN);
    objects += &model(2001, "Grouped", "");
    objects += &model(2002, "Layered", "");
    objects += &model(2003, "Shown", "");
    objects += &model(3000, "Group", HIDDEN);
    objects += r#"	CollectionExclusive: 8000, "DisplayLayer::Off", "DisplayLayer" {
		Properties70:  {
			P: "Show", "bool", "", "",0
		}
	}
"#;
    let connections = links(&[
        (1000, 2000),
        (1001, 2001),
        (1002, 2002),
        (1003, 2003),
        (2000, 0),
        (2001, 3000),
        (3000, 0),
        (2002, 0),
        (2002, 8000),
        (2003, 0),
    ]);
    let dir = temp_dir("notes_hidden");
    let Some((source, extras)) = import(&dir, "hidden", &scene(100.0, &objects, &connections))
    else {
        return;
    };
    for (file_type, hierarchy) in ALL {
        let raised = notes(&dir, &source, Some(&extras), file_type, hierarchy);
        let told = raised.contains(&ExportNote::HiddenPartsShown { count: 3 });
        // An FBX with its hierarchy has all three ways of hiding.
        let keeps = file_type == Fbx && hierarchy == Rebuild;
        assert_eq!(told, !keeps, "{file_type:?} {hierarchy:?}: {raised:?}");
    }
}

/// Import has every vertex where it is in the world, so nothing leads back to the
/// shape of a part that a scale of zero squashes there.
#[test]
fn a_part_scaled_to_zero_is_said_to_be_flat() {
    let normals = &[(0, &["LayerElementNormal"][..])];
    let objects = quad(1000, "", normals)
        + &quad(1001, "", normals)
        + &model(2000, "Hatch", &scaling([1.0, 0.0, 1.0]))
        + &model(2001, "Bolt", "");
    let dir = temp_dir("notes_squashed");
    let text = scene(
        100.0,
        &objects,
        &links(&[(1000, 2000), (2000, 0), (1001, 2001), (2001, 2000)]),
    );
    let Some((source, extras)) = import(&dir, "squashed", &text) else {
        return;
    };
    let squashed = ExportNote::Squashed {
        node: "Hatch".to_owned(),
        count: 2,
    };
    for file_type in [Fbx, Glb] {
        let raised = notes(&dir, &source, Some(&extras), file_type, Rebuild);
        assert!(raised.contains(&squashed), "{file_type:?}: {raised:?}");
        // Flat, each part is written as it sits in the world.
        let raised = notes(&dir, &source, Some(&extras), file_type, FlatBaked);
        assert!(!raised.contains(&squashed), "{file_type:?}: {raised:?}");
    }
}

/// Skins, shapes and curves, on real files: a skinned and animated character,
/// and rigid parts with curves alone.
#[test]
fn skins_and_animation_are_said_to_be_left_out_only_where_they_are() {
    use ExportNote::{AnimationNotWrittenFlat, DeformNotWrittenFlat, GlbNoDeform};

    let dir = temp_dir("notes_deform");
    for (name, skinned) in [("Triceratops.fbx", true), ("SM_Wall_Break_4x3m.fbx", false)] {
        let Some((source, extras)) = fixture_full(name) else {
            continue;
        };
        for (file_type, hierarchy) in ALL {
            let raised = notes(&dir, &source, Some(&extras), file_type, hierarchy);
            let said = |note| raised.iter().filter(|&raised| *raised == note).count();
            let flat_fbx = file_type == Fbx && hierarchy == FlatBaked;
            let counts = [
                said(GlbNoDeform),
                said(DeformNotWrittenFlat),
                said(AnimationNotWrittenFlat),
            ];
            let expected = [
                usize::from(file_type == Glb),
                usize::from(flat_fbx && skinned),
                usize::from(flat_fbx),
            ];
            assert_eq!(counts, expected, "{name} {file_type:?} {hierarchy:?}");
        }
    }
}

/// `scene`, the members of a glTF whose one mesh has the triangle described here,
/// read.
fn gltf(dir: &Path, scene: &str) -> ModelData {
    const TRIANGLE: &str = r#"
  "accessors": [
    {
      "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
      "min": [0, 0, 0], "max": [1, 1, 0]
    },
    { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2" },
    { "bufferView": 2, "componentType": 5126, "count": 3, "type": "SCALAR" }
  ],
  "bufferViews": [
    { "buffer": 0, "byteLength": 36 },
    { "buffer": 0, "byteOffset": 36, "byteLength": 24 },
    { "buffer": 0, "byteOffset": 60, "byteLength": 12 }
  ],
  "buffers": [{ "byteLength": 72, "uri": "scene.bin" }]
}"#;
    const BUFFER: [f32; 18] = [
        0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, // positions
        0.0, 0.0, 1.0, 0.0, 0.0, 1.0, // UVs
        7.0, 7.0, 7.0, // CAD faces
    ];
    let bytes: Vec<u8> = BUFFER
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    std::fs::write(dir.join("scene.bin"), bytes).expect("write the buffer");
    let path = dir.join("scene.gltf");
    std::fs::write(&path, format!("{{{scene},{TRIANGLE}")).expect("write the scene");
    reimport(&path)
}

/// A textured, double-sided part with a CAD face id and a clear coat, a light and
/// a camera, in a file with a table of variants that says whose it is.
#[test]
fn a_gltf_says_what_each_kind_of_file_has_no_place_for() {
    const SCENE: &str = r#"
  "asset": { "version": "2.0", "copyright": "2026 Acme" },
  "extensionsUsed": [
    "KHR_lights_punctual", "KHR_materials_clearcoat", "KHR_materials_variants"
  ],
  "extensions": {
    "KHR_lights_punctual": { "lights": [{ "type": "point" }] },
    "KHR_materials_variants": { "variants": [{ "name": "Red" }] }
  },
  "scenes": [{ "nodes": [0, 1, 2] }],
  "nodes": [
    { "name": "Body", "mesh": 0 },
    { "name": "Cam", "camera": 0 },
    { "name": "Lamp", "extensions": { "KHR_lights_punctual": { "light": 0 } } }
  ],
  "cameras": [{ "type": "perspective", "perspective": { "yfov": 0.8, "znear": 0.1 } }],
  "materials": [{
    "name": "Paint",
    "doubleSided": true,
    "pbrMetallicRoughness": { "baseColorTexture": { "index": 0 } },
    "extensions": { "KHR_materials_clearcoat": { "clearcoatFactor": 1 } }
  }],
  "textures": [{ "source": 0 }],
  "images": [{ "uri": "paint.png" }],
  "meshes": [{
    "primitives": [{
      "attributes": { "POSITION": 0, "TEXCOORD_0": 1, "_CAD_FACE": 2 },
      "material": 0
    }]
  }]"#;
    let dir = temp_dir("notes_gltf");
    let source = gltf(&dir, SCENE);
    let variants = ExportNote::ExtensionsLeftOut {
        names: vec!["KHR_materials_variants".to_owned()],
    };
    let plain = ExportNote::PlainNodes {
        lost: vec![Lost::Lights, Lost::Cameras],
    };
    assert_eq!(
        notes(&dir, &source, None, Fbx, Rebuild),
        [
            ExportNote::GltfIntoFbx {
                lost: vec![Lost::Textures, Lost::MaterialSettings, Lost::FileInfo]
            },
            ExportNote::CustomAttributesLeftOut {
                names: vec!["_CAD_FACE".to_owned()]
            },
            plain.clone(),
            variants.clone(),
        ]
    );
    assert_eq!(
        notes(&dir, &source, None, Glb, Rebuild),
        [plain, variants.clone()]
    );
    assert_eq!(
        notes(&dir, &source, None, Glb, FlatBaked),
        [ExportNote::FlatNodesLeftOut { count: 2 }, variants]
    );
}

#[test]
fn a_plain_gltf_loses_nothing() {
    const SCENE: &str = r#"
  "asset": { "version": "2.0" },
  "extensionsUsed": ["KHR_materials_emissive_strength"],
  "scenes": [{ "nodes": [0] }],
  "nodes": [{ "name": "Group", "children": [1] }, { "name": "Body", "mesh": 0 }],
  "materials": [{
    "name": "Lamp",
    "alphaMode": "OPAQUE",
    "emissiveFactor": [1, 1, 1],
    "extensions": { "KHR_materials_emissive_strength": { "emissiveStrength": 5 } }
  }],
  "meshes": [{
    "primitives": [{ "attributes": { "POSITION": 0, "TEXCOORD_0": 1 }, "material": 0 }]
  }]"#;
    let dir = temp_dir("notes_plain_gltf");
    let source = gltf(&dir, SCENE);
    for (file_type, hierarchy) in ALL {
        let raised = notes(&dir, &source, None, file_type, hierarchy);
        assert_eq!(raised, [], "{file_type:?} {hierarchy:?}");
    }
}
