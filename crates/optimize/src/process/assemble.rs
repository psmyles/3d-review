//! Rebuilding one `ModelData` per level out of the processed submeshes.
//!
//! A level that deforms gets its own `SkinData` / `MorphData` over its own
//! vertices, the source's clips cloned, and bounds measured at rest — the
//! processed mesh has to animate exactly as the source did.
//!
//! ## Two layouts
//!
//! Normally the output is a pure triangle mesh carrying **no** face topology:
//! `faces` and `triangles.to_face` are both left empty. That is not a gap — the
//! original polygon table describes contiguous corner runs in the *source*
//! vertex array, a layout welding and simplification necessarily destroy, and
//! every consumer in `render` already falls back to per-triangle behaviour when
//! the table is absent (the wireframe draws triangle edges, face normals get one
//! slot per triangle, UV islands fall back to the solid fill). Synthesizing a
//! plausible-looking table instead would draw a wireframe that is simply wrong.
//!
//! The exception is a level some operation **rebuilt** the faces of — today only
//! [`crate::remesh`], whose whole output is quads. Those faces describe the
//! level's own geometry, so they can be published; but `TriangleData::to_face`
//! is all-or-nothing, so publishing them means putting the *whole level* into the
//! corner-run layout (one vertex per face corner, contiguous, in face order).
//! That is what [`crate::remesh::layout::corner_run`] does per piece, and what
//! `corner_run` below switches on. In that mode the level's own vertex buffer is
//! corner-split like an import's — which is why `carry.control_point` records
//! each corner's indexed vertex, so the export still writes one control point per
//! real vertex and the stats still report the indexed count (invariant 5).

use review_model::{
    AnimContext, CustomAttribute, ModelData, ModelStats, MorphData, SkinData, TopologyFace,
    TriangleData, Vertex, anim,
};

use crate::Warnings;
use crate::notice::OptWarning;
use crate::remesh::layout::{self, CornerRun};
use crate::submesh::{NO_FACE, PolygonCarry, Submesh, TagPresence};

use super::*;

pub(crate) fn assemble(
    submeshes: &[&Submesh],
    source: &ModelData,
    tags: TagPresence,
    level: usize,
    warnings: &mut Warnings,
) -> (ModelData, LevelCarry) {
    let _z = crate::prof::zone!("Assemble Model");

    // One piece with rebuilt faces puts the whole level in the corner-run
    // layout: `TriangleData::to_face` cannot describe some pieces and not
    // others, so the alternative would be dropping the rebuilt faces entirely.
    let corner_run = submeshes
        .iter()
        .any(|piece| piece.polygons.as_ref().is_some_and(|carry| carry.rebuilt));

    let (mut model, mut carry) = empty_level(submeshes, source, level);
    let any_crease = submeshes
        .iter()
        .any(|piece| !piece.vertex_crease.is_empty());
    // The deform tables are per **logical** vertex, which outside the corner-run
    // layout is the level vertex and inside it is the indexed vertex a run of
    // corners was expanded from. This numbers those the same way the corners'
    // `control_point` entries do, so the two agree by construction.
    let mut indexed_vertices = 0u32;

    for piece in submeshes {
        if piece.is_empty() {
            continue;
        }
        let part = Part {
            piece,
            run: corner_run.then(|| layout::corner_run(piece)),
            base: model.vertices.len() as u32,
        };
        carry
            .polygons
            .extend(part.polygons((model.indices.len() / 3) as u32));
        push_corners(&mut carry, &part, indexed_vertices, any_crease);
        push_extra_rows(&mut carry, &part);
        push_geometry(&mut model, &part, tags);
        push_uvs(&mut model, &part);
        push_custom(&mut model, &part);
        push_deform_rows(&mut model, piece);
        indexed_vertices += piece.vertices.len() as u32;
    }

    // Outside the corner-run layout every level vertex is its own logical vertex
    // and the map is the identity; inside it, a corner's logical vertex is the
    // indexed one it was expanded from — which is exactly what `control_point`
    // already records.
    if model.skin.is_some() || model.morph.is_some() {
        model.corner_to_logical = if corner_run {
            carry.control_point.clone()
        } else {
            (0..model.vertices.len() as u32).collect()
        };
    }
    measure(
        &mut model,
        source,
        &carry,
        indexed_vertices as usize,
        warnings,
    );
    (model, carry)
}

/// The level before any piece is in it: what it shares with the source, and a
/// table for each thing one of its pieces carries.
fn empty_level(
    submeshes: &[&Submesh],
    source: &ModelData,
    level: usize,
) -> (ModelData, LevelCarry) {
    let total_vertices: usize = submeshes.iter().map(|piece| piece.vertices.len()).sum();
    let total_indices: usize = submeshes.iter().map(|piece| piece.indices.len()).sum();
    // An Unwrap may have written a set the source did not have.
    let channel_count = submeshes
        .iter()
        .map(|piece| piece.uv_channels.len())
        .max()
        .unwrap_or(0)
        .max(source.uv_channels.len());
    let color_channel_count = submeshes
        .iter()
        .map(|piece| piece.color_channels.len())
        .max()
        .unwrap_or(0);

    let mut uv_set_names = source.uv_set_names.clone();
    // A set an Unwrap added is named for its place, as glTF names its sets.
    while uv_set_names.len() < channel_count {
        uv_set_names.push(format!("TEXCOORD_{}", uv_set_names.len()));
    }
    // The attributes the partition carried (`submesh::partition`'s filter), in
    // its order; a level carries them when any of its pieces still does — a
    // rebuild drops them, and says so.
    let custom_attributes = if submeshes.iter().any(|piece| !piece.custom.is_empty()) {
        source
            .custom_attributes
            .iter()
            .filter(|attribute| attribute.vertex_count() == source.vertices.len())
            .map(|attribute| CustomAttribute {
                name: attribute.name.clone(),
                format: attribute.format,
                values: Vec::with_capacity(total_vertices * attribute.width()),
            })
            .collect()
    } else {
        Vec::new()
    };
    // Built only when the source had the table: a level of an unskinned model
    // stays `None`.
    let skin = source
        .skin
        .as_ref()
        .filter(|_| submeshes.iter().any(|piece| !piece.skin.is_empty()))
        .map(|skin| SkinData {
            offsets: vec![0],
            bones: Vec::new(),
            weights: Vec::new(),
            influence_cluster: Vec::new(),
            clusters: skin.clusters.clone(),
            deformers: skin.deformers.clone(),
        });
    let morph = source
        .morph
        .as_ref()
        .filter(|_| submeshes.iter().any(|piece| !piece.morph.is_empty()))
        .map(|morph| MorphData {
            channels: morph.channels.clone(),
            shapes: morph.shapes.clone(),
            offsets: vec![0],
            shape: Vec::new(),
            position: Vec::new(),
            normal: Vec::new(),
        });

    let model = ModelData {
        name: level_name(&source.name, level),
        vertices: Vec::with_capacity(total_vertices),
        indices: Vec::with_capacity(total_indices),
        // Empty outside the corner-run layout — see the module docs.
        faces: Vec::new(),
        triangles: TriangleData::default(),
        nodes: source.nodes.clone(),
        uv_channels: vec![Vec::with_capacity(total_vertices); channel_count],
        uv_set_names,
        bounds: None,
        stats: ModelStats::default(),
        materials: source.materials.clone(),
        corner_to_logical: Vec::new(),
        skin,
        morph,
        // The clips address nodes and channels, both carried unchanged.
        animations: source.animations.clone(),
        frame_rate: source.frame_rate,
        custom_attributes,
        // Its nodes and materials are the source's, so what glTF said about
        // them still applies.
        gltf: source.gltf.clone(),
    };
    let carry = LevelCarry {
        color_channels: vec![Vec::with_capacity(total_vertices); color_channel_count],
        source_corner: Vec::with_capacity(total_vertices),
        ..LevelCarry::default()
    };
    (model, carry)
}

/// One piece as it goes into the level: its own arrays or, in the corner-run
/// layout, what they expand to.
struct Part<'a> {
    piece: &'a Submesh,
    run: Option<CornerRun>,
    /// The level vertex its first one becomes.
    base: u32,
}

impl Part<'_> {
    fn vertices(&self) -> &[Vertex] {
        self.run
            .as_ref()
            .map_or(&self.piece.vertices, |run| &run.vertices)
    }

    fn indices(&self) -> &[u32] {
        self.run
            .as_ref()
            .map_or(&self.piece.indices, |run| &run.indices)
    }

    fn source_corner(&self) -> &[u32] {
        self.run
            .as_ref()
            .map_or(&self.piece.source_corner, |run| &run.source_corner)
    }

    fn vertex_crease(&self) -> &[f32] {
        self.run
            .as_ref()
            .map_or(&self.piece.vertex_crease, |run| &run.vertex_crease)
    }

    fn colors(&self, channel: usize) -> &[glam::Vec4] {
        self.run
            .as_ref()
            .map_or(&self.piece.color_channels, |run| &run.color_channels)
            .get(channel)
            .map_or(&[], Vec::as_slice)
    }

    fn uvs(&self, channel: usize) -> Option<&[glam::Vec2]> {
        self.run
            .as_ref()
            .map_or(&self.piece.uv_channels, |run| &run.uv_channels)
            .get(channel)
            .map(Vec::as_slice)
    }

    /// The piece's polygons over the level's vertices, its triangles starting at
    /// `triangle_first`.
    fn polygons(&self, triangle_first: u32) -> Option<NodePolygons> {
        let base = self.base;
        let Some(run) = &self.run else {
            let carried = self.piece.polygons.as_ref()?;
            return Some(NodePolygons {
                node: self.piece.node,
                material: self.piece.material,
                triangle_first,
                triangle_face: carried.triangle_face.clone(),
                face_offsets: carried.face_offsets.clone(),
                corners: carried
                    .corners
                    .iter()
                    .map(|&corner| corner + base)
                    .collect(),
                source_face: carried.source_face.clone(),
                face_smoothing: carried.face_smoothing.clone(),
                face_hole: carried.face_hole.clone(),
                face_group: carried.face_group.clone(),
                edges: carried
                    .edges
                    .iter()
                    .map(|edge| [edge[0] + base, edge[1] + base])
                    .collect(),
                source_edge: carried.source_edge.clone(),
                edge_smoothing: carried.edge_smoothing.clone(),
                edge_crease: carried.edge_crease.clone(),
                edge_visibility: carried.edge_visibility.clone(),
            });
        };

        /// A layer over the run's faces, which end with the triangles no carried
        /// face covers. One the piece doesn't carry stays absent.
        fn layer<T: Copy>(values: &[T], faces: usize, missing: T) -> Vec<T> {
            if values.is_empty() {
                return Vec::new();
            }
            (0..faces)
                .map(|face| values.get(face).copied().unwrap_or(missing))
                .collect()
        }
        // Every triangle belongs to a face here, so a piece that carried none has
        // polygons too: its triangles.
        let none = PolygonCarry::default();
        let carried = self.piece.polygons.as_ref().unwrap_or(&none);
        let faces = run.faces.len();
        let mut face_offsets = Vec::with_capacity(faces + 1);
        let mut corners = Vec::with_capacity(run.vertices.len());
        face_offsets.push(0);
        for face in &run.faces {
            corners.extend((0..face.index_count).map(|corner| base + face.first_index + corner));
            face_offsets.push(corners.len() as u32);
        }
        Some(NodePolygons {
            node: self.piece.node,
            material: self.piece.material,
            triangle_first,
            triangle_face: run.to_face.clone(),
            face_offsets,
            corners,
            source_face: (0..faces)
                .map(|face| carried.source_face.get(face).copied().unwrap_or(NO_FACE))
                .collect(),
            face_smoothing: layer(&carried.face_smoothing, faces, false),
            face_hole: layer(&carried.face_hole, faces, false),
            face_group: layer(&carried.face_group, faces, 0),
            // An edge is authored between two *indexed* vertices; in the run each
            // of them appears once per incident face, so the first corner of each
            // stands for it.
            edges: carried
                .edges
                .iter()
                .map(|edge| {
                    [
                        base + run.first_slot(edge[0]),
                        base + run.first_slot(edge[1]),
                    ]
                })
                .collect(),
            source_edge: carried.source_edge.clone(),
            edge_smoothing: carried.edge_smoothing.clone(),
            edge_crease: carried.edge_crease.clone(),
            edge_visibility: carried.edge_visibility.clone(),
        })
    }
}

/// Append one value per vertex of a piece of `count`, or `missing` for each when
/// the piece doesn't carry them, so the level's arrays stay parallel.
fn extend_or_pad<T: Copy>(level: &mut Vec<T>, values: &[T], count: usize, missing: T) {
    if values.len() == count {
        level.extend_from_slice(values);
    } else {
        level.resize(level.len() + count, missing);
    }
}

/// The vertices, the triangles and what each triangle belongs to.
fn push_geometry(model: &mut ModelData, part: &Part<'_>, tags: TagPresence) {
    let (piece, base) = (part.piece, part.base);
    model.vertices.extend_from_slice(part.vertices());
    model
        .indices
        .extend(part.indices().iter().map(|&index| index + base));
    if let Some(run) = &part.run {
        let face_base = model.faces.len() as u32;
        model
            .faces
            .extend(run.faces.iter().map(|face| TopologyFace {
                first_index: face.first_index + base,
                index_count: face.index_count,
            }));
        model
            .triangles
            .to_face
            .extend(run.to_face.iter().map(|&face| face + face_base));
    }
    let triangles = part.indices().len() / 3;
    if tags.node {
        model
            .triangles
            .node
            .extend(std::iter::repeat_n(piece.node, triangles));
    }
    if tags.material {
        model
            .triangles
            .material
            .extend(std::iter::repeat_n(piece.material, triangles));
    }
}

fn push_uvs(model: &mut ModelData, part: &Part<'_>) {
    let vertices = part.vertices();
    for (channel, level) in model.uv_channels.iter_mut().enumerate() {
        match part.uvs(channel) {
            // A piece that kept one set (excluded from an Unwrap that added more)
            // has it on its vertices.
            None if channel == 0 && part.piece.uv_channels.is_empty() => {
                level.extend(vertices.iter().map(|vertex| vertex.uv));
            }
            uvs => extend_or_pad(
                level,
                uvs.unwrap_or_default(),
                vertices.len(),
                glam::Vec2::ZERO,
            ),
        }
    }
}

/// The custom attributes, whose words a piece holds side by side in one row per
/// vertex. In the corner-run layout a corner takes its indexed vertex's words.
fn push_custom(model: &mut ModelData, part: &Part<'_>) {
    if model.custom_attributes.is_empty() {
        return;
    }
    for slot in 0..part.vertices().len() {
        let vertex = part
            .run
            .as_ref()
            .and_then(|run| run.control_point.get(slot))
            .map_or(slot, |&vertex| vertex as usize);
        let mut words = part.piece.custom.row(vertex);
        for attribute in &mut model.custom_attributes {
            let width = attribute.width();
            match words.split_at_checked(width) {
                Some((own, rest)) => {
                    attribute.values.extend_from_slice(own);
                    words = rest;
                }
                None => attribute.values.resize(attribute.values.len() + width, 0),
            }
        }
    }
}

/// The skin weights and blend shapes, a row per *indexed* vertex whichever layout
/// the level is in — `corner_to_logical` is what projects them onto the corners.
fn push_deform_rows(model: &mut ModelData, piece: &Submesh) {
    if let Some(skin) = &mut model.skin {
        for vertex in 0..piece.vertices.len() {
            for &(cluster, weight) in piece.skin.row(vertex) {
                skin.bones.push(
                    skin.clusters
                        .get(cluster as usize)
                        .map_or(u32::MAX, |entry| entry.bone),
                );
                skin.weights.push(weight);
                skin.influence_cluster.push(cluster);
            }
            skin.offsets.push(skin.bones.len() as u32);
        }
    }
    if let Some(morph) = &mut model.morph {
        for vertex in 0..piece.vertices.len() {
            for entry in piece.morph.row(vertex) {
                morph.shape.push(entry.shape);
                morph.position.push(entry.position);
                morph.normal.push(entry.normal);
            }
            morph.offsets.push(morph.shape.len() as u32);
        }
    }
}

/// What the export needs beside the model for each of the level's vertices.
fn push_corners(carry: &mut LevelCarry, part: &Part<'_>, indexed_base: u32, any_crease: bool) {
    let count = part.vertices().len();
    if let Some(run) = &part.run {
        carry.control_point.extend(
            run.control_point
                .iter()
                .map(|&vertex| vertex + indexed_base),
        );
    }
    extend_or_pad(
        &mut carry.source_corner,
        part.source_corner(),
        count,
        u32::MAX,
    );
    for (channel, level) in carry.color_channels.iter_mut().enumerate() {
        extend_or_pad(level, part.colors(channel), count, glam::Vec4::ONE);
    }
    if any_crease {
        extend_or_pad(&mut carry.vertex_crease, part.vertex_crease(), count, 0.0);
    }
}

/// The export's further skin layers and dual-quaternion weights. Unlike the
/// deform tables these address *level* vertices, so in the corner-run layout one
/// indexed vertex's row is written to each of its corners.
fn push_extra_rows(carry: &mut LevelCarry, part: &Part<'_>) {
    let (piece, base) = (part.piece, part.base);
    // Both are rare (a second skin deformer, a dual-quaternion blend weight), so
    // the corner table is built only when one is present rather than on every
    // piece.
    if piece.extra_skins.iter().all(|layer| layer.is_empty()) && piece.dq_weight.is_empty() {
        return;
    }
    let mut corner_table: Vec<Vec<u32>> = Vec::new();
    if let Some(run) = &part.run {
        corner_table.resize(piece.vertices.len(), Vec::new());
        for (slot, &point) in run.control_point.iter().enumerate() {
            if let Some(corners) = corner_table.get_mut(point as usize) {
                corners.push(base + slot as u32);
            }
        }
    }
    let corners_of = |vertex: usize| -> Vec<u32> {
        match corner_table.get(vertex) {
            Some(corners) => corners.clone(),
            None => vec![base + vertex as u32],
        }
    };
    for (layer, rows) in piece.extra_skins.iter().enumerate() {
        if rows.is_empty() {
            continue;
        }
        let slot = match carry
            .extra_skins
            .iter()
            .position(|entry| entry.node == piece.node && entry.layer == layer)
        {
            Some(slot) => slot,
            None => {
                carry.extra_skins.push(LevelSkinLayer {
                    node: piece.node,
                    layer,
                    influences: Vec::new(),
                });
                carry.extra_skins.len() - 1
            }
        };
        for vertex in 0..piece.vertices.len() {
            for &(cluster, weight) in rows.row(vertex) {
                for corner in corners_of(vertex) {
                    carry.extra_skins[slot]
                        .influences
                        .push((corner, cluster, weight));
                }
            }
        }
    }
    for vertex in 0..piece.vertices.len() {
        for &weight in piece.dq_weight.row(vertex) {
            for corner in corners_of(vertex) {
                carry.dq_weights.push((corner, weight));
            }
        }
    }
}

/// Check the finished level and fill in what is measured from it: the stats and
/// the bounds.
fn measure(
    model: &mut ModelData,
    source: &ModelData,
    carry: &LevelCarry,
    indexed_vertices: usize,
    warnings: &mut Warnings,
) {
    // The stats first: `validate_deform` reads the logical count off them.
    model.stats = measured_stats(model, source, carry, indexed_vertices);
    debug_assert!(
        model
            .triangles
            .validate(
                model.indices.len() / 3,
                model.faces.len(),
                model.materials.len(),
                model.nodes.len(),
            )
            .is_ok(),
        "the assembled level's per-triangle tags drifted: {:?}",
        model.triangles.validate(
            model.indices.len() / 3,
            model.faces.len(),
            model.materials.len(),
            model.nodes.len(),
        )
    );
    if let Err(error) = model.validate_deform() {
        // Never publish a table the funnel guard rejects; the level draws as
        // static geometry and the user hears why.
        warnings.push(OptWarning::DeformDropped {
            detail: error.to_string(),
        });
        model.corner_to_logical = Vec::new();
        model.skin = None;
        model.morph = None;
        model.animations = Vec::new();
        model.stats = measured_stats(model, source, carry, indexed_vertices);
    }
    // A deforming level rests in the file's default pose like the source does;
    // its bounds are measured through the same deformation.
    if model.needs_deform() {
        let ctx = AnimContext::new(model);
        model.bounds = anim::rest_bounds(model, &ctx);
    } else {
        model.recompute_bounds();
    }
}
