//! One level's geometry, regrouped into a mesh per source node.
//!
//! [`build_mesh`] runs seven phases over each group, each its own function
//! below: rebake into the node's local space, validate the indices, emit the
//! points, map the source faces, assign a material per face, carry the polygon
//! edges, lay the normals, UVs and colours over the faces' corners, and name the
//! geometry.

use std::collections::{HashMap, HashSet};
use std::ffi::CString;

use glam::{Mat3, Mat4, Vec4};
use review_model::extras::MeshExtras;
use review_model::{ModelData, SourceExtras};

use crate::process::{LevelCarry, NodePolygons};
use crate::stack::HierarchyMode;
use crate::submesh::NO_FACE;

use super::*;

/// One mesh's worth of a processed level: the triangles owned by a single source
/// node, and the compacted vertex set they reference.
pub(crate) struct NodeGroup {
    /// Index into `ModelData::nodes`, or `None` when the model carries no node
    /// tags (everything then becomes one mesh).
    pub(crate) source_node: Option<usize>,
    /// Triangle indices into the level's index buffer.
    pub(crate) triangles: Vec<usize>,
}

/// Split a processed level into per-source-node groups, in first-seen order.
pub(crate) fn group_by_node(model: &ModelData) -> Vec<NodeGroup> {
    let triangle_count = model.indices.len() / 3;
    if triangle_count == 0 {
        return Vec::new();
    }
    if model.triangles.node.len() != triangle_count {
        return vec![NodeGroup {
            source_node: None,
            triangles: (0..triangle_count).collect(),
        }];
    }

    // In first-appearance order, found through a map: a linear search of the
    // groups seen so far is triangles x nodes on a scene of many objects.
    let mut slot_of: HashMap<u32, usize> = HashMap::new();
    let mut groups: Vec<NodeGroup> = Vec::new();
    for (triangle, &node) in model.triangles.node.iter().enumerate() {
        let slot = *slot_of.entry(node).or_insert_with(|| {
            groups.push(NodeGroup {
                source_node: Some(node as usize),
                triangles: Vec::new(),
            });
            groups.len() - 1
        });
        groups[slot].triangles.push(triangle);
    }
    groups
}

/// Build one mesh's arrays from `group`'s triangles: the points they reach (the
/// vertices of the level that `points` says are one), and the polygon-vertex
/// stream cut into the source faces the level's carry preserved — a triangle no
/// face survived for goes out as a triangle.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_mesh(
    model: &ModelData,
    carry: &LevelCarry,
    points: &[u32],
    group: &NodeGroup,
    node: i32,
    suffix_level: Option<usize>,
    hierarchy: HierarchyMode,
    source: &ModelData,
    extras: Option<&SourceExtras>,
    unit: UnitScale,
) -> MeshData {
    let source_node = group.source_node.and_then(|index| source.nodes.get(index));
    let part = group
        .source_node
        .zip(extras)
        .and_then(|(index, extras)| extras.mesh_of_node(index as u32));

    let LocalFrame {
        to_local,
        normal_to_local,
        direction_to_local,
        mirrored,
    } = local_frame(hierarchy, source_node, group, extras);

    let vertices: Vec<u32> = group
        .triangles
        .iter()
        .flat_map(|&triangle| &model.indices[triangle * 3..triangle * 3 + 3])
        .copied()
        .collect();
    let authored = Authored::new(
        source,
        extras,
        carry,
        group.source_node,
        vertices.iter().copied(),
    );
    let write_tangents = authored.tangents();
    // Import works in the baked world space and the file in the node's: a
    // mirroring node turns a basis's handedness over between the two, so the
    // world-space sign the viewer holds goes out flipped there.
    let handedness_to_local =
        direction_to_local.map_or(1.0, |matrix| matrix.determinant().signum());
    // The further colour sets this part really had: the level carries the
    // widest part's count for every vertex, and a part with fewer sets would
    // otherwise gain phantom white ones.
    let color_set_count = match part {
        Some(part) => carry.color_channels.len().min(
            part.color_sets
                .iter()
                .filter(|set| !set.values.is_empty())
                .count(),
        ),
        None => carry.color_channels.len(),
    };
    let has_crease = !carry.vertex_crease.is_empty();

    // A map rather than a slot per level vertex: a scene exports one mesh per
    // node, and a buffer the size of the whole level for each of them made the
    // export cost nodes x vertices.
    let mut written_point: HashMap<u32, i32> = HashMap::new();
    // Per written point, a level vertex standing for it — what the per-vertex
    // carries (source corners, skin rows) are looked up through.
    let mut level_vertices: Vec<u32> = Vec::new();
    let mut positions: Vec<f64> = Vec::new();
    let mut vertex_crease: Vec<f64> = Vec::new();

    // An out-of-range index means a malformed mesh, and the whole triangle has
    // to go: emitting the corners that are in range would leave an index buffer
    // that is no longer a multiple of three and shift every later triangle by
    // one. Every loop below walks `group.triangles`, so every one consults this.
    let whole_triangle = |triangle: usize| {
        model.indices[triangle * 3..triangle * 3 + 3]
            .iter()
            .all(|&index| (index as usize) < model.vertices.len())
    };

    // The written point of a level vertex, emitted on first use.
    let mut point_of = |vertex: u32| -> i32 {
        let next = level_vertices.len() as i32;
        let slot = *written_point.entry(points[vertex as usize]).or_insert(next);
        if slot < next {
            return slot;
        }
        level_vertices.push(vertex);

        // Under `Rebuild` the node's own inverse hands back the source file's
        // unit already — import parks the unit normalization in the node
        // transforms, and the chain reproduces it at the top of the exported
        // hierarchy. Flat geometry keeps world meters and is the one place the
        // factor is applied directly (see `UnitScale::per_meter`).
        let position = model.vertices[vertex as usize].position;
        let position = match to_local {
            Some(inverse) => inverse.transform_point3(position),
            None => unit.per_meter * position,
        };
        positions.extend(position.to_array().map(f64::from));
        if has_crease {
            let crease = carry.vertex_crease.get(vertex as usize).copied();
            vertex_crease.push(f64::from(crease.unwrap_or(0.0)));
        }
        slot
    };

    let CarriedFaces {
        pieces,
        face_of_triangle,
        any_face_smoothing,
        any_face_hole,
        any_face_group,
        any_edge_smoothing,
        any_edge_crease,
        any_edge_visibility,
    } = carried_faces(carry, group);

    // Per-face material, expressed as indices into this mesh's own slot list —
    // which is the order the bridge connects them to the node in.
    let triangle_count = model.indices.len() / 3;
    let has_material = model.triangles.material.len() == triangle_count;
    let mut material_slots: Vec<i32> = Vec::new();
    let slot_of = |global: u32, material_slots: &mut Vec<i32>| -> i32 {
        // The no-material sentinel maps to slot 0 of an empty list, which the
        // bridge writes as "no material".
        if global == u32::MAX || global as usize >= source.materials.len() {
            return 0;
        }
        match material_slots
            .iter()
            .position(|&seen| seen == global as i32)
        {
            Some(slot) => slot as i32,
            None => {
                material_slots.push(global as i32);
                (material_slots.len() - 1) as i32
            }
        }
    };

    let mut indices: Vec<i32> = Vec::with_capacity(group.triangles.len() * 3);
    // Parallel to `indices`: the level vertex each corner came from, which has
    // the corner's own normal, UVs and colours.
    let mut corner_vertices: Vec<u32> = Vec::with_capacity(group.triangles.len() * 3);
    let mut face_offsets: Vec<i32> = vec![0];
    let mut face_sources: Vec<u32> = Vec::new();
    let mut face_materials: Vec<i32> = Vec::new();
    let mut face_smoothing: Vec<u8> = Vec::new();
    let mut face_hole: Vec<u8> = Vec::new();
    let mut face_group: Vec<i32> = Vec::new();
    // (local a, local b) of every polygon edge -> the corner it starts at.
    let mut corner_of_edge: HashMap<(i32, i32), i32> = HashMap::new();
    let mut emitted_faces: HashSet<(usize, usize)> = HashSet::new();
    let mut written_triangles = 0usize;

    let mut push_face = |corners: &[u32], material: i32, layers: (bool, bool, i32)| {
        let first = indices.len();
        // The model winds every face outwards in the world; back in a mirroring
        // node's own space the same face runs the other way. From the same first
        // corner, so a face that only passed through goes out as it came in.
        corner_vertices.extend_from_slice(corners);
        if mirrored {
            corner_vertices[first + 1..].reverse();
        }
        indices.extend(
            corner_vertices[first..]
                .iter()
                .map(|&vertex| point_of(vertex)),
        );
        face_offsets.push(indices.len() as i32);
        face_materials.push(material);
        if any_face_smoothing {
            face_smoothing.push(u8::from(layers.0));
        }
        if any_face_hole {
            face_hole.push(u8::from(layers.1));
        }
        if any_face_group {
            face_group.push(layers.2);
        }
        let written = &indices[first..];
        for (offset, &corner) in written.iter().enumerate() {
            let next = written[(offset + 1) % written.len()];
            corner_of_edge
                .entry((corner, next))
                .or_insert((first + offset) as i32);
        }
        written_triangles += corners.len().saturating_sub(2);
    };

    for &triangle in &group.triangles {
        if !whole_triangle(triangle) {
            continue;
        }
        let material = if has_material {
            slot_of(model.triangles.material[triangle], &mut material_slots)
        } else {
            0
        };
        // A carried face whose corners do not all name a vertex of this level
        // is malformed; its triangle still is not, so it goes out as one.
        let carried = face_of_triangle
            .get(&triangle)
            .filter(|&&(piece_index, face)| {
                pieces[piece_index]
                    .face(face)
                    .iter()
                    .all(|&global| (global as usize) < model.vertices.len())
            });
        match carried {
            Some(&(piece_index, face)) => {
                if !emitted_faces.insert((piece_index, face)) {
                    continue;
                }
                let piece = pieces[piece_index];
                let layers = (
                    piece.face_smoothing.get(face).copied().unwrap_or(false),
                    piece.face_hole.get(face).copied().unwrap_or(false),
                    piece.face_group.get(face).copied().unwrap_or(0) as i32,
                );
                push_face(piece.face(face), material, layers);
                face_sources.push(piece.source_face.get(face).copied().unwrap_or(u32::MAX));
            }
            None => {
                let corners = &model.indices[triangle * 3..triangle * 3 + 3];
                push_face(corners, material, (false, false, 0));
                face_sources.push(u32::MAX);
            }
        }
    }
    if material_slots.len() <= 1 {
        // The bridge only reads per-face assignment for a multi-material mesh.
        face_materials.clear();
    }

    let EdgeStreams {
        edges,
        edge_sources,
        edge_smoothing,
        edge_crease,
        edge_visibility,
    } = edge_streams(
        &pieces,
        // An authored edge names two *level* vertices.
        &|vertex| {
            let point = points.get(vertex as usize)?;
            written_point.get(point).copied()
        },
        &corner_of_edge,
        (any_edge_smoothing, any_edge_crease, any_edge_visibility),
    );

    // The geometry element keeps its own authored name when it had one: a node
    // and its mesh are named separately, in FBX and in glTF.
    let name = part
        .map(|part| part.name.clone())
        .or_else(|| gltf_node(source, group.source_node)?.mesh_name.clone())
        .filter(|name| !name.is_empty())
        .or_else(|| source_node.map(|node| node.name.clone()))
        .unwrap_or_else(|| model.name.clone());
    let name = match suffix_level {
        Some(level) => level_name(&name, level, true),
        None => name,
    };

    // FBX keeps a normal per point or per corner. The points of a smooth surface
    // have one each, and it is a sixth of the numbers there.
    let shaded_alike = |(&vertex, &point): (&u32, &i32)| {
        let a = &model.vertices[vertex as usize];
        let b = &model.vertices[level_vertices[point as usize] as usize];
        a.normal == b.normal && (!write_tangents || a.tangent == b.tangent)
    };
    let basis_per_corner = !corner_vertices.iter().zip(&indices).all(shaded_alike);
    let basis_vertices = if basis_per_corner {
        &corner_vertices
    } else {
        &level_vertices
    };
    let mut normals: Vec<f64> = Vec::with_capacity(basis_vertices.len() * 3);
    let mut tangents: Vec<f64> = Vec::new();
    for &vertex in basis_vertices {
        let vertex = &model.vertices[vertex as usize];
        // Directions, so the unit factor never touches them; they do need
        // renormalizing after a non-uniform scale.
        let normal = match normal_to_local {
            Some(matrix) => (matrix * vertex.normal).normalize_or(vertex.normal),
            None => vertex.normal,
        };
        normals.extend(normal.to_array().map(f64::from));
        if write_tangents {
            let tangent = vertex.tangent.truncate();
            let tangent = match direction_to_local {
                Some(matrix) => (matrix * tangent).normalize_or(tangent),
                None => tangent,
            };
            let handedness = vertex.tangent.w * handedness_to_local;
            tangents.extend(tangent.extend(handedness).to_array().map(f64::from));
        }
    }

    let vertex_count = level_vertices.len();
    let uv_names = uv_set_names(model, part, authored.uv_sets(model, &vertices));
    let uv_set = |(set, name): (usize, CString)| {
        corner_set(name, &corner_vertices, &indices, vertex_count, |vertex| {
            model.uv_for_channel(vertex, set).to_array()
        })
    };
    let uv_sets: Vec<CornerSet> = uv_names.into_iter().enumerate().map(uv_set).collect();
    let color_set = |name: &str, color: &dyn Fn(usize) -> Vec4| {
        let name = c_string_or_empty(name);
        corner_set(name, &corner_vertices, &indices, vertex_count, |vertex| {
            color(vertex).to_array()
        })
    };
    // Colour set 0 is the vertex colours themselves. It goes out when the part
    // had a colour set, or when the level's colours are anything but the white
    // import fills a mesh without one with — a baked AO, say. Otherwise a mesh
    // with no colours would come back with an all-white layer it never had.
    let first_color = |vertex: usize| model.vertices[vertex].vertex_color;
    let colored = |&vertex: &u32| first_color(vertex as usize) != Vec4::ONE;
    let mut color_sets: Vec<CornerSet> = Vec::new();
    if authored.colors() || corner_vertices.iter().any(colored) {
        let name = part.and_then(|part| part.color_sets.first());
        color_sets.push(color_set(name.map_or("", |set| &set.name), &first_color));
    }
    let further_names: Vec<&str> = part.map_or_else(Vec::new, |part| {
        let sets = part.color_sets.iter().filter(|set| !set.values.is_empty());
        sets.map(|set| set.name.as_str()).collect()
    });
    for (channel, colors) in carry.color_channels[..color_set_count].iter().enumerate() {
        // Channel `c` of the carry is the `c`-th set of the part that has values
        // of its own, which is the order `submesh` laid them out in.
        let fallback = format!("Col{}", channel + 1);
        let name = further_names.get(channel).copied();
        let name = name.filter(|name| !name.is_empty()).unwrap_or(&fallback);
        color_sets.push(color_set(name, &|vertex| {
            colors.get(vertex).copied().unwrap_or(Vec4::ONE)
        }));
    }

    let source_corners: Vec<u32> = level_vertices
        .iter()
        .map(|&level_vertex| {
            carry
                .source_corner
                .get(level_vertex as usize)
                .copied()
                .unwrap_or(u32::MAX)
        })
        .collect();
    MeshData {
        name: c_string(&name, "Mesh"),
        node,
        positions,
        indices,
        face_offsets,
        triangle_count: written_triangles,
        vertex_count,
        basis_per_corner,
        normals,
        tangents,
        uv_sets,
        color_sets,
        material_slots,
        face_materials,
        face_smoothing,
        face_hole,
        face_group,
        edges,
        edge_smoothing,
        edge_crease,
        edge_visibility,
        vertex_crease,
        props: PropRange::default(),
        level_vertices,
        source_corners,
        face_sources,
        edge_sources,
        channel_sources: Vec::new(),
        skins: Vec::new(),
        blend_channels: Vec::new(),
    }
}

/// Lay one UV or colour set over the polygon-vertex stream `points`, whose
/// corners read their values through the level vertices `corners`.
///
/// Every value a point has goes in once, and two points never share one, whatever
/// it is: Maya and 3ds Max join UVs by the entry they name, so the entries are
/// what says where a set is cut and where it goes on.
fn corner_set<const N: usize>(
    name: CString,
    corners: &[u32],
    points: &[i32],
    point_count: usize,
    value: impl Fn(usize) -> [f32; N],
) -> CornerSet {
    const NONE: i32 = -1;
    let mut set = CornerSet {
        name,
        values: Vec::with_capacity(point_count * N),
        indices: Vec::with_capacity(corners.len()),
    };
    // The entries of one point, as a chain from its newest one back.
    let mut newest = vec![NONE; point_count];
    let mut entries: Vec<([u32; N], i32)> = Vec::with_capacity(point_count);
    for (&corner, &point) in corners.iter().zip(points) {
        let value = value(corner as usize);
        let bits = value.map(f32::to_bits);
        let mut entry = newest[point as usize];
        while entry != NONE && entries[entry as usize].0 != bits {
            entry = entries[entry as usize].1;
        }
        if entry == NONE {
            entry = entries.len() as i32;
            entries.push((bits, newest[point as usize]));
            newest[point as usize] = entry;
            set.values.extend(value.map(f64::from));
        }
        set.indices.push(entry);
    }
    set
}

/// The names of the first `count` UV sets of a part: its own, or for one it did
/// not have the level's name for that place.
fn uv_set_names(level: &ModelData, part: Option<&MeshExtras>, count: usize) -> Vec<CString> {
    let mut names: Vec<String> = Vec::with_capacity(count);
    for set in 0..count {
        let own = part.and_then(|part| Some(&part.uv_sets.get(set)?.name));
        let shared = level.uv_set_names.get(set);
        let shared = shared.filter(|&name| !names.contains(name));
        let name = own.filter(|name| !name.is_empty()).or(shared);
        let name = name.filter(|name| !name.is_empty()).cloned();
        names.push(name.unwrap_or_else(|| format!("UVMap{set}")));
    }
    names.iter().map(|name| c_string(name, "UVMap")).collect()
}

/// The maps that take world-baked geometry back into its node's local space.
///
/// All three are `None`, and nothing is mirrored, when the geometry stays in
/// world space — a flattened hierarchy, a node with no inverse, or no source
/// node at all.
struct LocalFrame {
    /// Positions.
    to_local: Option<Mat4>,
    /// Normals.
    normal_to_local: Option<Mat3>,
    /// Tangents and other surface directions.
    direction_to_local: Option<Mat3>,
    /// Whether the way back mirrors, which turns every face over with it.
    mirrored: bool,
}

/// Build the [`LocalFrame`] for one node's geometry.
///
/// Geometry is world-baked; under `Rebuild` it has to move back into the owning
/// node's local space, or it would be transformed twice on import. With the
/// capture that space is the *geometry* space — the node's geometric transform
/// (written back as its `Geometric*` properties) sits between the two.
fn local_frame(
    hierarchy: HierarchyMode,
    source_node: Option<&review_model::SceneNode>,
    group: &NodeGroup,
    extras: Option<&SourceExtras>,
) -> LocalFrame {
    let node_world = (hierarchy == HierarchyMode::Rebuild)
        .then(|| {
            let node = source_node?;
            let geometry_to_node = group
                .source_node
                .zip(extras)
                .and_then(|(index, extras)| extras.nodes.get(index))
                .map_or(Mat4::IDENTITY, |authored| authored.geometry_to_node);
            let world = node.transform * geometry_to_node;
            world.inverse().is_finite().then_some(world)
        })
        .flatten();
    let to_local = node_world.map(|world| world.inverse());
    LocalFrame {
        to_local,
        // A normal rides the *inverse transpose* of the map its positions take,
        // and that map is `to_local` — so the normal's matrix is the transpose
        // of the node's own world transform, not of its inverse. The two agree
        // for a uniform scale, which is why only a rotated node shows the
        // difference: it rotates every normal the wrong way round.
        normal_to_local: node_world.map(|world| Mat3::from_mat4(world).transpose()),
        // Tangents are directions along the surface, so they take the same map
        // as the positions (without the translation), not the normal's.
        direction_to_local: to_local.map(Mat3::from_mat4),
        mirrored: node_world.is_some_and(review_model::mirrors),
    }
}

/// The source faces this node's geometry still belongs to, and which of their
/// layers anything authored.
struct CarriedFaces<'a> {
    /// The carry pieces that belong to this node.
    pieces: Vec<&'a NodePolygons>,
    /// Level triangle -> (piece, face within it).
    face_of_triangle: HashMap<usize, (usize, usize)>,
    any_face_smoothing: bool,
    any_face_hole: bool,
    any_face_group: bool,
    any_edge_smoothing: bool,
    any_edge_crease: bool,
    any_edge_visibility: bool,
}

/// Which carried face each level triangle belongs to, for this node's pieces.
fn carried_faces<'a>(carry: &'a LevelCarry, group: &NodeGroup) -> CarriedFaces<'a> {
    let pieces: Vec<&NodePolygons> = carry
        .polygons
        .iter()
        .filter(|piece| group.source_node == Some(piece.node as usize))
        .collect();
    let mut face_of_triangle: HashMap<usize, (usize, usize)> = HashMap::new();
    for (piece_index, piece) in pieces.iter().enumerate() {
        for (offset, &face) in piece.triangle_face.iter().enumerate() {
            if face != NO_FACE {
                face_of_triangle.insert(
                    piece.triangle_first as usize + offset,
                    (piece_index, face as usize),
                );
            }
        }
    }
    CarriedFaces {
        any_face_smoothing: pieces.iter().any(|piece| !piece.face_smoothing.is_empty()),
        any_face_hole: pieces.iter().any(|piece| !piece.face_hole.is_empty()),
        any_face_group: pieces.iter().any(|piece| !piece.face_group.is_empty()),
        any_edge_smoothing: pieces.iter().any(|piece| !piece.edge_smoothing.is_empty()),
        any_edge_crease: pieces.iter().any(|piece| !piece.edge_crease.is_empty()),
        any_edge_visibility: pieces.iter().any(|piece| !piece.edge_visibility.is_empty()),
        pieces,
        face_of_triangle,
    }
}

/// The polygon edges of one mesh, and the layers over them.
struct EdgeStreams {
    /// Each edge as the corner it starts at.
    edges: Vec<i32>,
    edge_sources: Vec<u32>,
    edge_smoothing: Vec<u8>,
    edge_crease: Vec<f64>,
    edge_visibility: Vec<u8>,
}

/// Name each carried edge by the corner it starts at in the stream just built.
///
/// An edge whose face the level no longer has cannot be named, and is dropped. An
/// operation that gave the two sides of an edge their own vertices carries it
/// once per side, and between points it is one edge again.
fn edge_streams(
    pieces: &[&NodePolygons],
    point_of: &dyn Fn(u32) -> Option<i32>,
    corner_of_edge: &HashMap<(i32, i32), i32>,
    layers: (bool, bool, bool),
) -> EdgeStreams {
    let (any_smoothing, any_crease, any_visibility) = layers;
    let mut out = EdgeStreams {
        edges: Vec::new(),
        edge_sources: Vec::new(),
        edge_smoothing: Vec::new(),
        edge_crease: Vec::new(),
        edge_visibility: Vec::new(),
    };
    let mut named: HashSet<i32> = HashSet::new();
    for piece in pieces {
        for (index, edge) in piece.edges.iter().enumerate() {
            let (Some(a), Some(b)) = (point_of(edge[0]), point_of(edge[1])) else {
                continue;
            };
            let Some(&corner) = corner_of_edge
                .get(&(a, b))
                .or_else(|| corner_of_edge.get(&(b, a)))
            else {
                continue;
            };
            if !named.insert(corner) {
                continue;
            }
            out.edges.push(corner);
            out.edge_sources
                .push(piece.source_edge.get(index).copied().unwrap_or(u32::MAX));
            if any_smoothing {
                out.edge_smoothing.push(u8::from(
                    piece.edge_smoothing.get(index).copied().unwrap_or(false),
                ));
            }
            if any_crease {
                out.edge_crease.push(f64::from(
                    piece.edge_crease.get(index).copied().unwrap_or(0.0),
                ));
            }
            if any_visibility {
                out.edge_visibility.push(u8::from(
                    piece.edge_visibility.get(index).copied().unwrap_or(true),
                ));
            }
        }
    }
    out
}
