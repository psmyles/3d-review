//! Writing a processed LOD chain as glb: binary glTF 2.0, in safe Rust.
//!
//! ## What is written
//!
//! The scene graph — every node, with its own transform and `extras` — and one
//! mesh per mesh-bearing node, one primitive per material, each with its own
//! compacted vertices: `POSITION`, `NORMAL`, every UV set, `COLOR_0` in the type
//! the source stored it in (never narrower), `TANGENT` where the source had
//! tangents, and the source's custom attributes (`_CAD_FACE`) in their own
//! types unless the export is told to leave them out. A glTF source's
//! materials, textures, samplers and images are written back verbatim
//! (`GltfSource`); any other source's materials are written from their PBR
//! factors.
//!
//! ## Exactly as it was, where it was not changed
//!
//! Import bakes every vertex into world space and turns V up; neither is
//! exact once undone. So a vertex the stack left bit-for-bit as the import
//! made it is written with the values the file stored (`GltfVertices`), and
//! only one an operation moved is transformed back. With the vertices
//! compacted in first-use order, a glb this writer made, read and written by a
//! no-op stack, comes out byte for byte the same.
//!
//! The nodes, and where each level of a chain goes, are planned as the FBX
//! export's are ([`super::tree`]). The nodes an FBX import adds (its unit, a
//! scale helper) are written with the rest: the others' transforms are relative
//! to them, and glTF has no inherit type to say the same with.
//!
//! The output depends only on its input: no clock, no hash order, and JSON
//! written from structs (field order fixed by their declaration) and
//! `BTreeMap`s.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use glam::{Mat3, Mat4, Quat, Vec2, Vec3, Vec4};
use review_model::{AttributeFormat, ComponentType, GltfSource, LocalTransform, ModelData};
use serde::Serialize;
use serde_json::value::RawValue;

use super::{
    ExportReport, NodeGroup, NodeTree, TreeNode, check_cancel, dedup_notes, group_by_node,
    planned_files, written_version,
};
use crate::notice::ExportNote;
use crate::process::ProcessedLod;
use crate::replace_file::Staged;
use crate::stack::{ExportOptions, GlbTangents, HierarchyMode, LodPackaging};
use crate::{CancelToken, OptError};

/// glTF's own axes: +X right, +Y up, +Z toward the viewer.
const GLTF_AXES: review_model::CoordinateAxes = review_model::CoordinateAxes {
    right: review_model::Axis::PositiveX,
    up: review_model::Axis::PositiveY,
    front: review_model::Axis::PositiveZ,
};

const ARRAY_BUFFER: u32 = 34962;
const ELEMENT_ARRAY_BUFFER: u32 = 34963;

/// Write `lods` to `path` as glb, laid out as `options` says. The same
/// staging and commit as [`super::export_fbx`]: every file is complete on disk
/// before any is put in place.
pub fn export_glb(
    lods: &[ProcessedLod],
    source: &ModelData,
    path: &Path,
    options: &ExportOptions,
) -> Result<ExportReport, OptError> {
    glb(lods, source, path, options, None)
}

/// [`export_glb`], checking `cancel` as [`super::export_cancellable`] describes.
pub(super) fn glb(
    lods: &[ProcessedLod],
    source: &ModelData,
    path: &Path,
    options: &ExportOptions,
    cancel: Option<&CancelToken>,
) -> Result<ExportReport, OptError> {
    let _z = crate::prof::zone!("Export glb");
    if lods.is_empty() {
        return Err(OptError::EmptyMesh);
    }
    let mut report = ExportReport {
        files: Vec::new(),
        mesh_count: 0,
        triangle_count: 0,
        notes: Vec::new(),
    };
    if source.gltf.is_none() {
        report.notes.push(ExportNote::FbxIntoGlb);
    }
    if source.needs_deform() {
        report.notes.push(ExportNote::GlbNoDeform);
    }
    if lods.iter().any(|lod| !lod.carry.color_channels.is_empty()) {
        report.notes.push(ExportNote::GlbExtraColorSets);
    }

    let generated = lods.len() > 1;
    let paths = planned_files(lods.iter().map(|lod| lod.level), path, options);
    let mut staged = Vec::with_capacity(paths.len());
    let files: Vec<Vec<&ProcessedLod>> = match options.packaging {
        LodPackaging::SingleFileSuffixed => vec![lods.iter().collect()],
        LodPackaging::FilePerLod => lods.iter().map(|lod| vec![lod]).collect(),
    };
    for (levels, file) in files.iter().zip(&paths) {
        check_cancel(cancel)?;
        let bytes = build_file(levels, generated, source, options, &mut report)?;
        staged.push(Staged::write(file, |staging| {
            std::fs::write(staging, &bytes).map_err(OptError::from)
        })?);
    }
    check_cancel(cancel)?;
    for entry in staged {
        let destination = entry.destination().to_path_buf();
        match entry.commit() {
            Ok(committed) => report.files.push(committed),
            Err(error) => {
                dedup_notes(&mut report.notes);
                return Err(OptError::ExportIncomplete {
                    replaced: report.files,
                    failed: destination,
                    reason: error.to_string(),
                });
            }
        }
    }
    dedup_notes(&mut report.notes);
    Ok(report)
}

/// One file's bytes: the levels in `levels`, `generated` saying whether the
/// export as a whole is a generated chain (which replaces authored levels).
pub(crate) fn build_file(
    levels: &[&ProcessedLod],
    generated: bool,
    source: &ModelData,
    options: &ExportOptions,
    report: &mut ExportReport,
) -> Result<Vec<u8>, OptError> {
    let mut writer = Writer::new(source, options, generated, levels.len() > 1);
    for lod in levels {
        writer.write_level(lod);
    }
    report.mesh_count += writer.meshes.len();
    report.triangle_count += writer.triangles;
    report.notes.append(&mut writer.notes);
    Ok(writer.finish())
}

// ---------------------------------------------------------------------------
// The JSON, as structs: their declaration order is the file's field order.

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Document {
    asset: Asset,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    extensions_used: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    extensions_required: Vec<String>,
    scene: u32,
    scenes: Vec<Scene>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    nodes: Vec<Node>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    meshes: Vec<Mesh>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    materials: Vec<Box<RawValue>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    textures: Vec<Box<RawValue>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    samplers: Vec<Box<RawValue>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    images: Vec<Box<RawValue>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    accessors: Vec<Accessor>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    buffer_views: Vec<BufferView>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    buffers: Vec<Buffer>,
}

#[derive(Serialize)]
struct Asset {
    version: &'static str,
    generator: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    copyright: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    extras: Option<Box<RawValue>>,
}

#[derive(Serialize)]
struct Scene {
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    nodes: Vec<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    extras: Option<Box<RawValue>>,
}

#[derive(Serialize, Default)]
struct Node {
    #[serde(skip_serializing_if = "String::is_empty")]
    name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    children: Vec<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mesh: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    matrix: Option<[f32; 16]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rotation: Option<[f32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scale: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    translation: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    extras: Option<Box<RawValue>>,
}

#[derive(Serialize)]
struct Mesh {
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    primitives: Vec<Primitive>,
    #[serde(skip_serializing_if = "Option::is_none")]
    extras: Option<Box<RawValue>>,
}

#[derive(Serialize)]
struct Primitive {
    attributes: BTreeMap<String, u32>,
    indices: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    material: Option<u32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Accessor {
    buffer_view: u32,
    component_type: u32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    normalized: bool,
    count: usize,
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    max: Option<Vec<f32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    min: Option<Vec<f32>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BufferView {
    buffer: u32,
    byte_length: usize,
    byte_offset: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    byte_stride: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    target: Option<u32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Buffer {
    byte_length: usize,
}

fn raw(text: Option<&str>) -> Option<Box<RawValue>> {
    RawValue::from_string(text?.to_owned()).ok()
}

fn kind_of(components: u8) -> &'static str {
    match components {
        1 => "SCALAR",
        2 => "VEC2",
        3 => "VEC3",
        _ => "VEC4",
    }
}

// ---------------------------------------------------------------------------
// The binary chunk.

#[derive(Default)]
struct Bin {
    bytes: Vec<u8>,
    views: Vec<BufferView>,
    accessors: Vec<Accessor>,
}

impl Bin {
    fn align(&mut self) {
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
    }

    /// A vertex attribute: `data` holds `count` packed elements of `format`.
    /// Each element starts on a four-byte boundary, as glTF requires of vertex
    /// data, so a narrow one (a `u16` scalar, a `u8x3`) is padded and its view
    /// given a stride.
    fn attribute(
        &mut self,
        data: &[u8],
        format: AttributeFormat,
        count: usize,
        bounds: Option<(Vec<f32>, Vec<f32>)>,
    ) -> u32 {
        let element = format.size();
        let stride = element.next_multiple_of(4);
        self.align();
        let offset = self.bytes.len();
        if stride == element {
            self.bytes.extend_from_slice(data);
        } else {
            for value in data.chunks_exact(element) {
                self.bytes.extend_from_slice(value);
                self.bytes.resize(self.bytes.len() + stride - element, 0);
            }
        }
        self.views.push(BufferView {
            buffer: 0,
            byte_length: self.bytes.len() - offset,
            byte_offset: offset,
            byte_stride: (stride != element).then_some(stride),
            target: Some(ARRAY_BUFFER),
        });
        let (min, max) = bounds.unzip();
        self.accessors.push(Accessor {
            buffer_view: (self.views.len() - 1) as u32,
            component_type: format.component.code(),
            normalized: format.normalized,
            count,
            kind: kind_of(format.components),
            max,
            min,
        });
        (self.accessors.len() - 1) as u32
    }

    /// An index buffer, in the narrowest type that holds it. glTF reserves each
    /// type's largest value (primitive restart), so 16 bits hold up to 65534.
    fn indices(&mut self, indices: &[u32]) -> u32 {
        let largest = indices.iter().copied().max().unwrap_or(0);
        self.align();
        let offset = self.bytes.len();
        let component = if largest < u32::from(u16::MAX) {
            for &index in indices {
                self.bytes.extend_from_slice(&(index as u16).to_le_bytes());
            }
            ComponentType::U16
        } else {
            for &index in indices {
                self.bytes.extend_from_slice(&index.to_le_bytes());
            }
            ComponentType::U32
        };
        self.views.push(BufferView {
            buffer: 0,
            byte_length: self.bytes.len() - offset,
            byte_offset: offset,
            byte_stride: None,
            target: Some(ELEMENT_ARRAY_BUFFER),
        });
        self.accessors.push(Accessor {
            buffer_view: (self.views.len() - 1) as u32,
            component_type: component.code(),
            normalized: false,
            count: indices.len(),
            kind: "SCALAR",
            max: None,
            min: None,
        });
        (self.accessors.len() - 1) as u32
    }

    /// An image's bytes: a plain view, no target.
    fn image(&mut self, bytes: &[u8]) -> u32 {
        self.align();
        let offset = self.bytes.len();
        self.bytes.extend_from_slice(bytes);
        self.views.push(BufferView {
            buffer: 0,
            byte_length: bytes.len(),
            byte_offset: offset,
            byte_stride: None,
            target: None,
        });
        (self.views.len() - 1) as u32
    }
}

// ---------------------------------------------------------------------------
// The writer.

struct Writer<'a> {
    source: &'a ModelData,
    gltf: Option<&'a GltfSource>,
    options: &'a ExportOptions,
    tree: NodeTree<'a>,
    /// Node of `tree` -> the mesh on it.
    mesh_on: HashMap<usize, u32>,
    /// The rotation from the source's axes to glTF's, applied at the roots;
    /// `None` when they are glTF's already (or cannot be rotated into them).
    axis_fix: Option<Quat>,
    meshes: Vec<Mesh>,
    bin: Bin,
    triangles: usize,
    notes: Vec<ExportNote>,
}

impl<'a> Writer<'a> {
    /// `generated` and `chain` as [`NodeTree::new`] has them.
    fn new(
        source: &'a ModelData,
        options: &'a ExportOptions,
        generated: bool,
        chain: bool,
    ) -> Self {
        let mut notes = Vec::new();
        let axis_fix = match source.stats.source_axes {
            Some(axes) if axes != GLTF_AXES => match axes.rotation_to(GLTF_AXES) {
                Some(rotation) => Some(rotation),
                None => {
                    notes.push(ExportNote::GlbAxesMirrored);
                    None
                }
            },
            _ => None,
        };
        let tree = NodeTree::new(source, options.hierarchy, chain, generated, |_| false);
        if tree.looped() {
            notes.push(ExportNote::ParentChainLooped);
        }
        Self {
            source,
            gltf: source.gltf.as_deref(),
            options,
            tree,
            mesh_on: HashMap::new(),
            axis_fix,
            meshes: Vec::new(),
            bin: Bin::default(),
            triangles: 0,
            notes,
        }
    }

    fn rebuild(&self) -> bool {
        self.options.hierarchy == HierarchyMode::Rebuild
    }

    /// The file's nodes, and the roots among them.
    fn nodes(&self) -> (Vec<Node>, Vec<u32>) {
        let mut nodes: Vec<Node> = Vec::with_capacity(self.tree.nodes().len());
        let mut roots = Vec::new();
        for (at, planned) in self.tree.nodes().iter().enumerate() {
            match planned.parent {
                Some(parent) => nodes[parent].children.push(at as u32),
                None => roots.push(at as u32),
            }
            nodes.push(Node {
                mesh: self.mesh_on.get(&at).copied(),
                ..self.node(planned)
            });
        }
        (nodes, roots)
    }

    /// The written form of `planned`, but for its mesh and its children.
    fn node(&self, planned: &TreeNode) -> Node {
        let gltf = planned.source.and_then(|index| self.gltf?.nodes.get(index));
        let mut node = Node {
            name: planned.name.clone(),
            extras: raw(gltf.and_then(|gltf| gltf.extras.as_deref())),
            ..Node::default()
        };
        if !self.rebuild() {
            // The geometry is in world space, and turned already.
            return node;
        }
        let fix = self.axis_fix.filter(|_| planned.parent.is_none());
        if let Some(matrix) = gltf.and_then(|gltf| gltf.matrix) {
            node.matrix = Some(match fix {
                Some(fix) => {
                    (Mat4::from_quat(fix) * Mat4::from_cols_array(&matrix)).to_cols_array()
                }
                None => matrix,
            });
            return node;
        }
        let mut local = planned.source.map_or(LocalTransform::IDENTITY, |index| {
            self.source.nodes[index].rest_local
        });
        if let Some(fix) = fix {
            local.rotation = fix * local.rotation;
            local.translation = fix * local.translation;
        }
        node.rotation = (local.rotation != Quat::IDENTITY).then(|| local.rotation.to_array());
        node.scale = (local.scale != Vec3::ONE).then(|| local.scale.to_array());
        node.translation = (local.translation != Vec3::ZERO).then(|| local.translation.to_array());
        node
    }

    fn write_level(&mut self, lod: &ProcessedLod) {
        for group in group_by_node(&lod.model) {
            let node = self.tree.mesh_node(group.source_node, lod.level);
            let mesh = self.write_mesh(lod, &group);
            self.mesh_on.insert(node, mesh);
        }
    }

    /// `group` as a mesh of one primitive per material.
    fn write_mesh(&mut self, lod: &ProcessedLod, group: &NodeGroup) -> u32 {
        let node = group
            .source_node
            .and_then(|index| self.source.nodes.get(index));
        let gltf = group
            .source_node
            .and_then(|index| self.gltf?.nodes.get(index));
        let space = if self.rebuild() {
            let world = node.map_or(Mat4::IDENTITY, |node| node.transform);
            let inverse = world.inverse();
            if inverse.is_finite() {
                Space::Local {
                    inverse,
                    linear: Mat3::from_mat4(world),
                    mirrored: review_model::mirrors(world),
                }
            } else {
                self.notes.push(ExportNote::NonInvertibleTransform {
                    node: node.map(|node| node.name.clone()).unwrap_or_default(),
                });
                Space::World(Quat::IDENTITY)
            }
        } else {
            Space::World(self.axis_fix.unwrap_or(Quat::IDENTITY))
        };
        self.triangles += group.triangles.len();
        let primitives = by_material(&lod.model, &group.triangles)
            .into_iter()
            .map(|(material, triangles)| self.write_primitive(lod, material, &triangles, &space))
            .collect();
        self.meshes.push(Mesh {
            name: gltf
                .and_then(|gltf| gltf.mesh_name.clone())
                .or_else(|| node.map(|node| node.name.clone()))
                .filter(|name| !name.is_empty()),
            primitives,
            extras: raw(gltf.and_then(|gltf| gltf.mesh_extras.as_deref())),
        });
        (self.meshes.len() - 1) as u32
    }

    fn write_primitive(
        &mut self,
        lod: &ProcessedLod,
        material: u32,
        triangles: &[usize],
        space: &Space,
    ) -> Primitive {
        let level = &lod.model;
        // The primitive's vertices, in first-use order.
        let mut local_of: HashMap<u32, u32> = HashMap::new();
        let mut order: Vec<u32> = Vec::new();
        let mut indices: Vec<u32> = Vec::with_capacity(triangles.len() * 3);
        for &triangle in triangles {
            let corners = &level.indices[triangle * 3..triangle * 3 + 3];
            let corners = if space.mirrored() {
                // Back in a mirroring node's own space, the outside is wound
                // the other way (`ModelData::indices`).
                [corners[0], corners[2], corners[1]]
            } else {
                [corners[0], corners[1], corners[2]]
            };
            for vertex in corners {
                let next = order.len() as u32;
                let local = *local_of.entry(vertex).or_insert_with(|| {
                    order.push(vertex);
                    next
                });
                indices.push(local);
            }
        }

        let source = self.source;
        let originals = self.gltf.map(|gltf| &gltf.vertices);
        // Per written vertex: the source corner it is still bit-for-bit, and
        // that corner's glTF vertex — the values the file stored.
        let mut unchanged: Vec<Option<(usize, usize)>> = order
            .iter()
            .map(|&vertex| {
                let corner = *lod.carry.source_corner.get(vertex as usize)?;
                let corner = (corner != u32::MAX).then_some(corner as usize)?;
                let logical = *source.corner_to_logical.get(corner)? as usize;
                originals?;
                Some((corner, logical))
            })
            .collect();
        let local_space = matches!(space, Space::Local { .. });
        let view = Written {
            level,
            source,
            originals,
            space,
            local_space,
        };

        // MikkTSpace tangents, when asked for: worked out per corner from what
        // the file will hold — local positions and normals, the first UV set as
        // stored — and a vertex split wherever its corners disagree (a UV mirror).
        let mut mikktspace: Option<Vec<Vec4>> = None;
        let has_uvs = level.stats.uv_set_count > 0 || !level.uv_channels.is_empty();
        if self.options.glb_tangents == GlbTangents::MikkTSpace && has_uvs {
            let positions: Vec<f32> = order
                .iter()
                .zip(&unchanged)
                .flat_map(|(&vertex, &known)| view.position(vertex, known).to_array())
                .collect();
            let normals: Vec<f32> = order
                .iter()
                .zip(&unchanged)
                .flat_map(|(&vertex, &known)| view.normal(vertex, known).to_array())
                .collect();
            let uvs: Vec<f32> = order
                .iter()
                .zip(&unchanged)
                .flat_map(|(&vertex, &known)| view.uv(vertex, known, 0).to_array())
                .collect();
            if let Ok(corner_tangents) = crate::meshopt::generate_tangents_mikktspace(
                &indices,
                &positions,
                &normals,
                &uvs,
                order.len(),
            ) {
                let mut slot_of: HashMap<(u32, [u32; 4]), u32> = HashMap::new();
                let mut split_order = Vec::with_capacity(order.len());
                let mut split_unchanged = Vec::with_capacity(order.len());
                let mut computed = Vec::with_capacity(order.len());
                for (corner, index) in indices.iter_mut().enumerate() {
                    let tangent = Vec4::from_slice(&corner_tangents[corner * 4..corner * 4 + 4]);
                    let key = (*index, tangent.to_array().map(f32::to_bits));
                    let next = split_order.len() as u32;
                    *index = *slot_of.entry(key).or_insert_with(|| {
                        split_order.push(order[*index as usize]);
                        split_unchanged.push(unchanged[*index as usize]);
                        computed.push(tangent);
                        next
                    });
                }
                order = split_order;
                unchanged = split_unchanged;
                mikktspace = Some(computed);
            }
        }

        // Whether the primitive's source vertices had something: any of them,
        // when any is known; `otherwise` when none is (all made by an operation,
        // or a source that is not glTF). A primitive that had no UVs, tangents or
        // colours in the file gets none back.
        let had = |has: &dyn Fn(usize) -> bool, otherwise: bool| -> bool {
            let mut known = unchanged.iter().flatten().peekable();
            if known.peek().is_none() {
                return otherwise;
            }
            known.any(|&(_, logical)| has(logical))
        };
        let mut attributes = BTreeMap::new();

        // POSITION.
        let mut positions = Vec::with_capacity(order.len() * 12);
        let (mut min, mut max) = ([f32::MAX; 3], [f32::MIN; 3]);
        for (slot, &vertex) in order.iter().enumerate() {
            let written = view.position(vertex, unchanged[slot]);
            for axis in 0..3 {
                min[axis] = min[axis].min(written[axis]);
                max[axis] = max[axis].max(written[axis]);
            }
            positions.extend(
                written
                    .to_array()
                    .iter()
                    .flat_map(|value| value.to_le_bytes()),
            );
        }
        let f32x = |components| AttributeFormat {
            component: ComponentType::F32,
            components,
            normalized: false,
        };
        let position = self.bin.attribute(
            &positions,
            f32x(3),
            order.len(),
            Some((min.to_vec(), max.to_vec())),
        );
        attributes.insert("POSITION".to_owned(), position);

        // NORMAL.
        let mut normals = Vec::with_capacity(order.len() * 12);
        for (slot, &vertex) in order.iter().enumerate() {
            let written = view.normal(vertex, unchanged[slot]);
            normals.extend(
                written
                    .to_array()
                    .iter()
                    .flat_map(|value| value.to_le_bytes()),
            );
        }
        let normal = self.bin.attribute(&normals, f32x(3), order.len(), None);
        attributes.insert("NORMAL".to_owned(), normal);

        // TANGENT: where the source had tangents — every vertex of a non-glTF
        // source, each glTF vertex whose primitive carried them.
        let wants_tangents = match (self.options.glb_tangents, originals) {
            (GlbTangents::Omit, _) => false,
            (GlbTangents::MikkTSpace, _) => mikktspace.is_some(),
            (GlbTangents::AsSource, None) => true,
            (GlbTangents::AsSource, Some(originals)) => had(
                &|logical| originals.tangents[logical].is_some(),
                self.gltf.is_some_and(|gltf| gltf.tangents),
            ),
        };
        if wants_tangents {
            let mut tangents = Vec::with_capacity(order.len() * 16);
            for (slot, &vertex) in order.iter().enumerate() {
                let written = match &mikktspace {
                    Some(computed) => computed[slot],
                    None => view.tangent(vertex, unchanged[slot]),
                };
                tangents.extend(
                    written
                        .to_array()
                        .iter()
                        .flat_map(|value| value.to_le_bytes()),
                );
            }
            let tangent = self.bin.attribute(&tangents, f32x(4), order.len(), None);
            attributes.insert("TANGENT".to_owned(), tangent);
        }

        // TEXCOORD_n, V turned back down.
        let uv_sets = if level.uv_channels.is_empty() {
            level.stats.uv_set_count.min(1)
        } else {
            level.uv_channels.len()
        };
        for set in 0..uv_sets {
            // A set the primitive's source vertices did not have is left out,
            // unless an operation (an Unwrap) has given them one since.
            let changed =
                order
                    .iter()
                    .zip(&unchanged)
                    .any(|(&vertex, unchanged)| match unchanged {
                        Some((corner, _)) => {
                            level
                                .uv_for_channel(vertex as usize, set)
                                .to_array()
                                .map(f32::to_bits)
                                != source
                                    .uv_for_channel(*corner, set)
                                    .to_array()
                                    .map(f32::to_bits)
                        }
                        None => true,
                    });
            if let Some(originals) = originals
                && !changed
                && !had(
                    &|logical| {
                        originals
                            .uvs
                            .get(set)
                            .is_some_and(|uvs| uvs[logical].is_some())
                    },
                    true,
                )
            {
                continue;
            }
            let mut uvs = Vec::with_capacity(order.len() * 8);
            for (slot, &vertex) in order.iter().enumerate() {
                let written = view.uv(vertex, unchanged[slot], set);
                uvs.extend(
                    written
                        .to_array()
                        .iter()
                        .flat_map(|value| value.to_le_bytes()),
                );
            }
            let accessor = self.bin.attribute(&uvs, f32x(2), order.len(), None);
            attributes.insert(format!("TEXCOORD_{set}"), accessor);
        }

        // COLOR_0, in the source's type. A primitive whose source vertices had
        // none, and whose colours nothing has changed since, gets none.
        let colored = order
            .iter()
            .any(|&vertex| level.vertices[vertex as usize].vertex_color != Vec4::ONE)
            || originals.is_some_and(|originals| had(&|logical| originals.colored[logical], false));
        let color_format = self
            .gltf
            .and_then(|gltf| gltf.color_format)
            .unwrap_or(AttributeFormat::RGBA_F32);
        if colored {
            let mut colors = Vec::with_capacity(order.len() * color_format.size());
            for &vertex in &order {
                let color = level.vertices[vertex as usize].vertex_color;
                for component in color
                    .to_array()
                    .iter()
                    .take(usize::from(color_format.components))
                {
                    push_float(&mut colors, *component, color_format);
                }
            }
            let accessor = self.bin.attribute(&colors, color_format, order.len(), None);
            attributes.insert("COLOR_0".to_owned(), accessor);
        }

        // The custom attributes, in their own types.
        if !self.options.strip_custom_attributes {
            for attribute in &level.custom_attributes {
                if attribute.vertex_count() != level.vertices.len() {
                    continue;
                }
                let mut bytes = Vec::with_capacity(order.len() * attribute.format.size());
                for &vertex in &order {
                    for &word in attribute.value(vertex as usize) {
                        push_word(&mut bytes, word, attribute.format.component);
                    }
                }
                let accessor = self
                    .bin
                    .attribute(&bytes, attribute.format, order.len(), None);
                attributes.insert(attribute.name.clone(), accessor);
            }
        }

        let indices = self.bin.indices(&indices);
        let material_count = self.material_count();
        Primitive {
            attributes,
            indices,
            material: (material != u32::MAX && (material as usize) < material_count)
                .then_some(material),
        }
    }

    fn material_count(&self) -> usize {
        match self.gltf {
            Some(gltf) => gltf.materials.len(),
            None => self.source.materials.len(),
        }
    }

    /// The materials, textures, samplers and images, and the extensions they use.
    #[allow(clippy::type_complexity)]
    fn materials(
        &mut self,
    ) -> (
        Vec<Box<RawValue>>,
        Vec<Box<RawValue>>,
        Vec<Box<RawValue>>,
        Vec<Box<RawValue>>,
        BTreeSet<String>,
    ) {
        let mut used = BTreeSet::new();
        let Some(gltf) = self.gltf else {
            let materials = self
                .source
                .materials
                .iter()
                .filter_map(|material| {
                    RawValue::from_string(pbr_material(material, &mut used)).ok()
                })
                .collect();
            return (materials, Vec::new(), Vec::new(), Vec::new(), used);
        };
        let verbatim = |texts: &[String], used: &mut BTreeSet<String>| -> Vec<Box<RawValue>> {
            texts
                .iter()
                .filter_map(|text| {
                    collect_extensions(text, used);
                    RawValue::from_string(text.clone()).ok()
                })
                .collect()
        };
        let materials = verbatim(&gltf.materials, &mut used);
        let textures = verbatim(&gltf.textures, &mut used);
        let samplers = verbatim(&gltf.samplers, &mut used);
        let mut images = Vec::with_capacity(gltf.images.len());
        for image in &gltf.images {
            collect_extensions(&image.json, &mut used);
            let text = match &image.bytes {
                Some(bytes) => {
                    let view = self.bin.image(bytes);
                    match serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(
                        &image.json,
                    ) {
                        Ok(mut object) => {
                            object.insert("bufferView".to_owned(), view.into());
                            serde_json::to_string(&object).unwrap_or_else(|_| image.json.clone())
                        }
                        Err(_) => image.json.clone(),
                    }
                }
                None => image.json.clone(),
            };
            if let Ok(value) = RawValue::from_string(text) {
                images.push(value);
            }
        }
        (materials, textures, samplers, images, used)
    }

    fn finish(mut self) -> Vec<u8> {
        let (materials, textures, samplers, images, used) = self.materials();
        let gltf = self.gltf;
        // The source's declared extensions that something written still uses,
        // in its order; one this writer adds itself (emissive strength) after.
        let mut extensions_used: Vec<String> = gltf
            .map(|gltf| {
                gltf.extensions_used
                    .iter()
                    .filter(|name| used.contains(*name))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        for name in &used {
            if !extensions_used.contains(name) {
                extensions_used.push(name.clone());
            }
        }
        let extensions_required: Vec<String> = gltf
            .map(|gltf| {
                gltf.extensions_required
                    .iter()
                    .filter(|name| used.contains(*name))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();

        let (nodes, roots) = self.nodes();
        self.bin.align();
        let bin = std::mem::take(&mut self.bin);
        let document = Document {
            asset: Asset {
                version: "2.0",
                generator: format!("{} {}", env!("REVIEW_PRODUCT"), written_version()),
                copyright: gltf.and_then(|gltf| gltf.copyright.clone()),
                extras: raw(gltf.and_then(|gltf| gltf.asset_extras.as_deref())),
            },
            extensions_used,
            extensions_required,
            scene: 0,
            scenes: vec![Scene {
                name: gltf.and_then(|gltf| gltf.scene_name.clone()),
                nodes: roots,
                extras: raw(gltf.and_then(|gltf| gltf.scene_extras.as_deref())),
            }],
            nodes,
            meshes: std::mem::take(&mut self.meshes),
            materials,
            textures,
            samplers,
            images,
            accessors: bin.accessors,
            buffer_views: bin.views,
            buffers: if bin.bytes.is_empty() {
                Vec::new()
            } else {
                vec![Buffer {
                    byte_length: bin.bytes.len(),
                }]
            },
        };
        container(
            &serde_json::to_vec(&document).expect("the document serializes"),
            &bin.bytes,
        )
    }
}

/// What the file holds for a level vertex: the value the source file stored,
/// where the vertex is still bit-for-bit its source corner (`unchanged`), or
/// the level's value taken back out of world space (and V turned down).
struct Written<'a> {
    level: &'a ModelData,
    source: &'a ModelData,
    originals: Option<&'a review_model::GltfVertices>,
    space: &'a Space,
    local_space: bool,
}

impl Written<'_> {
    fn same(a: &[f32], b: &[f32]) -> bool {
        a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
    }

    fn position(&self, vertex: u32, unchanged: Option<(usize, usize)>) -> Vec3 {
        let value = self.level.vertices[vertex as usize].position;
        match (unchanged, self.originals) {
            (Some((corner, logical)), Some(originals))
                if self.local_space
                    && Self::same(
                        &value.to_array(),
                        &self.source.vertices[corner].position.to_array(),
                    ) =>
            {
                originals.positions[logical]
            }
            _ => self.space.point(value),
        }
    }

    fn normal(&self, vertex: u32, unchanged: Option<(usize, usize)>) -> Vec3 {
        let value = self.level.vertices[vertex as usize].normal;
        match (unchanged, self.originals) {
            (Some((corner, logical)), Some(originals))
                if self.local_space
                    && Self::same(
                        &value.to_array(),
                        &self.source.vertices[corner].normal.to_array(),
                    ) =>
            {
                originals.normals[logical].unwrap_or_else(|| self.space.normal(value))
            }
            _ => self.space.normal(value),
        }
    }

    fn tangent(&self, vertex: u32, unchanged: Option<(usize, usize)>) -> Vec4 {
        let value = self.level.vertices[vertex as usize].tangent;
        match (unchanged, self.originals) {
            (Some((corner, logical)), Some(originals))
                if self.local_space
                    && Self::same(
                        &value.to_array(),
                        &self.source.vertices[corner].tangent.to_array(),
                    ) =>
            {
                originals.tangents[logical].unwrap_or_else(|| self.space.tangent(value))
            }
            _ => self.space.tangent(value),
        }
    }

    fn uv(&self, vertex: u32, unchanged: Option<(usize, usize)>, set: usize) -> Vec2 {
        let value = self.level.uv_for_channel(vertex as usize, set);
        match (unchanged, self.originals) {
            (Some((corner, logical)), Some(originals))
                if Self::same(
                    &value.to_array(),
                    &self.source.uv_for_channel(corner, set).to_array(),
                ) =>
            {
                originals
                    .uvs
                    .get(set)
                    .and_then(|uvs| uvs[logical])
                    .unwrap_or_else(|| flip_v(value))
            }
            _ => flip_v(value),
        }
    }
}

/// Where a mesh's vertices are written: back in its node's own space, or in
/// world space (a flat export) turned into glTF's axes.
enum Space {
    Local {
        inverse: Mat4,
        linear: Mat3,
        mirrored: bool,
    },
    World(Quat),
}

impl Space {
    fn mirrored(&self) -> bool {
        matches!(self, Space::Local { mirrored: true, .. })
    }

    fn point(&self, world: Vec3) -> Vec3 {
        match self {
            Space::Local { inverse, .. } => inverse.transform_point3(world),
            Space::World(fix) => *fix * world,
        }
    }

    /// A world normal `M^-T n` taken back: `M^T` it, and renormalize.
    fn normal(&self, world: Vec3) -> Vec3 {
        match self {
            Space::Local { linear, .. } => (linear.transpose() * world).normalize_or_zero(),
            Space::World(fix) => *fix * world,
        }
    }

    /// A world tangent `M t` taken back, its handedness turned over again by a
    /// mirroring transform (as import turned it).
    fn tangent(&self, world: Vec4) -> Vec4 {
        match self {
            Space::Local {
                inverse, mirrored, ..
            } => {
                let direction = Mat3::from_mat4(*inverse) * world.truncate();
                let sign = if *mirrored { -world.w } else { world.w };
                direction.normalize_or_zero().extend(sign)
            }
            Space::World(fix) => (*fix * world.truncate()).extend(world.w),
        }
    }
}

fn flip_v(uv: Vec2) -> Vec2 {
    Vec2::new(uv.x, 1.0 - uv.y)
}

/// `triangles` by the material each has in `level`, the materials in the order
/// the triangles first name them and the triangles of each in their own.
fn by_material(level: &ModelData, triangles: &[usize]) -> Vec<(u32, Vec<usize>)> {
    let materials = &level.triangles.material;
    let tagged = materials.len() == level.indices.len() / 3;
    let mut groups: Vec<(u32, Vec<usize>)> = Vec::new();
    for &triangle in triangles {
        let material = if tagged {
            materials[triangle]
        } else {
            u32::MAX
        };
        match groups.iter_mut().find(|(known, _)| *known == material) {
            Some((_, triangles)) => triangles.push(triangle),
            None => groups.push((material, vec![triangle])),
        }
    }
    groups
}

/// A float in `format`'s component type: its bits, or a normalized integer
/// (rounded to nearest — exact for any value that came in as one).
fn push_float(bytes: &mut Vec<u8>, value: f32, format: AttributeFormat) {
    let scaled = |max: f32| (value.clamp(0.0, 1.0) * max).round();
    match format.component {
        ComponentType::F32 => bytes.extend_from_slice(&value.to_le_bytes()),
        ComponentType::U16 => bytes.extend_from_slice(&(scaled(65535.0) as u16).to_le_bytes()),
        ComponentType::U8 => bytes.push(scaled(255.0) as u8),
        // glTF allows no other colour type; were one read, it is written back
        // in the nearest it does.
        ComponentType::I16 => bytes
            .extend_from_slice(&((value.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes()),
        ComponentType::I8 => bytes.push((value.clamp(-1.0, 1.0) * 127.0).round() as i8 as u8),
        ComponentType::U32 => bytes.extend_from_slice(
            &((f64::from(value.clamp(0.0, 1.0)) * 4_294_967_295.0).round() as u32).to_le_bytes(),
        ),
    }
}

/// A raw word in its component type: the low bytes it came from.
fn push_word(bytes: &mut Vec<u8>, word: u32, component: ComponentType) {
    match component {
        ComponentType::I8 | ComponentType::U8 => bytes.push(word as u8),
        ComponentType::I16 | ComponentType::U16 => {
            bytes.extend_from_slice(&(word as u16).to_le_bytes())
        }
        ComponentType::U32 | ComponentType::F32 => bytes.extend_from_slice(&word.to_le_bytes()),
    }
}

/// A material from its PBR factors, for a source with no glTF of its own.
fn pbr_material(
    material: &review_model::MaterialImportDefaults,
    used: &mut BTreeSet<String>,
) -> String {
    let color = material.base_color;
    let emissive = material.emissive;
    let peak = emissive.max_element();
    let mut object = serde_json::Map::new();
    if !material.name.is_empty() {
        object.insert("name".to_owned(), material.name.clone().into());
    }
    let mut pbr = serde_json::Map::new();
    pbr.insert(
        "baseColorFactor".to_owned(),
        serde_json::json!([color.x, color.y, color.z, 1.0]),
    );
    pbr.insert(
        "metallicFactor".to_owned(),
        serde_json::json!(material.metallic),
    );
    pbr.insert(
        "roughnessFactor".to_owned(),
        serde_json::json!(1.0 - material.smoothness),
    );
    object.insert("pbrMetallicRoughness".to_owned(), pbr.into());
    if peak > 0.0 {
        // glTF caps an emissive factor at 1; a brighter one keeps its colour
        // there and carries its strength in the extension.
        let (factor, strength) = if peak > 1.0 {
            (emissive / peak, Some(peak))
        } else {
            (emissive, None)
        };
        object.insert(
            "emissiveFactor".to_owned(),
            serde_json::json!([factor.x, factor.y, factor.z]),
        );
        if let Some(strength) = strength {
            const EXTENSION: &str = "KHR_materials_emissive_strength";
            used.insert(EXTENSION.to_owned());
            object.insert(
                "extensions".to_owned(),
                serde_json::json!({ EXTENSION: { "emissiveStrength": strength } }),
            );
        }
    }
    serde_json::to_string(&object).unwrap_or_else(|_| "{}".to_owned())
}

/// The names of every extension `text` (a JSON object) uses, at any depth.
fn collect_extensions(text: &str, used: &mut BTreeSet<String>) {
    fn walk(value: &serde_json::Value, used: &mut BTreeSet<String>) {
        match value {
            serde_json::Value::Object(object) => {
                if let Some(serde_json::Value::Object(extensions)) = object.get("extensions") {
                    used.extend(extensions.keys().cloned());
                }
                for child in object.values() {
                    walk(child, used);
                }
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    walk(item, used);
                }
            }
            _ => {}
        }
    }
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(text) {
        walk(&value, used);
    }
}

/// The GLB container: header, the JSON chunk padded with spaces, the binary
/// chunk (when there is one) padded with zeros.
fn container(json: &[u8], bin: &[u8]) -> Vec<u8> {
    let json_padded = json.len().next_multiple_of(4);
    let bin_padded = bin.len().next_multiple_of(4);
    let total = 12 + 8 + json_padded + if bin.is_empty() { 0 } else { 8 + bin_padded };
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_padded as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(json);
    out.resize(out.len() + json_padded - json.len(), b' ');
    if !bin.is_empty() {
        out.extend_from_slice(&(bin_padded as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(bin);
        out.resize(out.len() + bin_padded - bin.len(), 0);
    }
    out
}
