//! One point per point of the surface, with the normals, UVs and colours on the
//! corners of the faces around it, checked by reading the written FBX back.
//!
//! The level being written has a vertex per combination of them, 24 for a cube.
//! Written like that, every hard edge and every UV seam opens in Maya or Blender
//! as a tear.

#![cfg(all(has_meshopt, has_ufbxw))]

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use glam::{Vec3, Vec4};
use review_model::topology::{edge_uses, group_edge_uses};
use review_model::{ModelData, SourceExtras};
use review_optimize::{
    ExportFileType, ExportOptions, FbxFormat, HullParams, NormalParams, OpKind, OptStack,
    RemeshParams, ShrinkwrapParams, UnwrapParams, export,
};

mod common;

use common::ascii_fbx::{import, layer, links, model, scene};
use common::{
    array_size, fixture, fixture_full, line_with, load_full, reimport, run, run_with_extras,
    temp_dir,
};

fn stack(kind: OpKind) -> OptStack {
    let mut stack = OptStack::default();
    stack.push_op(kind);
    stack
}

/// `source` through `kind` to `path`, as text when it is an FBX, and read back.
fn written(
    source: &ModelData,
    extras: Option<&SourceExtras>,
    kind: OpKind,
    path: &Path,
) -> ModelData {
    let result = match extras {
        Some(extras) => run_with_extras(source, extras, &stack(kind)),
        None => run(source, &stack(kind)),
    };
    let options = ExportOptions {
        format: FbxFormat::Ascii,
        file_type: if path.extension().is_some_and(|extension| extension == "glb") {
            ExportFileType::Glb
        } else {
            ExportFileType::Fbx
        },
        ..ExportOptions::default()
    };
    export(&result.lods, source, extras, path, &options).expect("the export succeeds");
    reimport(path)
}

/// How many points the faces of each mesh have, by the file's own numbering.
fn points(model: &ModelData) -> BTreeMap<&str, usize> {
    let mut points: BTreeMap<&str, BTreeSet<u32>> = BTreeMap::new();
    for (corners, &node) in model.indices.chunks(3).zip(&model.triangles.node) {
        let points = points.entry(&model.nodes[node as usize].name).or_default();
        points.extend(
            corners
                .iter()
                .map(|&at| model.corner_to_logical[at as usize]),
        );
    }
    let counts = points
        .into_iter()
        .map(|(name, points)| (name, points.len()));
    counts.collect()
}

/// `value` of the vertex at each corner of each triangle.
fn at_corners<T>(model: &ModelData, value: impl Fn(usize) -> T) -> Vec<T> {
    model.indices.iter().map(|&at| value(at as usize)).collect()
}

/// A part has the points its file had, however many vertices an operation left
/// there: the cube its 8, and the monkey all 507, two of which are at the place
/// of another one.
#[test]
fn a_part_keeps_the_points_its_file_had() {
    let dir = temp_dir("points_fixtures");
    for (name, total) in [
        ("meter_cube.fbx", 8),
        ("monkey.fbx", 507),
        ("SM_Wall_Break_4x3m.fbx", 752),
    ] {
        let Some((source, extras)) = fixture_full(name) else {
            return;
        };
        let expected = points(&source);
        assert_eq!(expected.values().sum::<usize>(), total, "{name}");
        for kind in [
            OpKind::VertexCache,
            OpKind::RecalculateNormals(NormalParams::default()),
            OpKind::Unwrap(UnwrapParams::default()),
        ] {
            for extras in [Some(&extras), None] {
                let context = format!("{name}, {kind:?}, capture: {}", extras.is_some());
                let back = written(&source, extras, kind.clone(), &dir.join("out.fbx"));
                assert_eq!(points(&back), expected, "{context}");
            }
        }
    }
}

/// The normal and the tangent of a face; its binormal is Y.
type Basis = [Vec3; 2];

const UP: Basis = [Vec3::Z, Vec3::X];
const DOWN_THE_SIDE: Basis = [Vec3::X, Vec3::NEG_Z];

/// The UVs of two quads that go on over their edge, and of two that are each the
/// whole square.
const JOINED: &str = "0,0,1,0,1,1,0,1,1,0,2,0,2,1,1,1";
const CUT: &str = "0,0,1,0,1,1,0,1,0,0,1,0,1,1,0,1";

/// Two quads that meet at a right angle on the edge of points 1 and 2, each with
/// its `bases` on its four corners and a UV set of either kind. A blend shape moves
/// points 1 and 4.
fn fold(bases: [Basis; 2]) -> String {
    let directions = |kind: &str, values: &str, of: &dyn Fn(Basis) -> Vec3| {
        let corners = bases.iter().flat_map(|&basis| [of(basis); 4]);
        let text: Vec<String> = corners
            .map(|v| format!("{},{},{}", v.x, v.y, v.z))
            .collect();
        layer(kind, 0, "", values, &text.join(","), 24)
    };
    let layers = [
        directions("LayerElementNormal", "Normals", &|basis| basis[0]),
        directions("LayerElementTangent", "Tangents", &|basis| basis[1]),
        directions("LayerElementBinormal", "Binormals", &|_| Vec3::Y),
        layer("LayerElementUV", 0, "joined", "UV", JOINED, 16),
        layer("LayerElementUV", 1, "cut", "UV", CUT, 16),
    ]
    .concat();
    let geometry = format!(
        r#"	Geometry: 1000, "Geometry::Fold", "Mesh" {{
		Vertices: *18 {{
			a: 0,0,0,1,0,0,1,1,0,0,1,0,1,0,-1,1,1,-1
		}}
		PolygonVertexIndex: *8 {{
			a: 0,1,2,-4,1,4,5,-3
		}}
		Edges: *7 {{
			a: 0,1,2,3,4,5,6
		}}
{layers}		Layer: 0 {{
			Version: 100
			LayerElement:  {{
				Type: "LayerElementNormal"
				TypedIndex: 0
			}}
			LayerElement:  {{
				Type: "LayerElementTangent"
				TypedIndex: 0
			}}
			LayerElement:  {{
				Type: "LayerElementBinormal"
				TypedIndex: 0
			}}
			LayerElement:  {{
				Type: "LayerElementUV"
				TypedIndex: 0
			}}
		}}
		Layer: 1 {{
			Version: 100
			LayerElement:  {{
				Type: "LayerElementUV"
				TypedIndex: 1
			}}
		}}
	}}
"#
    );
    let shape = r#"	Geometry: 3000, "Geometry::Bend", "Shape" {
		Version: 100
		Indexes: *2 {
			a: 1,4
		}
		Vertices: *6 {
			a: 0,0,2,0,0,3
		}
	}
	Deformer: 4000, "Deformer::Blend", "BlendShape" {
		Version: 100
	}
	Deformer: 4001, "SubDeformer::Bend", "BlendShapeChannel" {
		Version: 100
		DeformPercent: 0
		FullWeights: *1 {
			a: 100
		}
	}
"#;
    scene(
        100.0,
        &format!("{geometry}{}{shape}", model(2000, "Fold", "")),
        &links(&[
            (1000, 2000),
            (2000, 0),
            (4000, 1000),
            (4001, 4000),
            (3000, 4001),
        ]),
    )
}

/// A hard edge is two normals on the same two points. The UVs are cut where they
/// were and nowhere else, which a modelling program reads from the entries the
/// corners name: points that have the same UV each have an entry of their own.
/// What moves with the points is there once.
#[test]
fn a_hard_edge_is_no_tear() {
    let dir = temp_dir("points_fold");
    let Some((source, extras)) = import(&dir, "fold", &fold([UP, DOWN_THE_SIDE])) else {
        return;
    };
    let path = dir.join("fold_out.fbx");
    // The order of the triangles is the source's own, so that corner is compared
    // with corner.
    let back = written(&source, Some(&extras), OpKind::FilterTriangles, &path);
    assert_eq!(points(&back), BTreeMap::from([("Fold", 6)]));

    let shading = |model: &ModelData| at_corners(model, |at| model.vertices[at].normal);
    assert_eq!(shading(&back), shading(&source));
    assert!(shading(&back).contains(&Vec3::X) && shading(&back).contains(&Vec3::Z));
    for set in 0..2 {
        let uvs = |model: &ModelData| at_corners(model, |at| model.uv_for_channel(at, set));
        assert_eq!(uvs(&back), uvs(&source), "UV set {set}");
    }
    let text = std::fs::read_to_string(&path).expect("ASCII output");
    let entries = |set: &str| {
        let (_, layer) = text.split_once(set).expect("the set is there");
        array_size(line_with(layer, "UV: *").trim().trim_start_matches("UV: *"))
    };
    assert_eq!(entries("Name: \"joined\"") / 2, 6, "one per point");
    assert_eq!(entries("Name: \"cut\"") / 2, 8, "two at the edge");

    let shape = |model: &ModelData| {
        let morph = model.morph.clone().expect("the blend shape");
        at_corners(model, |at| {
            let point = model.corner_to_logical[at] as usize;
            morph.position[morph.entry_range(point)].to_vec()
        })
    };
    assert_eq!(shape(&back), shape(&source));
    let entries = back.morph.map(|morph| morph.position.len());
    assert_eq!(entries, Some(2), "one per point the shape moves");
}

/// A seam the artist left open stays open, though both sides are at the same
/// places.
#[test]
fn an_open_seam_stays_open() {
    let dir = temp_dir("points_open");
    let text = fold([UP, DOWN_THE_SIDE])
        .replace("Vertices: *18", "Vertices: *24")
        .replace("1,0,-1,1,1,-1", "1,0,-1,1,1,-1,1,0,0,1,1,0")
        .replace("1,4,5,-3", "6,4,5,-8");
    let Some((source, extras)) = import(&dir, "open", &text) else {
        return;
    };
    assert_eq!(points(&source), BTreeMap::from([("Fold", 8)]));
    let path = dir.join("open_out.fbx");
    let back = written(&source, Some(&extras), OpKind::VertexCache, &path);
    assert_eq!(points(&back), points(&source));
}

/// A colour on one of the corners around a point is a colour to write.
#[test]
fn a_colour_on_one_corner_is_written() {
    let dir = temp_dir("points_colour");
    let Some((mut source, _)) = import(&dir, "plain", &fold([UP, DOWN_THE_SIDE])) else {
        return;
    };
    // The second quad's corner at point 1, which the first quad has reached before.
    source.vertices[4].vertex_color = Vec4::new(1.0, 0.0, 0.0, 1.0);
    let path = dir.join("plain_out.fbx");
    let back = written(&source, None, OpKind::FilterTriangles, &path);
    let colors = |model: &ModelData| at_corners(model, |at| model.vertices[at].vertex_color);
    assert_eq!(colors(&back), colors(&source));
}

/// Where a mirrored UV begins, two tangents meet on points with one normal.
#[test]
fn a_mirrored_seam_keeps_both_tangents() {
    let dir = temp_dir("points_tangents");
    let mirrored = [Vec3::Z, Vec3::NEG_X];
    let Some((source, extras)) = import(&dir, "mirrored", &fold([UP, mirrored])) else {
        return;
    };
    let path = dir.join("mirrored_out.fbx");
    let back = written(&source, Some(&extras), OpKind::VertexCache, &path);
    assert_eq!(points(&back), BTreeMap::from([("Fold", 6)]));
    for corners in back.indices.chunks(3) {
        let corners = corners.iter().map(|&at| back.vertices[at as usize]);
        let first = corners.clone().all(|vertex| vertex.position.z == 0.0);
        let expected = if first {
            Vec3::X.extend(1.0)
        } else {
            Vec3::NEG_X.extend(-1.0)
        };
        for vertex in corners {
            assert_eq!(vertex.tangent, expected);
        }
    }
}

/// An operation that hardens an edge gives its two sides their own vertices and
/// carries the edge once for each; the file still has it once.
#[test]
fn an_edge_that_becomes_hard_stays_one_edge() {
    let dir = temp_dir("points_edges");
    let soft = [Vec3::new(1.0, 0.0, 1.0), Vec3::new(1.0, 0.0, -1.0)].map(Vec3::normalize);
    // With nothing cut, so that the quads share their two vertices, and without the
    // blend shape: the operation leaves a mesh with one alone.
    let text = fold([soft, soft])
        .replace(CUT, JOINED)
        .replace(&links(&[(4000, 1000)]), "");
    let Some((source, extras)) = import(&dir, "soft", &text) else {
        return;
    };
    let path = dir.join("soft_out.fbx");
    written(&source, Some(&extras), OpKind::VertexCache, &path);
    let text = std::fs::read_to_string(&path).expect("ASCII output");
    assert!(
        text.contains("Normals: *18 {") && text.contains("Tangents: *18 {"),
        "a smooth surface has one of each per point"
    );

    let harden = OpKind::RecalculateNormals(NormalParams::default());
    let back = written(&source, Some(&extras), harden, &path);
    assert!(
        back.vertices.iter().any(|vertex| vertex.normal == Vec3::X),
        "the edge is hard"
    );
    let (_, back) = load_full(&path).expect("the FBX reads back");
    let part = back.meshes.first().expect("a part");
    assert_eq!(part.edges.len(), 7);
    let hard = part.edge_smoothing.iter().filter(|&&smooth| !smooth);
    assert_eq!(hard.count(), 1);
}

/// A glTF has only vertices, and the FBX made from one is a surface again. The
/// back of a two-sided card stays a face of its own points: Blender throws one of
/// two faces on the same points away.
#[test]
fn a_gltf_becomes_a_surface_again() {
    let dir = temp_dir("points_gltf");
    let through_glb = |source: &ModelData| {
        let glb = written(source, None, OpKind::VertexCache, &dir.join("between.glb"));
        assert!(glb.gltf.is_some());
        written(&glb, None, OpKind::VertexCache, &dir.join("out.fbx"))
    };
    let Some(cube) = fixture("meter_cube.fbx") else {
        return;
    };
    let back = through_glb(&cube);
    assert_eq!(points(&back).values().sum::<usize>(), 8);
    let normals = at_corners(&back, |at| back.vertices[at].normal);
    for (corners, normals) in back.indices.chunks(3).zip(normals.chunks(3)) {
        let [a, b, c] = [0, 1, 2].map(|at| back.vertices[corners[at] as usize].position);
        let flat = (b - a).cross(c - a).normalize();
        assert!(normals.iter().all(|normal| normal.dot(flat) > 0.999));
    }

    let card = card();
    let back = through_glb(&card);
    assert_eq!(points(&back), BTreeMap::from([("Card", 6)]));
    assert_eq!(back.indices.len(), card.indices.len());
}

/// A triangle and the same one from behind.
fn card() -> ModelData {
    let mut card = common::boxes(&[("Card", &[(Vec3::ZERO, Vec3::ONE)])]);
    let front = [Vec3::ZERO, Vec3::X, Vec3::Y];
    let faces = [
        (front, Vec3::Z),
        ([front[0], front[2], front[1]], Vec3::NEG_Z),
    ];
    card.vertices.truncate(6);
    for (at, vertex) in card.vertices.iter_mut().enumerate() {
        let (corners, normal) = faces[at / 3];
        (vertex.position, vertex.normal) = (corners[at % 3], normal);
    }
    card.indices = (0..6).collect();
    card.faces.clear();
    card.triangles.to_face.clear();
    card.triangles.node.truncate(2);
    card.triangles.material.truncate(2);
    card
}

/// What an operation built from nothing is closed in the file too: each edge has
/// a face on either side, across its hard edges and the cuts in its UVs.
#[test]
fn a_rebuilt_shape_is_closed() {
    let dir = temp_dir("points_rebuilt");
    let Some(source) = fixture("meter_cube.fbx") else {
        return;
    };
    for kind in [
        OpKind::ConvexHull(HullParams::default()),
        OpKind::Remesh(RemeshParams::default()),
        OpKind::Shrinkwrap(ShrinkwrapParams::default()),
    ] {
        let context = format!("{kind:?}");
        let back = written(&source, None, kind, &dir.join("out.fbx"));
        let mut edges = edge_uses(&back, &back.corner_to_logical, |_| false);
        assert!(!edges.is_empty(), "{context}");
        for uses in group_edge_uses(&mut edges) {
            let closed = matches!(uses, [a, b] if a.forward != b.forward);
            assert!(closed, "{context}: {uses:?}");
        }
    }
}
