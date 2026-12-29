//! The vertex everything in the scene is drawn from, packed into 32 bytes, and the
//! deform lanes kept beside it.
//!
//! A mesh is one vertex per face corner, so its size is what decides how big a model
//! can be shown: one buffer holds 2 GB at most (`rhi::make::MAX_BUFFER_BYTES`), and
//! on Direct3D 11 a card promises only a quarter of its memory to any one of them. So a
//! vertex keeps in full only what shows when it is rounded, its position and its UV:
//!
//! - a normal or a tangent is a direction, folded onto the octahedral map and kept as
//!   two whole numbers (within 0.006 degrees for a normal, 0.03 for a tangent);
//! - a colour is a byte a channel;
//! - the deform lane, which only a model that moves has, is a buffer of its own
//!   ([`SceneVertices`]), and a flag in the vertex says whether to look in it.
//!
//! None of this is measured: statistics, checks and exports read
//! [`review_model::ModelData`], which holds everything as it was imported.
//! `review.glsl`'s `vertex_packing` is what undoes it (invariant 11).

use std::ffi::CStr;
use std::ops::Deref;

use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3};

use crate::geometry::deform::NO_DEFORM;
use crate::rhi::{Bindings, GpuResult, StorageBuffer, VertexBuffer};
use crate::shaders::{assert_same_layout, generated};

/// One vertex, as `vs_main` takes it and as the pulling programs read it.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug, PartialEq)]
pub(crate) struct SceneVertex {
    pub(crate) position: [f32; 3],
    /// Where the normal lies on the octahedral map: x in the low half, y in the high,
    /// each a signed 16-bit fraction. Nothing under [`FLAT`].
    pub(super) normal: u32,
    pub(crate) uv: [f32; 2],
    /// The same for the tangent in signed 14-bit fractions, x lowest, and the flags
    /// above them.
    pub(super) tangent: u32,
    /// Gamma-space RGBA: the model's vertex colour on the mesh, and what an overlay is
    /// drawn in. The material base color / smoothness come from the `material` uniform
    /// block, not per vertex.
    pub(crate) color: [u8; 4],
}

// The flags, in the four bits the tangent leaves. `review.glsl` has them as `VERTEX_*`.

/// No normal: an overlay, which `fs_main` draws in its own colour.
const FLAT: u32 = 1 << 28;
/// The vertex has a deform lane, in the buffer beside the vertices.
const MOVES: u32 = 1 << 29;
/// The tangent's handedness is -1.
const LEFT_HANDED: u32 = 1 << 30;
const NO_TANGENT: u32 = 1 << 31;

// Byte-size lock against the shader's vertex input + `SCENE_VERTEX_LAYOUT` - the
// per-field pins live in the layout test beside the pipelines.
const _: () = assert!(size_of::<SceneVertex>() == 32);
// Vertex buffers are read a second way, as the `line_vertices` storage buffer (binding
// 16): the mesh's own for the wireframe, each line view's for the rest. So the vertex is
// pinned against that struct too, which spells it out as eight scalars.
const _: () = assert!(size_of::<SceneVertex>() == size_of::<generated::Linevertex>());
assert_same_layout!(SceneVertex => generated::Linevertex, {
    position => px,
    normal => normal,
    uv => u,
    tangent => tangent,
    color => color,
});
// A lane uploads as a bare `[u32; 4]`, so the shader's entry must stay four scalars.
const _: () = assert!(size_of::<[u32; 4]>() == size_of::<generated::Deformlane>());

impl SceneVertex {
    /// Where each field starts, for the layout test beside the pipelines.
    #[cfg(test)]
    pub(super) const FIELD_OFFSETS: [usize; 5] = [
        std::mem::offset_of!(Self, position),
        std::mem::offset_of!(Self, normal),
        std::mem::offset_of!(Self, uv),
        std::mem::offset_of!(Self, tangent),
        std::mem::offset_of!(Self, color),
    ];

    /// A vertex of a surface: one with a normal, which is lit. A normal too short to
    /// have a direction makes it a [`Self::flat`] one.
    pub(crate) fn surface(
        position: [f32; 3],
        normal: [f32; 3],
        uv: [f32; 2],
        tangent: [f32; 4],
        color: [f32; 4],
    ) -> Self {
        let [x, y, z, handedness] = tangent;
        let mut tangent = match octahedral(Vec3::new(x, y, z)) {
            Some(folded) => pack(folded, 14),
            None => NO_TANGENT,
        };
        if handedness < 0.0 {
            tangent |= LEFT_HANDED;
        }
        let normal = match octahedral(Vec3::from_array(normal)) {
            Some(folded) => pack(folded, 16),
            None => {
                tangent |= FLAT;
                0
            }
        };
        Self {
            position,
            normal,
            uv,
            tangent,
            color: color_bytes(color),
        }
    }

    /// A vertex of an overlay, drawn in `color` whatever the light.
    pub(crate) fn flat(position: [f32; 3], color: [f32; 4]) -> Self {
        Self {
            position,
            normal: 0,
            uv: [0.0; 2],
            tangent: FLAT | NO_TANGENT,
            color: color_bytes(color),
        }
    }

    /// The same vertex moving with `lane`, which goes in the buffer of lanes at the
    /// vertex's own place. One with neither influences nor shapes to it is not moved.
    pub(crate) fn moving(mut self, lane: [u32; 4]) -> Self {
        let [_, influences, _, shapes] = lane;
        if influences != 0 || shapes != 0 {
            self.tangent |= MOVES;
        }
        self
    }

    fn moves(&self) -> bool {
        self.tangent & MOVES != 0
    }

    /// What `review.glsl`'s `unpack_normal` makes of it.
    #[cfg(test)]
    pub(crate) fn unpacked_normal(&self) -> Vec3 {
        if self.tangent & FLAT != 0 {
            return Vec3::ZERO;
        }
        unpack(self.normal, 16)
    }
}

/// `color`, given in 0..1, as the shader's `unpack_color` reads it.
pub(crate) fn color_bytes(color: [f32; 4]) -> [u8; 4] {
    color.map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// The direction of `vector` on the octahedral map: the sphere pressed onto an
/// octahedron, whose lower half is folded out over the corners of a square from -1 to 1.
/// `None` where it has no direction, being too short or not a number.
fn octahedral(vector: Vec3) -> Option<Vec2> {
    /// The square of the length `fs_main` takes for no normal at all.
    const SHORTEST_SQUARED: f32 = 1e-6;
    if !(vector.length_squared() >= SHORTEST_SQUARED && vector.is_finite()) {
        return None;
    }
    let on_octahedron = vector / vector.abs().element_sum();
    let flat = on_octahedron.truncate();
    if on_octahedron.z >= 0.0 {
        return Some(flat);
    }
    let side = Vec2::new(
        if flat.x >= 0.0 { 1.0 } else { -1.0 },
        if flat.y >= 0.0 { 1.0 } else { -1.0 },
    );
    Some((Vec2::ONE - Vec2::new(flat.y, flat.x).abs()) * side)
}

/// Two fractions from -1 to 1 as signed whole numbers of `bits` bits, x lowest.
fn pack(folded: Vec2, bits: u32) -> u32 {
    let largest = ((1 << (bits - 1)) - 1) as f32;
    let mask = (1 << bits) - 1;
    let whole = |value: f32| (value * largest).round() as i32 as u32 & mask;
    whole(folded.x) | whole(folded.y) << bits
}

/// `review.glsl`'s `octahedral_direction`, of two fractions of `bits` bits.
#[cfg(test)]
fn unpack(word: u32, bits: u32) -> Vec3 {
    let fraction = |shift: u32| {
        let whole = (word >> shift << (32 - bits)) as i32 >> (32 - bits);
        whole as f32 / ((1 << (bits - 1)) - 1) as f32
    };
    let (x, y) = (fraction(0), fraction(bits));
    let mut v = Vec3::new(x, y, 1.0 - x.abs() - y.abs());
    if v.z < 0.0 {
        v.x = (1.0 - y.abs()) * if x >= 0.0 { 1.0 } else { -1.0 };
        v.y = (1.0 - x.abs()) * if y >= 0.0 { 1.0 } else { -1.0 };
    }
    v.normalize()
}

/// What a geometry builder makes: vertices, with their deform lanes beside them once
/// any of them moves.
#[derive(Clone, Default)]
pub(crate) struct VertexList {
    vertices: Vec<SceneVertex>,
    /// One per vertex, or none at all while nothing in the list moves.
    lanes: Vec<[u32; 4]>,
}

impl VertexList {
    pub(crate) fn with_capacity(vertices: usize) -> Self {
        Self {
            vertices: Vec::with_capacity(vertices),
            lanes: Vec::new(),
        }
    }

    /// Add `vertex`, moving with `lane`.
    pub(crate) fn push(&mut self, vertex: SceneVertex, lane: [u32; 4]) {
        let vertex = vertex.moving(lane);
        if vertex.moves() && self.lanes.is_empty() {
            self.lanes.reserve(self.vertices.capacity());
            self.lanes.resize(self.vertices.len(), NO_DEFORM);
        }
        if vertex.moves() || !self.lanes.is_empty() {
            self.lanes.push(lane);
        }
        self.vertices.push(vertex);
    }

    /// One per vertex, or empty where nothing moves.
    pub(super) fn lanes(&self) -> &[[u32; 4]] {
        &self.lanes
    }

    /// The lane vertex `index` moves with.
    #[cfg(test)]
    pub(crate) fn lane(&self, index: usize) -> [u32; 4] {
        self.lanes.get(index).copied().unwrap_or(NO_DEFORM)
    }
}

impl Deref for VertexList {
    type Target = [SceneVertex];

    fn deref(&self) -> &[SceneVertex] {
        &self.vertices
    }
}

/// Vertices on the device, with their deform lanes where any of them moves.
pub(super) struct SceneVertices {
    vertices: VertexBuffer,
    lanes: Option<StorageBuffer<[u32; 4]>>,
}

impl SceneVertices {
    /// Upload `vertices` to be read both ways ([`VertexBuffer::pullable`]). `lanes` is
    /// one per vertex, or empty where none is flagged as moving.
    pub(super) fn new(
        vertices: &[SceneVertex],
        lanes: &[[u32; 4]],
        label: &'static CStr,
    ) -> GpuResult<Self> {
        debug_assert!(lanes.is_empty() || lanes.len() == vertices.len());
        Ok(Self {
            vertices: VertexBuffer::pullable(vertices, label)?,
            lanes: if lanes.is_empty() {
                None
            } else {
                Some(StorageBuffer::immutable(lanes, label)?)
            },
        })
    }

    /// Bind them as the vertex stream, over bindings that have the deform tables
    /// (`SceneGpu::bind_deform`).
    pub(super) fn bind(&self, bindings: &mut Bindings) {
        bindings.mesh_vertices(&self.vertices);
        self.bind_lanes(bindings);
    }

    /// Bind `vertices` in place of these, one for one: they keep these ones' lanes.
    pub(super) fn bind_replaced(&self, bindings: &mut Bindings, vertices: &VertexBuffer) {
        bindings.mesh_vertices(vertices);
        self.bind_lanes(bindings);
    }

    /// Bind them for a program that looks its vertices up. `false` where they cannot be,
    /// as [`Bindings::pulled_vertices`] has it.
    pub(super) fn bind_pulled(&self, bindings: &mut Bindings) -> bool {
        self.bind_lanes(bindings);
        bindings.pulled_vertices(generated::VIEW_LINE_VERTICES, &self.vertices)
    }

    /// A list where nothing moves leaves the stand-in that is bound already, which no
    /// vertex of it is flagged to read.
    fn bind_lanes(&self, bindings: &mut Bindings) {
        if let Some(lanes) = &self.lanes {
            bindings.storage(generated::VIEW_DEFORM_LANES, lanes);
        }
    }

    pub(super) fn count(&self) -> usize {
        self.vertices.count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vertex(normal: Vec3, tangent: [f32; 4]) -> SceneVertex {
        SceneVertex::surface([0.0; 3], normal.to_array(), [0.0; 2], tangent, [1.0; 4])
    }

    /// Directions all over the sphere, evenly spread.
    fn directions() -> impl Iterator<Item = Vec3> {
        const COUNT: u32 = 20_000;
        (0..COUNT).map(|index| {
            let height = 1.0 - (2 * index + 1) as f32 / COUNT as f32;
            let (sin, cos) = (index as f32 * 2.399_963).sin_cos();
            let across = (1.0 - height * height).sqrt();
            Vec3::new(across * cos, across * sin, height)
        })
    }

    /// The angle between two directions, in degrees. By their difference: near zero an
    /// arc cosine has too few digits to say.
    fn apart(a: Vec3, b: Vec3) -> f32 {
        (2.0 * ((a - b).length() / 2.0).asin()).to_degrees()
    }

    #[test]
    fn a_direction_comes_back_as_it_was() {
        for direction in directions() {
            let vertex = vertex(direction, direction.extend(1.0).to_array());
            let normal = vertex.unpacked_normal();
            assert!(apart(normal, direction) < 0.006, "{direction} to {normal}");
            let tangent = unpack(vertex.tangent, 14);
            assert!(apart(tangent, direction) < 0.03, "{direction} to {tangent}");
        }
    }

    /// The directions flat-sided models are made of are not rounded at all.
    #[test]
    fn a_direction_along_an_axis_is_exact() {
        for axis in Vec3::AXES.into_iter().flat_map(|axis| [axis, -axis]) {
            let vertex = vertex(axis, axis.extend(-1.0).to_array());
            assert_eq!(vertex.unpacked_normal(), axis);
            assert_eq!(unpack(vertex.tangent, 14), axis);
        }
    }

    /// Each flag says its own thing, whatever the direction beside it.
    #[test]
    fn the_flags_do_not_touch_each_other() {
        let flags =
            |vertex: SceneVertex| vertex.tangent & (FLAT | MOVES | LEFT_HANDED | NO_TANGENT);
        for direction in directions().step_by(97) {
            let right = vertex(direction, direction.extend(1.0).to_array());
            let left = vertex(direction, direction.extend(-1.0).to_array());
            assert_eq!(flags(right), 0);
            assert_eq!(flags(left), LEFT_HANDED);
            assert_eq!(flags(left.moving([3, 1, 0, 0])), LEFT_HANDED | MOVES);
        }
        for missing in [Vec3::ZERO, Vec3::splat(1e-5), Vec3::NAN] {
            assert_eq!(flags(vertex(missing, [1.0, 0.0, 0.0, 1.0])), FLAT);
            let untangented = vertex(Vec3::Y, missing.extend(1.0).to_array());
            assert_eq!(flags(untangented), NO_TANGENT);
        }
        assert_eq!(
            flags(SceneVertex::flat([0.0; 3], [1.0; 4])),
            FLAT | NO_TANGENT
        );
    }

    /// Lanes are kept only once something moves, and then for every vertex: the shader
    /// finds a vertex's own by the vertex's number.
    #[test]
    fn lanes_keep_step_with_the_vertices() {
        let still = SceneVertex::flat([0.0; 3], [1.0; 4]);
        let mut list = VertexList::default();
        list.push(still, NO_DEFORM);
        list.push(still, NO_DEFORM);
        assert!(list.lanes().is_empty(), "nothing moves yet");
        list.push(still, [7, 1, 0, 0]);
        list.push(still, NO_DEFORM);
        assert_eq!(
            list.lanes(),
            [NO_DEFORM, NO_DEFORM, [7, 1, 0, 0], NO_DEFORM]
        );
        let moving: Vec<bool> = list.iter().map(SceneVertex::moves).collect();
        assert_eq!(moving, [false, false, true, false]);
    }
}
