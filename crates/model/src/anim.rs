//! Pose evaluation for animation clips, and the deform palette the renderer
//! skins with.
//!
//! Everything here is pure `glam` math over [`ModelData`] (invariant 10) and is
//! the single definition of what a pose *means*: the GPU vertex shader, the
//! per-clip bounds measured at import and the tests all reproduce
//! [`deform_corner`]. A pose is a world matrix per node plus a weight per blend
//! shape; the palette derived from it is a delta over the *baked* vertex — node
//! entries move rigid geometry (and the skeleton overlay), cluster entries skin.

use glam::{Mat4, Quat, Vec3};

use crate::{
    AnimationClip, Bounds, Key, ModelData, MorphChannel, MorphKeyframe, NodeKind, SceneNode,
};

mod paths;

pub use paths::{NodePath, clip_paths, selected_paths};

/// Everything about a model that pose evaluation needs but that never changes
/// between poses: the parents-first node order, the inverse rest world matrices,
/// and the corner / node lookups that project a pose onto the mesh. Build once
/// per model.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AnimContext {
    /// Node indices in an order where every parent precedes its children.
    order: Vec<usize>,
    /// `inverse(SceneNode::transform)` per node — what turns a posed world
    /// matrix into the delta a baked vertex needs.
    rest_world_inverse: Vec<Mat4>,
    /// Per corner, the node whose mesh it belongs to (`u32::MAX` when the model
    /// carries no per-triangle node info, or the corner is unreferenced).
    corner_node: Vec<u32>,
    /// Per logical vertex, one corner expanded from it (`u32::MAX` when none).
    /// **Empty** unless the corner map covers the render mesh and every entry of
    /// it fits the logical count — the one condition under which walking these
    /// corners visits every position the mesh has. See [`bounds_corners`].
    logical_corner: Vec<u32>,
}

impl AnimContext {
    pub fn new(model: &ModelData) -> Self {
        let node_count = model.nodes.len();

        // Parents first: repeatedly emit nodes whose parent is already emitted.
        // Any node whose parent chain is cyclic or dangling is appended at the
        // end and evaluated as a root, so a malformed file still poses.
        let mut order = Vec::with_capacity(node_count);
        let mut placed = vec![false; node_count];
        let mut progressed = true;
        while progressed && order.len() < node_count {
            progressed = false;
            for (index, node) in model.nodes.iter().enumerate() {
                if placed[index] {
                    continue;
                }
                let ready = match node.parent {
                    None => true,
                    Some(parent) => parent < node_count && parent != index && placed[parent],
                };
                if ready {
                    placed[index] = true;
                    order.push(index);
                    progressed = true;
                }
            }
        }
        for (index, done) in placed.iter().enumerate() {
            if !done {
                order.push(index);
            }
        }

        let rest_world_inverse = model
            .nodes
            .iter()
            .map(|node| invert_or_identity(node.transform))
            .collect();

        let mut corner_node = vec![u32::MAX; model.vertices.len()];
        let triangle_count = model.indices.len() / 3;
        if model.triangles.node.len() == triangle_count {
            for (triangle, corners) in model.indices.as_chunks::<3>().0.iter().enumerate() {
                for &corner in corners {
                    if let Some(slot) = corner_node.get_mut(corner as usize) {
                        *slot = model.triangles.node[triangle];
                    }
                }
            }
        }

        // Built only when the corner map covers the render mesh, not merely sized
        // from the logical count: an optimizer-rebuilt level with no skin or
        // morph carries no map but still reports its vertex count and clones the
        // source's clips, and a table of nothing but `u32::MAX` had every bounds
        // walk measure no mesh at all. A map entry the table cannot hold drops
        // the table too, since the corners behind it would go unmeasured.
        let mut logical_corner = Vec::new();
        if model.corner_to_logical.len() == model.vertices.len() {
            logical_corner = vec![u32::MAX; model.stats.vertex_count];
            let mut complete = true;
            for (corner, &logical) in model.corner_to_logical.iter().enumerate() {
                match logical_corner.get_mut(logical as usize) {
                    Some(slot) if *slot == u32::MAX => *slot = corner as u32,
                    Some(_) => {}
                    None => complete = false,
                }
            }
            if !complete {
                logical_corner = Vec::new();
            }
        }

        Self {
            order,
            rest_world_inverse,
            corner_node,
            logical_corner,
        }
    }

    /// Node indices, parents before children.
    pub fn order(&self) -> &[usize] {
        &self.order
    }
}

/// The inverse of `matrix`, or the identity when it has none. A singular matrix
/// (a zero-scaled node) would otherwise put NaNs into whatever is built from it —
/// the skinning palette here, the pick's per-part ray transform in `pick` — so
/// the node stays where it is instead. The one fallback both of them use.
pub(crate) fn invert_or_identity(matrix: Mat4) -> Mat4 {
    let determinant = matrix.determinant();
    if determinant.abs() > 1e-20 && determinant.is_finite() {
        let inverse = matrix.inverse();
        if inverse.is_finite() {
            return inverse;
        }
    }
    Mat4::IDENTITY
}

/// One evaluated pose: a world matrix per node and a weight per blend shape.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pose {
    /// `node_to_world` per node, parallel to [`ModelData::nodes`].
    pub world: Vec<Mat4>,
    /// Per blend-shape channel, its evaluated weight (parallel to
    /// [`crate::MorphData::channels`]).
    pub channel_weights: Vec<f32>,
    /// Per blend shape, the summed effective weight every channel contributes
    /// (parallel to [`crate::MorphData::shapes`]).
    pub shape_weights: Vec<f32>,
}

impl Pose {
    pub fn new(model: &ModelData) -> Self {
        let (channels, shapes) = model
            .morph
            .as_ref()
            .map_or((0, 0), |morph| (morph.channels.len(), morph.shapes.len()));
        Self {
            world: vec![Mat4::IDENTITY; model.nodes.len()],
            channel_weights: vec![0.0; channels],
            shape_weights: vec![0.0; shapes],
        }
    }
}

/// Evaluate `clip` at `time` (or the rest pose when `clip` is `None`) into
/// `out`, resizing it to the model. Every node's world is recomposed from its
/// rest local transform with the clip's keys substituted channel by channel —
/// a node the clip never touches still moves with an animated ancestor.
pub fn evaluate_pose(
    model: &ModelData,
    ctx: &AnimContext,
    clip: Option<&AnimationClip>,
    time: f64,
    out: &mut Pose,
) {
    let node_count = model.nodes.len();
    out.world.clear();
    out.world.resize(node_count, Mat4::IDENTITY);

    // Track lookup per node for this clip (`None` = keep the rest transform).
    let mut track_of = vec![None; node_count];
    if let Some(clip) = clip {
        for track in &clip.tracks {
            if let Some(slot) = track_of.get_mut(track.node as usize) {
                *slot = Some(track);
            }
        }
    }

    for &index in &ctx.order {
        let Some(node) = model.nodes.get(index) else {
            continue;
        };
        let local = match track_of[index] {
            Some(track) => {
                let rest = node.rest_local;
                let translation = sample_vec3(&track.translation, time, rest.translation);
                let rotation = sample_quat(&track.rotation, time, rest.rotation);
                let scale = sample_vec3(&track.scale, time, rest.scale);
                Mat4::from_scale_rotation_translation(scale, rotation, translation)
            }
            None => node.rest_local.to_mat4(),
        };
        let parent_world = node
            .parent
            .filter(|&parent| parent < node_count && parent != index)
            .map_or(Mat4::IDENTITY, |parent| out.world[parent]);
        out.world[index] = parent_world * local;
    }

    // Blend shapes: the channel weight (keyed or rest) → per-keyframe effective
    // weights → summed per shape.
    let (channel_count, shape_count) = model
        .morph
        .as_ref()
        .map_or((0, 0), |morph| (morph.channels.len(), morph.shapes.len()));
    out.channel_weights.clear();
    out.channel_weights.resize(channel_count, 0.0);
    out.shape_weights.clear();
    out.shape_weights.resize(shape_count, 0.0);
    if let Some(morph) = &model.morph {
        for (index, channel) in morph.channels.iter().enumerate() {
            out.channel_weights[index] = channel.rest_weight;
        }
        if let Some(clip) = clip {
            for track in &clip.morph_tracks {
                if let Some(slot) = out.channel_weights.get_mut(track.channel as usize) {
                    *slot = sample_scalar(&track.keys, time, *slot);
                }
            }
        }
        let mut effective = Vec::new();
        for (channel, &weight) in morph.channels.iter().zip(&out.channel_weights) {
            channel_effective_weights(channel, weight, &mut effective);
            for (key, &effective_weight) in channel.keyframes.iter().zip(&effective) {
                if effective_weight == 0.0 {
                    continue;
                }
                if let Some(slot) = out.shape_weights.get_mut(key.shape as usize) {
                    *slot += effective_weight;
                }
            }
        }
    }
}

/// The file's default pose: every node at its rest transform, every channel at
/// its rest weight.
pub fn rest_pose(model: &ModelData, ctx: &AnimContext, out: &mut Pose) {
    evaluate_pose(model, ctx, None, 0.0, out);
}

/// Sample a piecewise-linear channel at `time`, holding the end values outside
/// the key range; `rest` when the channel has no keys.
fn sample_vec3(keys: &[Key<Vec3>], time: f64, rest: Vec3) -> Vec3 {
    match segment(keys, time) {
        Segment::None => rest,
        Segment::At(index) => keys[index].value,
        Segment::Between(a, b, t) => keys[a].value.lerp(keys[b].value, t),
    }
}

fn sample_scalar(keys: &[Key<f32>], time: f64, rest: f32) -> f32 {
    match segment(keys, time) {
        Segment::None => rest,
        Segment::At(index) => keys[index].value,
        Segment::Between(a, b, t) => keys[a].value + (keys[b].value - keys[a].value) * t,
    }
}

/// Rotations interpolate spherically along the shorter arc.
fn sample_quat(keys: &[Key<Quat>], time: f64, rest: Quat) -> Quat {
    match segment(keys, time) {
        Segment::None => rest,
        Segment::At(index) => keys[index].value.normalize(),
        Segment::Between(a, b, t) => {
            let from = keys[a].value.normalize();
            let mut to = keys[b].value.normalize();
            if from.dot(to) < 0.0 {
                to = -to;
            }
            from.slerp(to, t).normalize()
        }
    }
}

enum Segment {
    None,
    At(usize),
    Between(usize, usize, f32),
}

/// Locate `time` among `keys` (sorted by time): the exact key, or the pair it
/// falls between with the interpolation factor. Outside the range → the end key.
fn segment<T>(keys: &[Key<T>], time: f64) -> Segment {
    if keys.is_empty() {
        return Segment::None;
    }
    // First key strictly after `time`.
    let next = keys.partition_point(|key| key.time <= time);
    if next == 0 {
        return Segment::At(0);
    }
    if next >= keys.len() {
        return Segment::At(keys.len() - 1);
    }
    let prev = next - 1;
    let span = keys[next].time - keys[prev].time;
    if span <= 0.0 {
        return Segment::At(prev);
    }
    let t = ((time - keys[prev].time) / span).clamp(0.0, 1.0) as f32;
    Segment::Between(prev, next, t)
}

/// The per-keyframe effective weights of `channel` at channel weight `weight`
/// — a verbatim port of ufbx's `ufbxi_update_blend_channel`, so in-between
/// targets blend exactly as ufbx (and the DCC) blend them. `out` is resized to
/// the channel's keyframe count. With a single keyframe at target weight 1 the
/// result is simply `[weight]`.
pub fn channel_effective_weights(channel: &MorphChannel, weight: f32, out: &mut Vec<f32>) {
    let keys: &[MorphKeyframe] = &channel.keyframes;
    out.clear();
    out.resize(keys.len(), 0.0);
    if keys.is_empty() {
        return;
    }

    // The split around zero: the last keyframe with a negative target.
    let last_negative: isize = keys
        .iter()
        .rposition(|key| key.target_weight < 0.0)
        .map_or(-1, |index| index as isize);

    // `None` stands for ufbx's implicit zero key (target weight 0).
    let mut prev: Option<usize> = None;
    let mut next: Option<usize> = None;
    if weight > 0.0 {
        if last_negative >= 0 {
            prev = Some(last_negative as usize);
        }
        for (index, key) in keys.iter().enumerate().skip((last_negative + 1) as usize) {
            prev = next;
            next = Some(index);
            if key.target_weight > weight {
                break;
            }
        }
    } else {
        if ((last_negative + 1) as usize) < keys.len() {
            prev = Some((last_negative + 1) as usize);
        }
        let mut index = last_negative;
        while index >= 0 {
            prev = next;
            next = Some(index as usize);
            if keys[index as usize].target_weight < weight {
                break;
            }
            index -= 1;
        }
    }

    let target = |key: Option<usize>| key.map_or(0.0, |index| keys[index].target_weight);
    let delta = target(next) - target(prev);
    if delta != 0.0 {
        let t = (weight - target(prev)) / delta;
        if let Some(index) = prev {
            out[index] = 1.0 - t;
        }
        if let Some(index) = next {
            out[index] = t;
        }
    }
}

/// The GPU-ready form of a pose: one delta matrix per palette entry and one
/// weight per blend shape. Palette layout — entries `[0, node_count)` are the
/// nodes' rigid deltas (`world × inverse(rest_world)`, identity at rest),
/// followed by one entry per skin cluster (`bone_world × world_to_bone_bind`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DeformPose {
    pub palette: Vec<Mat4>,
    pub shape_weights: Vec<f32>,
}

impl DeformPose {
    /// `model` in the file's default pose ([`rest_pose`]), ready to draw or measure.
    pub fn at_rest(model: &ModelData, ctx: &AnimContext) -> Self {
        let mut pose = Pose::new(model);
        let mut deform = Self::default();
        rest_pose(model, ctx, &mut pose);
        build_palette(model, ctx, &pose, &mut deform);
        deform
    }
}

/// What a host draws `model` with while no clip is on: the pose it rests in, or
/// `None` for a static model, whose buffers are drawn as they are.
///
/// A skinned model's buffers hold its *bind* pose, so one drawn with no pose at all
/// stands as it was bound rather than as the file leaves it. The viewer evaluates
/// the same pose through [`evaluate_pose`] with no clip, on buffers it keeps for
/// playback.
pub fn rest_deform(model: &ModelData) -> Option<DeformPose> {
    model
        .needs_deform()
        .then(|| DeformPose::at_rest(model, &AnimContext::new(model)))
}

/// Number of palette entries `model` needs: its nodes plus its skin clusters.
pub fn palette_len(model: &ModelData) -> usize {
    model.nodes.len() + model.skin.as_ref().map_or(0, |skin| skin.clusters.len())
}

/// Turn a pose into the palette the shader multiplies by.
pub fn build_palette(model: &ModelData, ctx: &AnimContext, pose: &Pose, out: &mut DeformPose) {
    out.palette.clear();
    out.palette.reserve(palette_len(model));
    for (index, _) in model.nodes.iter().enumerate() {
        let world = pose.world.get(index).copied().unwrap_or(Mat4::IDENTITY);
        let inverse = ctx
            .rest_world_inverse
            .get(index)
            .copied()
            .unwrap_or(Mat4::IDENTITY);
        out.palette.push(world * inverse);
    }
    if let Some(skin) = &model.skin {
        for cluster in &skin.clusters {
            let bone_world = pose
                .world
                .get(cluster.bone as usize)
                .copied()
                .unwrap_or(Mat4::IDENTITY);
            out.palette.push(bone_world * cluster.world_to_bone_bind);
        }
    }
    out.shape_weights.clear();
    out.shape_weights.extend_from_slice(&pose.shape_weights);
}

/// ufbx skips the normalisation when the weights already sum to one within
/// this epsilon (`UFBX_EPSILON`).
const WEIGHT_SUM_EPSILON: f32 = 1.0e-6;

/// The CPU reference for what the vertex shader does to render vertex `corner`
/// under `deform`: blend-shape offsets first, then the weighted palette blend
/// (normalised by the summed weight as ufbx does), falling back to the node's
/// rigid entry for a corner with no skin influences — or only zero-weighted
/// ones, since there is then nothing to normalise by. Returns the deformed
/// position and (unnormalised-input, normalised-output) normal.
pub fn deform_corner(
    model: &ModelData,
    ctx: &AnimContext,
    deform: &DeformPose,
    corner: usize,
) -> (Vec3, Vec3) {
    let Some(vertex) = model.vertices.get(corner) else {
        return (Vec3::ZERO, Vec3::Y);
    };
    let mut position = vertex.position;
    let mut normal = vertex.normal;
    let logical = model.corner_to_logical.get(corner).map(|&v| v as usize);

    if let (Some(morph), Some(logical)) = (&model.morph, logical) {
        for entry in morph.entry_range(logical) {
            let weight = deform
                .shape_weights
                .get(morph.shape[entry] as usize)
                .copied()
                .unwrap_or(0.0);
            if weight != 0.0 {
                position += morph.position[entry] * weight;
                normal += morph.normal[entry] * weight;
            }
        }
    }

    let node_count = model.nodes.len();
    let mut blended_position = Vec3::ZERO;
    let mut blended_normal = Vec3::ZERO;
    let mut total = 0.0_f32;
    if let (Some(skin), Some(logical)) = (&model.skin, logical) {
        for influence in skin.influence_range(logical) {
            let weight = skin.weights[influence];
            let entry = node_count + skin.influence_cluster[influence] as usize;
            let Some(matrix) = deform.palette.get(entry) else {
                continue;
            };
            blended_position += matrix.transform_point3(position) * weight;
            blended_normal += matrix.transform_vector3(normal) * weight;
            total += weight;
        }
    }
    if total > 0.0 {
        if (total - 1.0).abs() > WEIGHT_SUM_EPSILON {
            blended_position /= total;
            blended_normal /= total;
        }
        return (blended_position, blended_normal.normalize_or_zero());
    }

    // Unskinned (or a skinned vertex with no weighted influences): ride the node
    // rigidly. `corner_moves` makes the same call on the same sum.
    let node = ctx.corner_node.get(corner).copied().unwrap_or(u32::MAX);
    match deform.palette.get(node as usize) {
        Some(matrix) if (node as usize) < node_count => (
            matrix.transform_point3(position),
            matrix.transform_vector3(normal).normalize_or_zero(),
        ),
        _ => (position, normal.normalize_or_zero()),
    }
}

/// [`deform_corner`]'s position for logical vertex `logical`, through one of
/// the corners expanded from it. `None` when no corner maps to it.
pub fn deform_logical_position(
    model: &ModelData,
    ctx: &AnimContext,
    deform: &DeformPose,
    logical: usize,
) -> Option<Vec3> {
    let corner = ctx.logical_corner.get(logical).copied()?;
    if corner == u32::MAX {
        return None;
    }
    Some(deform_corner(model, ctx, deform, corner as usize).0)
}

/// Bounds of the mesh under `deform`. Walks the logical vertices (one corner
/// each) when the corner map covers the mesh — positions are shared across a
/// logical vertex's corners, so that is the whole set — else every corner.
///
/// A model with no mesh — an animation file opened on its own — is measured on
/// its joints instead, since its skeleton is then all there is to see.
pub fn posed_bounds(model: &ModelData, ctx: &AnimContext, deform: &DeformPose) -> Option<Bounds> {
    if model.has_geometry() {
        posed_corner_bounds(model, ctx, deform, bounds_corners(model, ctx))
    } else {
        posed_joint_bounds(model, deform)
    }
}

/// [`posed_bounds`]'s mesh walk, over the corners `corners` yields.
fn posed_corner_bounds(
    model: &ModelData,
    ctx: &AnimContext,
    deform: &DeformPose,
    corners: impl Iterator<Item = u32>,
) -> Option<Bounds> {
    let mut bounds = Bounds::EMPTY;
    for corner in corners {
        bounds.include_point(deform_corner(model, ctx, deform, corner as usize).0);
    }
    (!bounds.is_empty()).then_some(bounds)
}

/// [`posed_bounds`] for a model with no mesh: its joints under `deform`.
fn posed_joint_bounds(model: &ModelData, deform: &DeformPose) -> Option<Bounds> {
    let mut bounds = Bounds::EMPTY;
    // A node's palette entry is its delta from rest, so it carries the rest
    // joint to the posed one.
    for joint in joints(model) {
        if let Some(delta) = deform.palette.get(joint) {
            let rest = model.nodes[joint].transform.w_axis.truncate();
            bounds.include_point(delta.transform_point3(rest));
        }
    }
    (!bounds.is_empty()).then_some(bounds)
}

/// The skeleton's joints: every bone node, as indices into [`ModelData::nodes`].
/// What a model with no mesh is framed and measured on.
fn joints(model: &ModelData) -> impl Iterator<Item = usize> {
    model
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| node.kind == NodeKind::Bone)
        .map(|(index, _)| index)
}

/// The corners a bounds measurement walks: one per logical vertex when the corner
/// map covers the mesh — positions are shared across a logical vertex's corners,
/// so that is the whole set — else every corner. Shared by [`posed_bounds`] and
/// [`clip_bounds`] so the two can never disagree on what "the mesh" is.
///
/// "Covers" is decided once, by [`AnimContext::new`], which leaves its table
/// empty for a mesh with no map. Testing whether a map is *present* is not the
/// same question: an Opt level with neither skin nor morph has none, yet still
/// carries its logical vertex count and the source's clips.
fn bounds_corners<'a>(model: &'a ModelData, ctx: &'a AnimContext) -> impl Iterator<Item = u32> {
    match (!ctx.logical_corner.is_empty()).then_some(ctx.logical_corner.as_slice()) {
        Some(corners) => Either::Left(corners.iter().copied().filter(|&c| c != u32::MAX)),
        None => Either::Right(0..model.vertices.len() as u32),
    }
}

/// A two-armed iterator, so [`bounds_corners`] can return either walk without
/// boxing it.
enum Either<L, R> {
    Left(L),
    Right(R),
}

impl<L, R, T> Iterator for Either<L, R>
where
    L: Iterator<Item = T>,
    R: Iterator<Item = T>,
{
    type Item = T;

    fn next(&mut self) -> Option<T> {
        match self {
            Self::Left(left) => left.next(),
            Self::Right(right) => right.next(),
        }
    }
}

/// The bounds of the file's default pose — what a skinned or morphed model's
/// [`ModelData::bounds`] is, since that is the pose it rests in on screen.
pub fn rest_bounds(model: &ModelData, ctx: &AnimContext) -> Option<Bounds> {
    posed_bounds(model, ctx, &DeformPose::at_rest(model, ctx))
}

/// [`rest_bounds`] over only the geometry of the nodes *not* in `hidden_nodes` —
/// what [`ModelData::visible_bounds`] answers for a model that deforms, measured
/// in the same pose its [`ModelData::bounds`] is. The whole [`rest_bounds`] when
/// nothing is hidden, the model has no mesh, or it carries no per-triangle node
/// info to resolve visibility with; `None` when no visible geometry remains.
pub fn visible_rest_bounds(
    model: &ModelData,
    ctx: &AnimContext,
    hidden_nodes: &[u32],
) -> Option<Bounds> {
    let Some(corners) = visible_corners(model, ctx, hidden_nodes) else {
        return rest_bounds(model, ctx);
    };
    let deform = DeformPose::at_rest(model, ctx);
    posed_corner_bounds(model, ctx, &deform, corners.into_iter())
}

/// The corners a bounds measurement walks once `hidden_nodes` are hidden: every
/// corner a triangle of a visible node uses, one per logical vertex where
/// [`bounds_corners`] would walk one per logical vertex too. `None` when nothing
/// is filtered out — nothing hidden, no mesh, or no per-triangle node info — so
/// the caller measures the whole model the way it always has.
fn visible_corners(model: &ModelData, ctx: &AnimContext, hidden_nodes: &[u32]) -> Option<Vec<u32>> {
    let triangle_count = model.indices.len() / 3;
    if hidden_nodes.is_empty()
        || !model.has_geometry()
        || model.triangles.node.len() != triangle_count
    {
        return None;
    }
    let hidden: std::collections::HashSet<u32> = hidden_nodes.iter().copied().collect();
    Some(triangle_corners(model, ctx, |triangle| {
        !hidden.contains(&model.triangles.node[triangle])
    }))
}

/// [`rest_bounds`] over only the triangles `mask` includes - what the Only
/// Selection box measures for a model that deforms, in the same pose its
/// [`ModelData::bounds`] is (reading the bind-pose buffer instead put a skinned
/// selection's box somewhere the selection is not drawn). `None` when the mask
/// covers no geometry.
pub fn triangle_rest_bounds(model: &ModelData, ctx: &AnimContext, mask: &[bool]) -> Option<Bounds> {
    let corners = triangle_corners(model, ctx, |triangle| {
        mask.get(triangle).copied().unwrap_or(false)
    });
    let deform = DeformPose::at_rest(model, ctx);
    posed_corner_bounds(model, ctx, &deform, corners.into_iter())
}

/// Every corner a triangle `include` accepts uses, one per logical vertex where
/// [`bounds_corners`] would walk one per logical vertex too.
fn triangle_corners(
    model: &ModelData,
    ctx: &AnimContext,
    include: impl Fn(usize) -> bool,
) -> Vec<u32> {
    let mut used = vec![false; model.vertices.len()];
    for (triangle, corners) in model.indices.as_chunks::<3>().0.iter().enumerate() {
        if !include(triangle) {
            continue;
        }
        for &corner in corners {
            if let Some(slot) = used.get_mut(corner as usize) {
                *slot = true;
            }
        }
    }
    // Deduplicated by logical vertex exactly where `bounds_corners` is: when
    // `AnimContext::new` found the map covering the mesh. Any used corner stands
    // for its logical vertex, not only the first one, which may belong to no
    // triangle at all.
    let map = (!ctx.logical_corner.is_empty()).then_some(model.corner_to_logical.as_slice());
    let mut taken = vec![false; ctx.logical_corner.len()];
    used.iter()
        .enumerate()
        .filter(|&(_, &used)| used)
        .filter(|&(corner, _)| {
            let Some(&logical) = map.and_then(|map| map.get(corner)) else {
                return true;
            };
            taken
                .get_mut(logical as usize)
                .is_none_or(|seen| !std::mem::replace(seen, true))
        })
        .map(|(corner, _)| corner as u32)
        .collect()
}

/// Which nodes `clip` can pose away from their rest world transform: every node
/// it tracks, plus every descendant of one, since a parent's motion carries its
/// whole subtree.
///
/// Every other node poses at *exactly* its rest world matrix in every frame —
/// [`evaluate_pose`] falls back to `rest_local` for an untracked node, which is
/// what [`rest_pose`] gives it too — so anything riding it holds one position for
/// the whole clip. That is what [`clip_bounds`] exploits.
fn clip_moved_nodes(model: &ModelData, ctx: &AnimContext, clip: &AnimationClip) -> Vec<bool> {
    let mut moved = vec![false; model.nodes.len()];
    for track in &clip.tracks {
        if let Some(slot) = moved.get_mut(track.node as usize) {
            *slot = true;
        }
    }
    // Parents first, so a parent's flag is already final when its children read it.
    for &index in &ctx.order {
        if let Some(node) = model.nodes.get(index)
            && let Some(parent) = node.parent
            && parent < moved.len()
            && parent != index
            && moved[parent]
        {
            moved[index] = true;
        }
    }
    moved
}

/// Can `clip` move render corner `corner`? Mirrors [`deform_corner`]'s three
/// sources exactly — blend-shape offsets, the skin blend, then the rigid node
/// fallback — so a corner this rejects is one every frame leaves where the rest
/// pose put it.
fn corner_moves(
    model: &ModelData,
    ctx: &AnimContext,
    clip: &AnimationClip,
    moved_nodes: &[bool],
    corner: usize,
) -> bool {
    let logical = model.corner_to_logical.get(corner).map(|&v| v as usize);

    // A blend shape only moves a vertex it carries an offset for, and only while
    // some channel's weight is animated. (A channel held at a constant weight
    // holds the same one in the rest pose, so it moves nothing across frames.)
    if !clip.morph_tracks.is_empty()
        && let (Some(morph), Some(logical)) = (&model.morph, logical)
        && !morph.entry_range(logical).is_empty()
    {
        return true;
    }

    // Skinned corners ride their clusters' bones, not their own node — but only
    // when the row carries weight. `deform_corner` blends only while the summed
    // weight is positive and otherwise takes the rigid fallback below, so a row
    // of zeros (legal: `SkinData::validate` asks only for non-negative weights)
    // is the node's to move, not its bones'.
    if let (Some(skin), Some(logical)) = (&model.skin, logical) {
        let range = skin.influence_range(logical);
        let total: f32 = skin.weights[range.clone()].iter().sum();
        if total > 0.0 {
            return skin.bones[range]
                .iter()
                .any(|&bone| moved_nodes.get(bone as usize).copied().unwrap_or(false));
        }
    }

    // Unskinned (or a skinned corner with no weighted influences): rigid on its
    // own node.
    let node = ctx.corner_node.get(corner).copied().unwrap_or(u32::MAX);
    moved_nodes.get(node as usize).copied().unwrap_or(false)
}

/// The union of the posed bounds over every frame of `clip` — measured once at
/// import so framing and the bounding-box overlay can describe the whole motion
/// without ever re-skinning on the redraw path. A model with no mesh is measured
/// on its joints, as [`posed_bounds`] measures it.
///
/// Only the corners `clip` can actually move are re-measured per frame; the rest
/// hold their rest-pose position in every frame and so are measured once. That
/// makes the cost proportional to the *animated* part of the scene rather than to
/// the whole mesh, which is the difference between a usable load and an unusable
/// one on the shape a game FBX actually takes: a large static set with a small
/// animated prop in it, over a long take. (A 2.8M-triangle exterior with a
/// 2401-frame clip reaching 1.5% of its triangles walked all 2.07M logical
/// vertices 2401 times.) The measured bounds are unchanged — a static corner's
/// palette entry is the same matrix at rest as in every frame.
pub fn clip_bounds(model: &ModelData, ctx: &AnimContext, clip: &AnimationClip) -> Option<Bounds> {
    clip_bounds_over(model, ctx, clip, 0..clip.frame_count())
}

/// [`clip_bounds`] over frames `frames` of `clip` only: a piece of its envelope,
/// so one long clip can be measured on several threads at once. The union of the
/// pieces is exactly the whole clip's envelope — a box is a minimum and a maximum,
/// and those do not care what order they are taken in. Each piece measures the
/// static corners too, which is the rest pose once per piece.
pub fn clip_bounds_over(
    model: &ModelData,
    ctx: &AnimContext,
    clip: &AnimationClip,
    frames: std::ops::Range<usize>,
) -> Option<Bounds> {
    let frames = frames.start..frames.end.min(clip.frame_count());
    let moved_nodes = clip_moved_nodes(model, ctx, clip);
    if !model.has_geometry() {
        return clip_joint_bounds(model, ctx, clip, &moved_nodes, frames);
    }
    clip_corner_bounds(
        model,
        ctx,
        clip,
        &moved_nodes,
        frames,
        bounds_corners(model, ctx),
    )
}

/// [`clip_bounds_over`] over only the geometry of the nodes *not* in
/// `hidden_nodes` — the selected clip's envelope as a Visible Only bounding box
/// has to describe it, beside [`visible_rest_bounds`] for the rest pose. Costs
/// what [`clip_bounds_over`] costs, so it belongs on a worker, not the redraw
/// path. The whole envelope when nothing is filtered out, as
/// [`visible_rest_bounds`] falls back.
pub fn visible_clip_bounds_over(
    model: &ModelData,
    ctx: &AnimContext,
    clip: &AnimationClip,
    frames: std::ops::Range<usize>,
    hidden_nodes: &[u32],
) -> Option<Bounds> {
    let Some(corners) = visible_corners(model, ctx, hidden_nodes) else {
        return clip_bounds_over(model, ctx, clip, frames);
    };
    let frames = frames.start..frames.end.min(clip.frame_count());
    let moved_nodes = clip_moved_nodes(model, ctx, clip);
    clip_corner_bounds(model, ctx, clip, &moved_nodes, frames, corners.into_iter())
}

/// [`clip_bounds_over`]'s mesh walk, over the corners `corners` yields.
fn clip_corner_bounds(
    model: &ModelData,
    ctx: &AnimContext,
    clip: &AnimationClip,
    moved_nodes: &[bool],
    frames: std::ops::Range<usize>,
    corners: impl Iterator<Item = u32>,
) -> Option<Bounds> {
    // Split the corners `posed_bounds` would walk into the ones this clip can
    // move and the ones it cannot, measuring the latter as we go — in the rest
    // pose, which is the pose they hold in every frame of the clip.
    let mut pose = Pose::new(model);
    let mut deform = DeformPose::default();
    rest_pose(model, ctx, &mut pose);
    build_palette(model, ctx, &pose, &mut deform);
    let mut bounds = Bounds::EMPTY;
    let mut moving: Vec<u32> = Vec::new();
    for corner in corners {
        if corner_moves(model, ctx, clip, moved_nodes, corner as usize) {
            moving.push(corner);
        } else {
            bounds.include_point(deform_corner(model, ctx, &deform, corner as usize).0);
        }
    }

    if !moving.is_empty() {
        for frame in frames {
            evaluate_pose(model, ctx, Some(clip), clip.frame_time(frame), &mut pose);
            build_palette(model, ctx, &pose, &mut deform);
            for &corner in &moving {
                bounds.include_point(deform_corner(model, ctx, &deform, corner as usize).0);
            }
        }
    }

    (!bounds.is_empty()).then_some(bounds)
}

/// [`clip_bounds`] for a model with no mesh: the joints' envelope over the clip.
/// The same split as the mesh walk — a joint the clip cannot move is measured
/// once at rest — though at a skeleton's size it is a nicety, not the
/// difference it is for a mesh.
fn clip_joint_bounds(
    model: &ModelData,
    ctx: &AnimContext,
    clip: &AnimationClip,
    moved_nodes: &[bool],
    frames: std::ops::Range<usize>,
) -> Option<Bounds> {
    let mut pose = Pose::new(model);
    rest_pose(model, ctx, &mut pose);
    let mut bounds = Bounds::EMPTY;
    let mut moving: Vec<usize> = Vec::new();
    for joint in joints(model) {
        if moved_nodes.get(joint).copied().unwrap_or(false) {
            moving.push(joint);
        } else {
            bounds.include_point(pose.world[joint].w_axis.truncate());
        }
    }
    if !moving.is_empty() {
        for frame in frames {
            evaluate_pose(model, ctx, Some(clip), clip.frame_time(frame), &mut pose);
            for &joint in &moving {
                bounds.include_point(pose.world[joint].w_axis.truncate());
            }
        }
    }
    (!bounds.is_empty()).then_some(bounds)
}

/// True when composing every node's rest local transform down its parent chain
/// reproduces its stored world transform within `tolerance` — the check that
/// the importer's local transforms and world matrices agree, and therefore that
/// a pose recomposed from them lands where the file says.
pub fn rest_locals_recompose(model: &ModelData, ctx: &AnimContext, tolerance: f32) -> bool {
    let mut pose = Pose::new(model);
    rest_pose(model, ctx, &mut pose);
    model
        .nodes
        .iter()
        .zip(&pose.world)
        .all(|(node, world)| matrices_close(node.transform, *world, tolerance))
}

fn matrices_close(a: Mat4, b: Mat4, tolerance: f32) -> bool {
    a.to_cols_array()
        .iter()
        .zip(b.to_cols_array())
        .all(|(x, y)| (x - y).abs() <= tolerance)
}

/// Convenience for tests and importers: a node with only a rest local transform.
pub fn node_with_local(
    name: &str,
    parent: Option<usize>,
    local: crate::LocalTransform,
) -> SceneNode {
    SceneNode {
        name: name.to_owned(),
        parent,
        rest_local: local,
        ..SceneNode::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        LocalTransform, ModelStats, MorphData, MorphShape, MorphTrack, NodeKind, NodeTrack,
        SkinCluster, SkinData, TopologyFace, TriangleData, Vertex,
    };

    fn local(translation: Vec3) -> LocalTransform {
        LocalTransform {
            translation,
            ..LocalTransform::IDENTITY
        }
    }

    /// Root at the origin, a child 1 m up, a grandchild 1 m further up; world
    /// transforms filled from the composed locals.
    fn chain() -> ModelData {
        let mut model = ModelData {
            nodes: vec![
                node_with_local("root", None, local(Vec3::ZERO)),
                node_with_local("child", Some(0), local(Vec3::Y)),
                node_with_local("grandchild", Some(1), local(Vec3::Y)),
            ],
            ..ModelData::default()
        };
        model.nodes[1].transform = Mat4::from_translation(Vec3::Y);
        model.nodes[2].transform = Mat4::from_translation(Vec3::Y * 2.0);
        for node in &mut model.nodes {
            node.kind = NodeKind::Bone;
        }
        model
    }

    fn key<T>(time: f64, value: T) -> Key<T> {
        Key { time, value }
    }

    #[test]
    fn rest_pose_recomposes_the_stored_world_transforms() {
        let model = chain();
        let ctx = AnimContext::new(&model);
        assert_eq!(ctx.order(), &[0, 1, 2]);
        assert!(rest_locals_recompose(&model, &ctx, 1e-6));
    }

    /// A skeleton with no mesh — an animation file opened on its own — is
    /// measured on its joints: at rest, and over the whole of a clip.
    #[test]
    fn a_skeleton_with_no_mesh_is_measured_on_its_joints() {
        let mut model = chain();
        // A non-bone node far away is not a joint and does not stretch the box.
        model.nodes.push(SceneNode {
            transform: Mat4::from_translation(Vec3::splat(100.0)),
            ..node_with_local("marker", None, local(Vec3::splat(100.0)))
        });
        assert!(!model.has_geometry() && !model.is_empty());
        let ctx = AnimContext::new(&model);

        let rest = rest_bounds(&model, &ctx).expect("a skeleton has joints to measure");
        assert!(rest.min.abs_diff_eq(Vec3::ZERO, 1e-6), "{rest:?}");
        assert!(rest.max.abs_diff_eq(Vec3::Y * 2.0, 1e-6), "{rest:?}");
        model.recompute_bounds();
        assert_eq!(model.bounds, Some(rest), "the static measure agrees");

        // The child slides 3 m along X and carries the grandchild with it.
        let clip = AnimationClip {
            time_begin: 0.0,
            time_end: 1.0,
            frame_rate: 10.0,
            tracks: vec![NodeTrack {
                node: 1,
                translation: vec![key(0.0, Vec3::Y), key(1.0, Vec3::new(3.0, 1.0, 0.0))],
                ..NodeTrack::default()
            }],
            ..AnimationClip::default()
        };
        let envelope = clip_bounds(&model, &ctx, &clip).expect("joints");
        assert!(envelope.min.abs_diff_eq(Vec3::ZERO, 1e-5), "{envelope:?}");
        assert!(
            envelope.max.abs_diff_eq(Vec3::new(3.0, 2.0, 0.0), 1e-5),
            "{envelope:?}"
        );
    }

    #[test]
    fn order_puts_parents_first_even_when_children_come_first_in_the_table() {
        let mut model = chain();
        // Reverse the table: grandchild, child, root.
        model.nodes.reverse();
        model.nodes[0].parent = Some(1);
        model.nodes[1].parent = Some(2);
        model.nodes[2].parent = None;
        let ctx = AnimContext::new(&model);
        assert_eq!(ctx.order(), &[2, 1, 0]);
        assert!(rest_locals_recompose(&model, &ctx, 1e-6));
    }

    #[test]
    fn a_translation_key_moves_the_whole_subtree() {
        let model = chain();
        let ctx = AnimContext::new(&model);
        let clip = AnimationClip {
            name: "shift".to_owned(),
            time_begin: 0.0,
            time_end: 1.0,
            tracks: vec![NodeTrack {
                node: 1,
                translation: vec![key(0.0, Vec3::Y), key(1.0, Vec3::new(2.0, 1.0, 0.0))],
                ..NodeTrack::default()
            }],
            ..AnimationClip::default()
        };
        let mut pose = Pose::new(&model);
        evaluate_pose(&model, &ctx, Some(&clip), 0.5, &mut pose);
        assert!(
            pose.world[1]
                .w_axis
                .truncate()
                .abs_diff_eq(Vec3::new(1.0, 1.0, 0.0), 1e-6)
        );
        // The grandchild is untracked but rides its parent.
        assert!(
            pose.world[2]
                .w_axis
                .truncate()
                .abs_diff_eq(Vec3::new(1.0, 2.0, 0.0), 1e-6)
        );
        // Outside the key range the end values hold.
        evaluate_pose(&model, &ctx, Some(&clip), 5.0, &mut pose);
        assert!(
            pose.world[1]
                .w_axis
                .truncate()
                .abs_diff_eq(Vec3::new(2.0, 1.0, 0.0), 1e-6)
        );
        evaluate_pose(&model, &ctx, Some(&clip), -5.0, &mut pose);
        assert!(pose.world[1].w_axis.truncate().abs_diff_eq(Vec3::Y, 1e-6));
    }

    #[test]
    fn rotation_keys_take_the_shorter_arc() {
        let a = Quat::from_rotation_y(0.1);
        // The same orientation as +170°, expressed with the opposite sign so a
        // naive lerp would swing the long way round.
        let b = -Quat::from_rotation_y(170.0_f32.to_radians());
        let keys = vec![key(0.0, a), key(1.0, b)];
        let mid = sample_quat(&keys, 0.5, Quat::IDENTITY);
        let expected = Quat::from_rotation_y((0.1 + 170.0_f32.to_radians()) * 0.5);
        assert!(mid.abs_diff_eq(expected, 1e-4) || mid.abs_diff_eq(-expected, 1e-4));
    }

    #[test]
    fn clip_frame_helpers_round_trip() {
        let clip = AnimationClip {
            time_begin: 1.0,
            time_end: 2.0,
            frame_rate: 30.0,
            ..AnimationClip::default()
        };
        assert_eq!(clip.frame_count(), 31);
        assert_eq!(clip.frame_time(0), 1.0);
        assert!((clip.frame_time(30) - 2.0).abs() < 1e-9);
        assert_eq!(clip.frame_time(99), 2.0);
        assert_eq!(clip.frame_at(1.5), 15);
        assert_eq!(clip.frame_at(9.0), 30);
        assert!((clip.wrap_time(2.25) - 1.25).abs() < 1e-9);
        assert!((clip.wrap_time(0.75) - 1.75).abs() < 1e-9);
        assert_eq!(clip.clamp_time(7.0), 2.0);
        let undeclared = AnimationClip {
            frame_rate: 0.0,
            ..clip
        };
        assert_eq!(
            undeclared.frame_count(),
            31,
            "an undeclared rate is the default"
        );
        let empty = AnimationClip::default();
        assert_eq!(empty.frame_count(), 1);
        assert_eq!(empty.wrap_time(3.0), 0.0);
    }

    #[test]
    fn an_absurd_clip_range_is_capped_rather_than_overflowing() {
        // A finite range the file declared, long enough that range x rate saturates
        // a usize: the count used to overflow its `+ 1`, and stepping then panicked
        // in `i64::clamp` with a last frame of -1.
        let clip = AnimationClip {
            time_begin: 0.0,
            time_end: 1e300,
            frame_rate: 30.0,
            ..AnimationClip::default()
        };
        let absurd_rate = AnimationClip {
            frame_rate: 1e300,
            ..clip.clone()
        };
        assert_eq!(absurd_rate.frame_count(), crate::MAX_CLIP_FRAMES);
        assert_eq!(clip.frame_count(), crate::MAX_CLIP_FRAMES);
        let stepped = clip.step_frame_time(0.0, i64::MAX);
        assert!(stepped.is_finite() && stepped > 0.0);
        assert_eq!(clip.step_frame_time(0.0, i64::MIN), 0.0);
        assert_eq!(clip.frame_at(1e300), crate::MAX_CLIP_FRAMES - 1);
    }

    /// One triangle skinned to the chain: corner 0 rides the child (node 1)
    /// fully, corners 1 and 2 are split between root and child.
    fn skinned_triangle() -> ModelData {
        let mut model = chain();
        model.vertices = vec![
            Vertex {
                position: Vec3::new(0.0, 1.0, 0.0),
                ..Vertex::default()
            },
            Vertex {
                position: Vec3::new(1.0, 0.5, 0.0),
                ..Vertex::default()
            },
            Vertex {
                position: Vec3::new(0.0, 0.5, 1.0),
                ..Vertex::default()
            },
        ];
        model.indices = vec![0, 1, 2];
        model.triangles = TriangleData {
            to_face: Vec::new(),
            material: Vec::new(),
            node: vec![0],
        };
        model.corner_to_logical = vec![0, 1, 2];
        model.stats = ModelStats {
            vertex_count: 3,
            ..ModelStats::default()
        };
        // The bind pose equals the rest pose, so `world_to_bone_bind` is the
        // inverse of each bone's rest world.
        let bind = |bone: u32| SkinCluster {
            bone,
            mesh_node: 0,
            world_to_bone_bind: model.nodes[bone as usize].transform.inverse(),
            mesh_node_to_bone: Mat4::IDENTITY,
            bind_to_world: model.nodes[bone as usize].transform,
            name: String::new(),
        };
        model.skin = Some(SkinData {
            offsets: vec![0, 1, 3, 5],
            bones: vec![1, 0, 1, 0, 1],
            weights: vec![1.0, 0.5, 0.5, 0.5, 0.5],
            influence_cluster: vec![1, 0, 1, 0, 1],
            clusters: vec![bind(0), bind(1)],
            deformers: Vec::new(),
        });
        model
    }

    #[test]
    fn rest_palette_is_identity_and_leaves_the_mesh_alone() {
        let model = skinned_triangle();
        let ctx = AnimContext::new(&model);
        let mut pose = Pose::new(&model);
        let mut deform = DeformPose::default();
        rest_pose(&model, &ctx, &mut pose);
        build_palette(&model, &ctx, &pose, &mut deform);
        assert_eq!(deform.palette.len(), palette_len(&model));
        for entry in &deform.palette {
            assert!(entry.abs_diff_eq(Mat4::IDENTITY, 1e-6), "{entry}");
        }
        for corner in 0..3 {
            let (position, _) = deform_corner(&model, &ctx, &deform, corner);
            assert!(position.abs_diff_eq(model.vertices[corner].position, 1e-6));
        }
        assert_eq!(model.validate_deform(), Ok(()));
    }

    #[test]
    fn a_moved_bone_carries_its_vertices_by_their_weights() {
        let model = skinned_triangle();
        let ctx = AnimContext::new(&model);
        let clip = AnimationClip {
            time_begin: 0.0,
            time_end: 1.0,
            tracks: vec![NodeTrack {
                node: 1,
                // Rest at the start, +3 X at the end.
                translation: vec![key(0.0, Vec3::Y), key(1.0, Vec3::new(3.0, 1.0, 0.0))],
                ..NodeTrack::default()
            }],
            ..AnimationClip::default()
        };
        let mut pose = Pose::new(&model);
        let mut deform = DeformPose::default();
        evaluate_pose(&model, &ctx, Some(&clip), 1.0, &mut pose);
        build_palette(&model, &ctx, &pose, &mut deform);
        // Fully on the child: shifted by the full +3 X.
        let (p0, _) = deform_corner(&model, &ctx, &deform, 0);
        assert!(p0.abs_diff_eq(Vec3::new(3.0, 1.0, 0.0), 1e-5), "{p0}");
        // Half root (unmoved) / half child: shifted by +1.5 X.
        let (p1, _) = deform_corner(&model, &ctx, &deform, 1);
        assert!(p1.abs_diff_eq(Vec3::new(2.5, 0.5, 0.0), 1e-5), "{p1}");
        // The clip envelope spans both poses.
        let bounds = clip_bounds(&model, &ctx, &clip).unwrap();
        assert!((bounds.max.x - 3.0).abs() < 1e-5, "{bounds:?}");
        assert!(bounds.min.x.abs() < 1e-5, "{bounds:?}");
    }

    #[test]
    fn an_unskinned_corner_rides_its_node_rigidly() {
        let mut model = skinned_triangle();
        model.skin = None;
        // The triangle belongs to node 1; move node 1.
        model.triangles.node = vec![1];
        let ctx = AnimContext::new(&model);
        let clip = AnimationClip {
            time_end: 1.0,
            tracks: vec![NodeTrack {
                node: 1,
                translation: vec![key(0.0, Vec3::new(0.0, 1.0, 4.0))],
                ..NodeTrack::default()
            }],
            ..AnimationClip::default()
        };
        let mut pose = Pose::new(&model);
        let mut deform = DeformPose::default();
        evaluate_pose(&model, &ctx, Some(&clip), 0.0, &mut pose);
        build_palette(&model, &ctx, &pose, &mut deform);
        let (p1, _) = deform_corner(&model, &ctx, &deform, 1);
        assert!(p1.abs_diff_eq(Vec3::new(1.0, 0.5, 4.0), 1e-5), "{p1}");
    }

    #[test]
    fn morph_offsets_add_before_skinning() {
        let mut model = skinned_triangle();
        model.morph = Some(MorphData {
            channels: vec![MorphChannel {
                name: "puff".to_owned(),
                mesh_node: 0,
                rest_weight: 0.0,
                keyframes: vec![MorphKeyframe {
                    shape: 0,
                    target_weight: 1.0,
                }],
            }],
            shapes: vec![MorphShape {
                name: "puff".to_owned(),
            }],
            offsets: vec![0, 1, 1, 1],
            shape: vec![0],
            position: vec![Vec3::Z],
            normal: vec![Vec3::ZERO],
        });
        let ctx = AnimContext::new(&model);
        let clip = AnimationClip {
            time_end: 1.0,
            morph_tracks: vec![MorphTrack {
                channel: 0,
                keys: vec![key(0.0, 0.0), key(1.0, 1.0)],
            }],
            ..AnimationClip::default()
        };
        let mut pose = Pose::new(&model);
        let mut deform = DeformPose::default();
        evaluate_pose(&model, &ctx, Some(&clip), 0.5, &mut pose);
        assert_eq!(pose.shape_weights, vec![0.5]);
        build_palette(&model, &ctx, &pose, &mut deform);
        let (p0, _) = deform_corner(&model, &ctx, &deform, 0);
        assert!(p0.abs_diff_eq(Vec3::new(0.0, 1.0, 0.5), 1e-5), "{p0}");
        assert_eq!(model.validate_deform(), Ok(()));
    }

    #[test]
    fn in_between_keyframes_blend_like_ufbx() {
        let channel = MorphChannel {
            name: "c".to_owned(),
            mesh_node: 0,
            rest_weight: 0.0,
            keyframes: vec![
                MorphKeyframe {
                    shape: 0,
                    target_weight: 0.5,
                },
                MorphKeyframe {
                    shape: 1,
                    target_weight: 1.0,
                },
            ],
        };
        let mut out = Vec::new();
        channel_effective_weights(&channel, 0.25, &mut out);
        assert_eq!(out, vec![0.5, 0.0]);
        channel_effective_weights(&channel, 0.5, &mut out);
        assert_eq!(out, vec![1.0, 0.0]);
        channel_effective_weights(&channel, 0.75, &mut out);
        assert_eq!(out, vec![0.5, 0.5]);
        channel_effective_weights(&channel, 1.0, &mut out);
        assert_eq!(out, vec![0.0, 1.0]);
        // Past the last target the last segment extrapolates linearly, as ufbx.
        channel_effective_weights(&channel, 1.5, &mut out);
        assert_eq!(out, vec![-1.0, 2.0]);
        channel_effective_weights(&channel, 0.0, &mut out);
        assert_eq!(out, vec![0.0, 0.0]);

        // The common single-target channel is just the weight itself.
        let simple = MorphChannel {
            keyframes: vec![MorphKeyframe {
                shape: 0,
                target_weight: 1.0,
            }],
            ..channel
        };
        channel_effective_weights(&simple, 0.3, &mut out);
        assert_eq!(out, vec![0.3]);
    }

    #[test]
    fn unnormalized_weights_are_normalized_by_their_sum() {
        let mut model = skinned_triangle();
        {
            let skin = model.skin.as_mut().unwrap();
            // Corner 0's single influence at weight 2.0 must still land exactly
            // on the bone, not twice as far.
            skin.weights[0] = 2.0;
        }
        let ctx = AnimContext::new(&model);
        let clip = AnimationClip {
            time_end: 1.0,
            tracks: vec![NodeTrack {
                node: 1,
                translation: vec![key(0.0, Vec3::new(3.0, 1.0, 0.0))],
                ..NodeTrack::default()
            }],
            ..AnimationClip::default()
        };
        let mut pose = Pose::new(&model);
        let mut deform = DeformPose::default();
        evaluate_pose(&model, &ctx, Some(&clip), 0.0, &mut pose);
        build_palette(&model, &ctx, &pose, &mut deform);
        let (p0, _) = deform_corner(&model, &ctx, &deform, 0);
        assert!(p0.abs_diff_eq(Vec3::new(3.0, 1.0, 0.0), 1e-5), "{p0}");
    }

    /// Two rigid mesh nodes, one triangle each, one of them animated: the shape
    /// `clip_bounds`'s per-frame walk is narrowed on. `translated` is what the
    /// clip pushes node 1 to at its end key.
    fn partly_animated_model(translated: Vec3) -> ModelData {
        let corner = |x: f32, y: f32| Vertex {
            position: Vec3::new(x, y, 0.0),
            ..Vertex::default()
        };
        ModelData {
            vertices: vec![
                corner(0.0, 0.0),
                corner(1.0, 0.0),
                corner(0.0, 1.0),
                corner(4.0, 0.0),
                corner(5.0, 0.0),
                corner(4.0, 1.0),
                corner(8.0, 0.0),
                corner(9.0, 0.0),
                corner(8.0, 1.0),
            ],
            indices: (0..9).collect(),
            faces: (0..3)
                .map(|face| TopologyFace {
                    first_index: face * 3,
                    index_count: 3,
                })
                .collect(),
            triangles: TriangleData {
                to_face: vec![0, 1, 2],
                material: vec![0, 0, 0],
                node: vec![0, 1, 2],
            },
            nodes: vec![
                // Untracked root: static for the whole clip.
                SceneNode::default(),
                // The tracked node.
                SceneNode::default(),
                // Untracked, but a child of the tracked node — it rides along, so
                // `clip_moved_nodes` has to reach it through the parent link.
                SceneNode {
                    parent: Some(1),
                    ..SceneNode::default()
                },
            ],
            stats: ModelStats {
                vertex_count: 9,
                triangle_count: 3,
                ..ModelStats::default()
            },
            // Corner-expanded, one logical vertex each, as import produces.
            corner_to_logical: (0..9).collect(),
            animations: vec![AnimationClip {
                name: "move".to_owned(),
                time_begin: 0.0,
                time_end: 1.0,
                // Only node 1 is tracked; node 0 must be measured once, at rest.
                tracks: vec![NodeTrack {
                    node: 1,
                    translation: vec![
                        Key {
                            time: 0.0,
                            value: Vec3::ZERO,
                        },
                        Key {
                            time: 1.0,
                            value: translated,
                        },
                    ],
                    ..NodeTrack::default()
                }],
                frame_rate: 24.0,
                ..AnimationClip::default()
            }],
            ..ModelData::default()
        }
    }

    /// The definition `clip_bounds` is an optimization of: the union of the whole
    /// mesh's bounds over every frame, measured with no knowledge of which nodes
    /// the clip touches — nor of which corners a bounds walk visits, so it holds
    /// with or without a corner map.
    fn brute_force_clip_bounds(
        model: &ModelData,
        ctx: &AnimContext,
        clip: &AnimationClip,
    ) -> Bounds {
        let mut pose = Pose::new(model);
        let mut deform = DeformPose::default();
        let mut bounds = Bounds::EMPTY;
        for frame in 0..clip.frame_count() {
            evaluate_pose(model, ctx, Some(clip), clip.frame_time(frame), &mut pose);
            build_palette(model, ctx, &pose, &mut deform);
            for corner in 0..model.vertices.len() {
                bounds.include_point(deform_corner(model, ctx, &deform, corner).0);
            }
        }
        bounds
    }

    /// `clip_bounds` only re-measures the corners the clip can move; the corners
    /// it leaves alone are measured once, at rest. That must give exactly what
    /// walking the whole mesh every frame gives — including the static node's
    /// contribution, which no frame of the clip moves.
    #[test]
    fn clip_bounds_matches_walking_every_corner_every_frame() {
        for translated in [
            Vec3::new(10.0, 0.0, 0.0),
            // Backwards, so the animated node's envelope no longer contains its
            // rest position on that axis: a static remainder measured from the
            // whole model's rest bounds would be too big here.
            Vec3::new(-9.0, -3.0, 2.0),
            // Not moving at all: the clip has a track but it changes nothing.
            Vec3::ZERO,
        ] {
            let model = partly_animated_model(translated);
            let ctx = AnimContext::new(&model);
            let clip = &model.animations[0];
            let measured = clip_bounds(&model, &ctx, clip).expect("bounds");
            let expected = brute_force_clip_bounds(&model, &ctx, clip);
            assert_eq!(measured.min, expected.min, "min for {translated}");
            assert_eq!(measured.max, expected.max, "max for {translated}");
        }
    }

    /// A clip that tracks nothing leaves every corner static, so the whole
    /// per-frame walk is skipped and the answer is the rest pose's bounds. (This
    /// is the case a game FBX's empty "Take 001" hits.)
    #[test]
    fn a_clip_with_no_tracks_measures_the_rest_pose() {
        let mut model = partly_animated_model(Vec3::X);
        model.animations[0].tracks.clear();
        let ctx = AnimContext::new(&model);
        let clip = &model.animations[0];
        assert_eq!(clip_bounds(&model, &ctx, clip), rest_bounds(&model, &ctx));
    }

    /// A clip measured in pieces — what the import does across threads — unites
    /// to exactly the envelope measured whole, wherever the pieces are cut.
    #[test]
    fn pieces_of_a_clip_unite_to_its_whole_envelope() {
        let model = partly_animated_model(Vec3::new(-9.0, -3.0, 2.0));
        let ctx = AnimContext::new(&model);
        let clip = &model.animations[0];
        let whole = clip_bounds(&model, &ctx, clip).expect("bounds");
        let frames = clip.frame_count();
        for size in [1, 3, 7, frames] {
            let mut united = Bounds::EMPTY;
            for start in (0..frames).step_by(size) {
                let piece = clip_bounds_over(&model, &ctx, clip, start..(start + size).min(frames))
                    .expect("piece");
                united.include_point(piece.min);
                united.include_point(piece.max);
            }
            assert_eq!(united, whole, "pieces of {size} frames");
        }
    }

    /// What `optimize` assembles for a level of a source with a clip but neither
    /// skin nor morph: no corner map, yet the logical vertex count and the clips
    /// are carried. `needs_deform` is true for any clip, so its bounds come from
    /// here — and the walk used to size its corner table from the count alone,
    /// find nothing in it, and measure no mesh at all.
    #[test]
    fn a_mesh_with_a_clip_but_no_corner_map_is_still_measured() {
        let mut model = partly_animated_model(Vec3::new(10.0, 0.0, 0.0));
        model.corner_to_logical.clear();
        assert!(model.needs_deform() && model.stats.vertex_count > 0);
        assert_eq!(model.validate_deform(), Ok(()));
        let ctx = AnimContext::new(&model);

        // Every node rests where its world matrix says, so the default pose is
        // the buffer as it stands.
        let mut flat = model.clone();
        flat.recompute_bounds();
        assert_eq!(rest_bounds(&model, &ctx), flat.bounds);

        let clip = &model.animations[0];
        let envelope = clip_bounds(&model, &ctx, clip).expect("the clip moves a mesh");
        assert_eq!(envelope, brute_force_clip_bounds(&model, &ctx, clip));
        assert_eq!(envelope.max.x, 19.0, "node 1 and its child travel 10 m");
    }

    /// A skin row of zeros is legal and has nothing to blend, so `deform_corner`
    /// rides that corner on its own node. The envelope's static/moving split must
    /// make the same call, or a clip moving the mesh node — and not the bones —
    /// would leave that corner measured once, at rest.
    #[test]
    fn a_zero_weight_skin_row_rides_its_node_in_the_envelope_too() {
        let mut model = skinned_triangle();
        // The triangle hangs off a mesh node of its own, outside the skeleton.
        model
            .nodes
            .push(node_with_local("mesh", None, LocalTransform::IDENTITY));
        model.triangles.node = vec![3];
        if let Some(skin) = model.skin.as_mut() {
            for cluster in &mut skin.clusters {
                cluster.mesh_node = 3;
            }
            // Logical vertex 2's two influences, both zero.
            skin.weights[3] = 0.0;
            skin.weights[4] = 0.0;
        }
        model.animations = vec![AnimationClip {
            time_end: 1.0,
            frame_rate: 10.0,
            tracks: vec![NodeTrack {
                node: 3,
                translation: vec![key(0.0, Vec3::ZERO), key(1.0, Vec3::Z * 7.0)],
                ..NodeTrack::default()
            }],
            ..AnimationClip::default()
        }];
        assert_eq!(model.validate_deform(), Ok(()));
        let ctx = AnimContext::new(&model);
        let clip = &model.animations[0];

        let envelope = clip_bounds(&model, &ctx, clip).expect("bounds");
        assert_eq!(envelope, brute_force_clip_bounds(&model, &ctx, clip));
        assert!((envelope.max.z - 8.0).abs() < 1e-5, "{envelope:?}");
    }

    /// Two mesh nodes beside a bone that rests 10 m along +X from where it was
    /// bound: node 0's triangle is skinned wholly to the bone, so the file's
    /// default pose draws it 10 m from its bind-pose buffer, while node 1's
    /// triangle is static.
    fn rest_away_from_bind() -> ModelData {
        let corner = |x: f32, y: f32| Vertex {
            position: Vec3::new(x, y, 0.0),
            ..Vertex::default()
        };
        let mut model = ModelData {
            vertices: vec![
                corner(0.0, 0.0),
                corner(1.0, 0.0),
                corner(0.0, 1.0),
                corner(3.0, 0.0),
                corner(4.0, 0.0),
                corner(3.0, 1.0),
            ],
            indices: (0..6).collect(),
            triangles: TriangleData {
                to_face: Vec::new(),
                material: Vec::new(),
                node: vec![0, 1],
            },
            nodes: vec![
                node_with_local("a", None, LocalTransform::IDENTITY),
                node_with_local("b", None, LocalTransform::IDENTITY),
                node_with_local("bone", None, local(Vec3::X * 10.0)),
            ],
            corner_to_logical: (0..6).collect(),
            stats: ModelStats {
                vertex_count: 6,
                ..ModelStats::default()
            },
            ..ModelData::default()
        };
        model.nodes[2].kind = NodeKind::Bone;
        model.nodes[2].transform = Mat4::from_translation(Vec3::X * 10.0);
        model.skin = Some(SkinData {
            offsets: vec![0, 1, 2, 3, 3, 3, 3],
            bones: vec![2, 2, 2],
            weights: vec![1.0, 1.0, 1.0],
            influence_cluster: vec![0, 0, 0],
            // Bound with the bone at the origin.
            clusters: vec![SkinCluster {
                bone: 2,
                mesh_node: 0,
                world_to_bone_bind: Mat4::IDENTITY,
                mesh_node_to_bone: Mat4::IDENTITY,
                bind_to_world: Mat4::IDENTITY,
                name: String::new(),
            }],
            deformers: Vec::new(),
        });
        assert_eq!(model.validate_deform(), Ok(()));
        // What import measures for a model that deforms.
        model.bounds = rest_bounds(&model, &AnimContext::new(&model));
        model
    }

    /// What every host draws with while no clip is on: the default pose for a model
    /// that deforms, however far that is from its buffers, and nothing for one whose
    /// buffers are already what is shown.
    #[test]
    fn a_model_is_drawn_at_rest_and_not_as_it_was_bound() {
        let model = rest_away_from_bind();
        let ctx = AnimContext::new(&model);
        let deform = rest_deform(&model).expect("a skinned model is posed even at rest");
        let (corner, _) = deform_corner(&model, &ctx, &deform, 0);
        assert!(corner.abs_diff_eq(Vec3::X * 10.0, 1e-6), "{corner}");
        assert_eq!(posed_bounds(&model, &ctx, &deform), model.bounds);

        assert_eq!(rest_deform(&crate::demo_cube_model()), None);
    }

    fn x_span(bounds: Option<Bounds>) -> Option<(f32, f32)> {
        bounds.map(|bounds| (bounds.min.x, bounds.max.x))
    }

    /// `bounds` of a model that deforms is its default pose; hiding a mesh used
    /// to measure what was left from the bind-pose buffer instead, so the box
    /// jumped 10 m the moment anything was hidden.
    #[test]
    fn hiding_a_mesh_keeps_the_box_in_the_pose_on_screen() {
        let model = rest_away_from_bind();
        assert_eq!(x_span(model.bounds), Some((3.0, 11.0)));
        assert_eq!(model.visible_bounds(&[]), model.bounds);

        // The skinned triangle where the rest pose draws it, not at x 0..1.
        assert_eq!(x_span(model.visible_bounds(&[1])), Some((10.0, 11.0)));
        assert_eq!(x_span(model.visible_bounds(&[0])), Some((3.0, 4.0)));
        assert_eq!(model.visible_bounds(&[0, 1]), None);
    }

    /// The Only Selection box of a model that deforms is in the pose on screen
    /// too: one selected triangle measures where Visible Only would put it with
    /// every other node hidden, all of them measure `bounds`, none measure nothing.
    #[test]
    fn a_selected_triangle_is_measured_in_the_pose_on_screen() {
        let model = rest_away_from_bind();
        let ctx = AnimContext::new(&model);
        let count = model.triangles.node.len();
        for (triangle, &node) in model.triangles.node.iter().enumerate() {
            let mut mask = vec![false; count];
            mask[triangle] = true;
            let others: Vec<u32> = model
                .triangles
                .node
                .iter()
                .copied()
                .filter(|&other| other != node)
                .collect();
            assert_eq!(
                triangle_rest_bounds(&model, &ctx, &mask),
                model.visible_bounds(&others)
            );
        }
        assert_eq!(
            triangle_rest_bounds(&model, &ctx, &vec![true; count]),
            model.bounds
        );
        assert_eq!(
            triangle_rest_bounds(&model, &ctx, &vec![false; count]),
            None
        );
    }

    /// The Visible Only box of a selected clip: its envelope over only the meshes
    /// left visible, which is what a caller measuring it off the redraw path asks
    /// for.
    #[test]
    fn a_visible_only_envelope_follows_only_the_visible_meshes() {
        let mut model = rest_away_from_bind();
        // The bone slides on another 5 m along +X.
        model.animations = vec![AnimationClip {
            time_end: 1.0,
            frame_rate: 10.0,
            tracks: vec![NodeTrack {
                node: 2,
                translation: vec![key(0.0, Vec3::X * 10.0), key(1.0, Vec3::X * 15.0)],
                ..NodeTrack::default()
            }],
            ..AnimationClip::default()
        }];
        let ctx = AnimContext::new(&model);
        let clip = &model.animations[0];
        let frames = 0..clip.frame_count();
        let visible = |hidden: &[u32]| {
            x_span(visible_clip_bounds_over(
                &model,
                &ctx,
                clip,
                frames.clone(),
                hidden,
            ))
        };

        assert_eq!(visible(&[]), x_span(clip_bounds(&model, &ctx, clip)));
        assert_eq!(visible(&[]), Some((3.0, 16.0)));
        assert_eq!(visible(&[1]), Some((10.0, 16.0)));
        assert_eq!(visible(&[0]), Some((3.0, 4.0)));
        assert_eq!(visible(&[0, 1]), None);
        // The rest-pose twin agrees on what is visible.
        assert_eq!(
            x_span(visible_rest_bounds(&model, &ctx, &[1])),
            Some((10.0, 11.0))
        );
    }
}
