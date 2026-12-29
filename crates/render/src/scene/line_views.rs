//! The derived line overlays: built when their view turns on, freed when it
//! turns off (invariant 3).
//!
//! Each `sync_*` compares against the **borrowed** frame inputs and only
//! `to_vec()`s its bake key on the rebuild path, so a steady-state frame
//! allocates nothing. The model wireframe is the one documented exception: it is
//! an *edge list* over the mesh's own vertices, kept across toggles.
//!
//! None of them can fail a frame. What the device has no room for is drawn without
//! ([`rebuild`]).

use std::ffi::CStr;

use bytemuck::Pod;
use review_model::{Bounds, ModelData};

use crate::geometry::{
    BoneTint, audit_lines, bounding_box_lines, face_normal_lines, group_triangles, heat_vertices,
    model_pivot, node_edge_lines, pivot_half_extent, pivot_lines, skeleton_fill_triangles,
    skeleton_lines, skin_weight_vertices, trajectory_geometry, trajectory_node_colors,
    uv_seam_lines, vertex_color_view_vertices, vertex_normal_lines, wireframe_edge_indices,
};
use crate::rhi::{GpuError, GpuResult, IndexBuffer, StorageBuffer, VertexBuffer};
use crate::selection::{Selection, selection_bounds};
use crate::{ActiveMaterial, BoundingBoxScope, SceneDebugOptions, ShadingMode, TrajectoryOverlay};

use super::gpu::SceneGpu;
use super::slot::{
    BoundingBoxParams, DerivedViews, NormalParams, PivotParams, SKELETON_FILL_ALPHA,
    SkeletonParams, SkinWeightParams, TrajectoryParams, UvSeamParams,
};
use super::vertex::{SceneVertex, SceneVertices, VertexList};

/// Put what `build` makes in `slot`, or leave the slot empty where the device refuses
/// it.
///
/// The old buffer goes first, since a device with room for one may have none for two.
/// A refusal is kept in `refused` for the end of the frame
/// ([`SceneGpu::take_refusal`]), and the caller puts the view on record as built all
/// the same: so it is said once, and the view is missing until what it is made from
/// changes, rather than built again in full for every frame to be refused again.
pub(super) fn rebuild<T>(
    slot: &mut Option<T>,
    refused: &mut Option<GpuError>,
    build: impl FnOnce() -> GpuResult<Option<T>>,
) {
    *slot = None;
    match build() {
        Ok(built) => *slot = built,
        Err(error) => note_refusal(refused, error),
    }
}

/// Keep the first refusal of a frame to hand back, and log every one of them.
pub(super) fn note_refusal(refused: &mut Option<GpuError>, error: GpuError) {
    log::warn!("drawing without what the device refused: {error}");
    refused.get_or_insert(error);
}

/// Build an optional vertex buffer from `vertices`: `None` for an empty set (sokol
/// rejects a zero-byte buffer, and the draw is skipped anyway), else an immutable
/// [`VertexBuffer`]. The views drawn in the mesh's place (the heat maps, the vertex
/// colours) use this so an off / empty view holds no allocation. `label` names the view
/// where a refusal is reported.
pub(super) fn optional_vertex_buffer(
    vertices: &[SceneVertex],
    label: &'static CStr,
) -> GpuResult<Option<VertexBuffer>> {
    if vertices.is_empty() {
        Ok(None)
    } else {
        VertexBuffer::new(vertices, label).map(Some)
    }
}

/// [`optional_vertex_buffer`] for a draw list over the mesh's own vertices.
pub(super) fn optional_index_buffer(
    indices: &[u32],
    label: &'static CStr,
) -> GpuResult<Option<IndexBuffer>> {
    if indices.is_empty() {
        Ok(None)
    } else {
        IndexBuffer::new(indices, label).map(Some)
    }
}

/// [`optional_vertex_buffer`] for a list the vertex shader pulls for itself.
pub(super) fn optional_storage_buffer<T: Pod>(
    elements: &[T],
    label: &'static CStr,
) -> GpuResult<Option<StorageBuffer<T>>> {
    if elements.is_empty() {
        Ok(None)
    } else {
        StorageBuffer::immutable(elements, label).map(Some)
    }
}

/// How strongly a wire-drawn mesh's edges show where something hides them.
const WIRE_MESH_HIDDEN_ALPHA: f32 = 0.3;

/// [`optional_vertex_buffer`] for a list with deform lanes of its own: the line views
/// and the skeleton's octahedra.
pub(super) fn optional_scene_vertices(
    list: &VertexList,
    label: &'static CStr,
) -> GpuResult<Option<SceneVertices>> {
    if list.is_empty() {
        Ok(None)
    } else {
        SceneVertices::new(list, list.lanes(), label).map(Some)
    }
}

/// A normal-line builder: `(model, deform lanes, length scale, color, hidden
/// nodes)` → line vertices. The face and vertex variants share the shape.
pub(super) type NormalLineBuilder =
    fn(&ModelData, &[[u32; 4]], f32, [f32; 4], &[u32]) -> VertexList;

/// Reconcile one normal-line view (face or vertex normals — the same shape,
/// differing only in the toggle and `lines` builder): rebuild when on + drifted
/// (compared against the borrowed inputs, so a steady-state frame allocates
/// nothing), free when off.
#[allow(clippy::too_many_arguments)] // Disjoint &mut field pairs + the view's plain inputs.
pub(super) fn sync_normal_view(
    model: &ModelData,
    lanes: &[[u32; 4]],
    buf: &mut Option<SceneVertices>,
    baked: &mut Option<NormalParams>,
    refused: &mut Option<GpuError>,
    label: &'static CStr,
    on: bool,
    length: f32,
    color: [f32; 4],
    hidden: &[u32],
    lines: NormalLineBuilder,
) {
    let unchanged = match (&baked, on) {
        (None, false) => true,
        (Some(params), true) => {
            params.length == length && params.color == color && params.hidden == hidden
        }
        _ => false,
    };
    if unchanged {
        return;
    }
    if on {
        let vertices = lines(model, lanes, length, color, hidden);
        rebuild(buf, refused, || optional_scene_vertices(&vertices, label));
    } else {
        *buf = None;
    }
    *baked = on.then(|| NormalParams {
        length,
        color,
        hidden: hidden.to_vec(),
    });
}

impl SceneGpu {
    /// Free both slots' ghost wireframes (invariant 3) — the overlay view is no
    /// longer showing one.
    pub(super) fn release_ghost_wireframes(&mut self) {
        for slot in [&mut self.active, &mut self.idle] {
            slot.ghost_wireframe_edges = None;
            slot.ghost_wireframe_baked = None;
        }
    }

    /// Build-on-demand / free-on-off for the derived line views (invariant 3).
    /// A view's buffer is (re)built when its toggle is on and its baked params
    /// drift from the current options, and dropped to `None` when off. Unchanged
    /// views are left untouched, and the drift checks compare against the
    /// *borrowed* frame inputs, so a steady-state frame allocates nothing.
    /// `scene_bounds` is what the All Meshes bounding box draws when given (a
    /// clip's envelope), else the model's own bounds.
    #[allow(clippy::too_many_arguments)] // One frame's plain inputs, each its own type.
    pub(super) fn sync_line_views(
        &mut self,
        model: &ModelData,
        model_revision: u64,
        debug: SceneDebugOptions,
        selection: Selection,
        hidden_meshes: &[u32],
        selected_nodes: &[u32],
        scene_bounds: Option<Bounds>,
    ) {
        // A different mesh invalidates every view derived from it, whatever the
        // view's own parameters are doing (see `ModelSlot::views_revision`).
        // Dropping them here is what lets each bake key below stay purely about
        // its own settings; the ones still switched on rebuild in this same call.
        if self.active.views_revision != model_revision {
            self.active.views = DerivedViews::default();
            self.active.views_revision = model_revision;
        }

        // Wireframe: built on first use and then *kept* across toggles — the one
        // documented exception to invariant 3 (see `DerivedViews::wireframe_edges`).
        // On in both the wireframe overlay and the wireframe-only shading mode.
        // Its colour and width are uniforms, so only the Outliner's hidden set can
        // drift it (edges of a hidden mesh disappear with the mesh); a colour or
        // width drag rebuilds nothing.
        let wireframe_on =
            debug.wireframe_overlay || matches!(debug.shading_mode, ShadingMode::Wireframe);
        let wireframe_stale = self.active.views.wireframe_baked.as_deref() != Some(hidden_meshes);
        if wireframe_on && wireframe_stale {
            let edges = wireframe_edge_indices(model, self.active.lanes(), hidden_meshes);
            rebuild(
                &mut self.active.views.wireframe_edges,
                &mut self.refused,
                || optional_storage_buffer(&edges, c"wireframe"),
            );
            self.active.views.wireframe_baked = Some(hidden_meshes.to_vec());
        } else if !wireframe_on && self.active.views.wireframe_edges.is_none() {
            // Nothing to keep of one the device refused, so that switching it on again
            // asks again, as it does for every other view.
            self.active.views.wireframe_baked = None;
        }

        // Bounding box: only the inputs the chosen scope depends on go in the bake
        // key, so an unrelated change can't rebuild the box.
        let scope = debug.bounding_box_scope;
        let scope_hidden: &[u32] = match scope {
            BoundingBoxScope::VisibleOnly => hidden_meshes,
            _ => &[],
        };
        let scope_selection = match scope {
            BoundingBoxScope::OnlySelection => selection,
            _ => Selection::None,
        };
        let scope_nodes: &[u32] = match scope {
            BoundingBoxScope::OnlySelection => selected_nodes,
            _ => &[],
        };
        // With nothing hidden, Visible Only is the whole model, and the UI labels it
        // with the scene bounds (a selected clip's envelope), so the box must be
        // drawn from the same figure.
        let scope_bounds = match scope {
            BoundingBoxScope::AllMeshes => scene_bounds,
            BoundingBoxScope::VisibleOnly if scope_hidden.is_empty() => scene_bounds,
            _ => None,
        };
        let bounding_box_unchanged = match (
            &self.active.views.bounding_box_baked,
            debug.show_bounding_box,
        ) {
            (None, false) => true,
            (Some(params), true) => {
                params.color == debug.bounding_box_color
                    && params.scope == scope
                    && params.hidden == scope_hidden
                    && params.selection == scope_selection
                    && params.selected_nodes == scope_nodes
                    && params.bounds == scope_bounds
            }
            _ => false,
        };
        if !bounding_box_unchanged {
            let bounds = if debug.show_bounding_box {
                match scope {
                    BoundingBoxScope::AllMeshes => scope_bounds.or(model.bounds),
                    BoundingBoxScope::OnlySelection => {
                        selection_bounds(model, scope_selection, scope_nodes)
                    }
                    BoundingBoxScope::VisibleOnly if scope_hidden.is_empty() => {
                        scope_bounds.or(model.bounds)
                    }
                    BoundingBoxScope::VisibleOnly => model.visible_bounds(scope_hidden),
                }
            } else {
                None
            };
            let lines = bounds
                .map(|bounds| bounding_box_lines(bounds, debug.bounding_box_color))
                .unwrap_or_default();
            rebuild(
                &mut self.active.views.bounding_box_buf,
                &mut self.refused,
                || optional_scene_vertices(&lines, c"bounding box"),
            );
            self.active.views.bounding_box_baked =
                debug.show_bounding_box.then(|| BoundingBoxParams {
                    color: debug.bounding_box_color,
                    scope,
                    hidden: scope_hidden.to_vec(),
                    selection: scope_selection,
                    selected_nodes: scope_nodes.to_vec(),
                    bounds: scope_bounds,
                });
        }

        // The two normal-line views share one shape (length + color + hidden set),
        // differing only in the toggle and line builder.
        let lanes = self
            .active
            .deform_layout
            .as_ref()
            .map_or(&[][..], |layout| layout.corner.as_slice());
        sync_normal_view(
            model,
            lanes,
            &mut self.active.views.face_normal_buf,
            &mut self.active.views.face_baked,
            &mut self.refused,
            c"face normals",
            debug.face_normals,
            debug.face_normal_length,
            debug.face_normal_color,
            hidden_meshes,
            face_normal_lines,
        );
        sync_normal_view(
            model,
            lanes,
            &mut self.active.views.vertex_normal_buf,
            &mut self.active.views.vertex_baked,
            &mut self.refused,
            c"vertex normals",
            debug.vertex_normals,
            debug.vertex_normal_length,
            debug.vertex_normal_color,
            hidden_meshes,
            vertex_normal_lines,
        );

        // UV seams: the edges where the chosen UV set is cut. Its own shape rather
        // than a third `sync_normal_view` — there is no line length, and the UV
        // channel is part of the key because changing it changes which edges are
        // seams at all, not merely how they look.
        let uv_seam_unchanged = match (&self.active.views.uv_seam_baked, debug.uv_seams) {
            (None, false) => true,
            (Some(params), true) => {
                params.color == debug.uv_seam_color
                    && params.channel == debug.uv_seam_channel
                    && params.hidden == hidden_meshes
            }
            _ => false,
        };
        if !uv_seam_unchanged {
            let lines = if debug.uv_seams {
                uv_seam_lines(
                    model,
                    lanes,
                    debug.uv_seam_color,
                    debug.uv_seam_channel,
                    hidden_meshes,
                )
            } else {
                VertexList::default()
            };
            rebuild(
                &mut self.active.views.uv_seam_buf,
                &mut self.refused,
                || optional_scene_vertices(&lines, c"UV seams"),
            );
            self.active.views.uv_seam_baked = debug.uv_seams.then(|| UvSeamParams {
                color: debug.uv_seam_color,
                channel: debug.uv_seam_channel,
                hidden: hidden_meshes.to_vec(),
            });
        }

        // Pivot marker: a 3-axis cross at the model's origin. Its bytes depend only
        // on the model (pivot position + size), so the bake key rebuilds it on a
        // model swap and the buffer is freed while the toggle is off.
        let want_pivot = debug.show_pivot.then(|| PivotParams {
            pivot: model_pivot(model),
            half: pivot_half_extent(model),
        });
        if self.active.views.pivot_baked != want_pivot {
            let lines = want_pivot
                .as_ref()
                .map(|params| pivot_lines(params.pivot, params.half))
                .unwrap_or_default();
            rebuild(&mut self.active.views.pivot_buf, &mut self.refused, || {
                optional_scene_vertices(&lines, c"pivot")
            });
            self.active.views.pivot_baked = want_pivot;
        }
    }

    /// Build (or free) the skin-weight heat map's vertex buffer.
    ///
    /// Active only while the Skin Weights material is chosen *and* the model
    /// actually carries skin — a model without it falls back to the ordinary mesh
    /// rather than showing a blank one. Freed the moment the mode changes
    /// (invariant 3), so the steady-state shaded view holds nothing.
    ///
    /// Rebuilt on every change of the selected bone set, which is what makes the
    /// heat map follow the Outliner. That is a full vertex re-upload (32 bytes
    /// per render vertex); the alternative — a per-vertex weight lookup in the
    /// shader — would need a storage buffer and a capability gate (invariant 4)
    /// to save a cost only paid on an explicit click.
    pub(super) fn sync_skin_weights(
        &mut self,
        model: &ModelData,
        model_revision: u64,
        debug: SceneDebugOptions,
        selected_bones: &[u32],
    ) {
        // A density heat map takes the slot over (`sync_heat_map`).
        let active = debug.active_material == ActiveMaterial::SkinWeights
            && model.skin.is_some()
            && !debug.heat_map.is_active();
        // Drift check against the borrowed inputs — no per-frame key allocation.
        let unchanged = match (&self.active.views.weights_baked, active) {
            (None, false) => true,
            (Some(params), true) => {
                params.model_revision == model_revision && params.selected == selected_bones
            }
            _ => false,
        };
        if unchanged {
            return;
        }
        let vertices = if active {
            skin_weight_vertices(model, self.active.lanes(), selected_bones)
        } else {
            Vec::new()
        };
        rebuild(
            &mut self.active.views.weights_buf,
            &mut self.refused,
            || optional_vertex_buffer(&vertices, c"skin weights"),
        );
        self.active.views.weights_baked = active.then(|| SkinWeightParams {
            model_revision,
            selected: selected_bones.to_vec(),
        });
    }

    /// Build (or free) the density heat map, in the skin-weight map's buffer slot:
    /// rebuilt when the model or the map's parameters change, freed when it is
    /// switched off (invariant 3). Call after [`Self::sync_skin_weights`].
    pub(super) fn sync_heat_map(
        &mut self,
        model: &ModelData,
        model_revision: u64,
        debug: SceneDebugOptions,
    ) {
        let views = &mut self.active.views;
        if !debug.heat_map.is_active() {
            if views.heat_baked.take().is_some() && views.weights_baked.is_none() {
                views.weights_buf = None;
            }
            return;
        }
        let key = (model_revision, debug.heat_map);
        if views.heat_baked == Some(key) {
            return;
        }
        let vertices = heat_vertices(model, self.active.lanes(), debug.heat_map);
        let views = &mut self.active.views;
        rebuild(&mut views.weights_buf, &mut self.refused, || {
            optional_vertex_buffer(&vertices, c"heat map")
        });
        views.weights_baked = None;
        views.heat_baked = Some(key);
    }

    /// Build (or free) the vertex colours view's own buffer (a palette index, or
    /// one channel as grey) in the skin-weight map's buffer slot, when no heat
    /// map or weight map holds it: rebuilt when the model, the mode, the channel
    /// or the palette change, freed when switched off (invariant 3). Call after
    /// [`Self::sync_heat_map`].
    pub(super) fn sync_indexed_colors(
        &mut self,
        model: &ModelData,
        model_revision: u64,
        debug: SceneDebugOptions,
        palette: &[[f32; 3]],
    ) {
        let views = &mut self.active.views;
        let held_elsewhere = views.heat_baked.is_some() || views.weights_baked.is_some();
        if !debug.vertex_color_buffer() || held_elsewhere {
            if views.indexed_baked.take().is_some() && !held_elsewhere {
                views.weights_buf = None;
            }
            return;
        }
        if views
            .indexed_baked
            .as_ref()
            .is_some_and(|(revision, mode, view, baked)| {
                *revision == model_revision
                    && *mode == debug.vertex_color_mode
                    && *view == debug.indexed_color
                    && baked == palette
            })
        {
            return;
        }
        let vertices = vertex_color_view_vertices(
            model,
            self.active.lanes(),
            debug.vertex_color_mode,
            debug.indexed_color,
            palette,
        );
        let views = &mut self.active.views;
        rebuild(&mut views.weights_buf, &mut self.refused, || {
            optional_vertex_buffer(&vertices, c"vertex colors")
        });
        views.indexed_baked = Some((
            model_revision,
            debug.vertex_color_mode,
            debug.indexed_color,
            palette.to_vec(),
        ));
    }

    /// Build (or free) the wire-drawn meshes' edges — solid, and faint for where
    /// something hides them — when the nodes or their colour change; freed when
    /// none is drawn that way (invariant 3).
    pub(super) fn sync_wire_meshes(&mut self, model: &ModelData, nodes: &[u32], color: [f32; 4]) {
        let views = &mut self.active.views;
        if nodes.is_empty() {
            views.wire_mesh_edges = None;
            views.wire_mesh_edges_hidden = None;
            views.wire_mesh_baked = None;
            return;
        }
        if views
            .wire_mesh_baked
            .as_ref()
            .is_some_and(|(baked, baked_color)| baked == nodes && *baked_color == color)
        {
            return;
        }
        let lanes = self.active.lanes();
        let solid = node_edge_lines(model, lanes, nodes, color);
        let faint = node_edge_lines(
            model,
            lanes,
            nodes,
            [
                color[0],
                color[1],
                color[2],
                color[3] * WIRE_MESH_HIDDEN_ALPHA,
            ],
        );
        let views = &mut self.active.views;
        let label = c"collision mesh edges";
        rebuild(&mut views.wire_mesh_edges, &mut self.refused, || {
            optional_scene_vertices(&solid, label)
        });
        rebuild(&mut views.wire_mesh_edges_hidden, &mut self.refused, || {
            optional_scene_vertices(&faint, label)
        });
        views.wire_mesh_baked = Some((nodes.to_vec(), color));
    }

    /// Build (or free) the Aud workspace's offender highlight: fill lists per
    /// severity and the edge and dot lines, solid and faint. Rebuilt only when the
    /// overlay's revision moves; freed when nothing is focused (invariant 3).
    pub(super) fn sync_audit_overlay(
        &mut self,
        model: &ModelData,
        overlay: Option<&crate::AuditOverlay<'_>>,
    ) {
        let revision = overlay.map(|overlay| overlay.revision);
        if self.active.views.audit_baked == revision {
            return;
        }
        let views = &mut self.active.views;
        views.audit_fills = [None, None, None];
        views.audit_edges = None;
        views.audit_edges_hidden = None;
        views.audit_dots = None;
        views.audit_dots_hidden = None;
        views.audit_baked = revision;
        let Some(overlay) = overlay else {
            return;
        };
        let triangle_count = model.indices.len() / 3;
        for (severity, triangles) in overlay.fills.iter().enumerate() {
            let (indices, _) = group_triangles(
                model,
                None,
                triangles
                    .iter()
                    .map(|&t| t as usize)
                    .filter(|&t| t < triangle_count),
            );
            rebuild(
                &mut self.active.views.audit_fills[severity],
                &mut self.refused,
                || optional_index_buffer(&indices, c"highlighted faces"),
            );
        }
        let lanes = self.active.lanes();
        let (edges, dots) = audit_lines(model, lanes, overlay, 1.0);
        let (edges_hidden, dots_hidden) = audit_lines(model, lanes, overlay, overlay.hidden_alpha);
        let views = &mut self.active.views;
        for (slot, lines, label) in [
            (&mut views.audit_edges, &edges, c"highlighted edges"),
            (&mut views.audit_dots, &dots, c"highlight dots"),
            (
                &mut views.audit_edges_hidden,
                &edges_hidden,
                c"highlighted edges",
            ),
            (
                &mut views.audit_dots_hidden,
                &dots_hidden,
                c"highlight dots",
            ),
        ] {
            rebuild(slot, &mut self.refused, || {
                optional_scene_vertices(lines, label)
            });
        }
    }

    /// Build (or free) the skeleton overlay's two buffers — the octahedron fills
    /// and their outlines — following the same build-on-demand / free-on-off
    /// discipline as the line views (invariant 3): while the toggle is off both are
    /// `None` and the overlay costs nothing.
    ///
    /// The bake key carries the *selected* bone set alongside the colors, because
    /// the highlight is baked per bone into the vertex color rather than applied
    /// from a uniform. That means an Outliner click rebuilds these buffers — the
    /// same trade `sync_selection` makes, and cheap here: a 72-bone rig is a few
    /// thousand vertices.
    ///
    /// While the animation curves are on, each bone with a shown curve is tinted
    /// to match it, so the curves are in the key too: narrowing them with a
    /// selection recolours the bones that lost theirs.
    pub(super) fn sync_skeleton(
        &mut self,
        model: &ModelData,
        model_revision: u64,
        debug: SceneDebugOptions,
        selected_bones: &[u32],
        hovered_bone: Option<u32>,
        trajectories: Option<&TrajectoryOverlay<'_>>,
    ) {
        let on = debug.show_skeleton;
        // Drift check against the borrowed inputs — no per-frame key allocation.
        let unchanged = match (&self.active.views.skeleton_baked, on) {
            (None, false) => true,
            (Some(params), true) => {
                params.model_revision == model_revision
                    && params.selected == selected_bones
                    && params.hovered == hovered_bone
                    && params.scale == debug.skeleton_joint_scale
                    && params.color == debug.skeleton_color
                    && params.selected_color == debug.skeleton_selected_color
                    && params.hover_color == debug.skeleton_hover_color
                    && match (&params.curves, trajectories) {
                        (None, None) => true,
                        (Some(baked), Some(overlay)) => baked.matches(overlay),
                        _ => false,
                    }
            }
            _ => false,
        };
        if unchanged {
            return;
        }
        if on {
            let curves = trajectories
                .map(|overlay| trajectory_node_colors(model, overlay))
                .unwrap_or_default();
            let tint = BoneTint {
                selected: selected_bones,
                hovered: hovered_bone,
                color: debug.skeleton_color,
                selected_color: debug.skeleton_selected_color,
                hover_color: debug.skeleton_hover_color,
                curves: &curves,
            };
            let scale = debug.skeleton_joint_scale;
            let fill = skeleton_fill_triangles(model, tint, scale, SKELETON_FILL_ALPHA);
            let outline = skeleton_lines(model, tint, scale);
            let views = &mut self.active.views;
            rebuild(&mut views.skeleton_fill_buf, &mut self.refused, || {
                optional_scene_vertices(&fill, c"skeleton")
            });
            rebuild(&mut views.skeleton_line_buf, &mut self.refused, || {
                optional_scene_vertices(&outline, c"skeleton outline")
            });
        } else {
            self.active.views.skeleton_fill_buf = None;
            self.active.views.skeleton_line_buf = None;
        }
        self.active.views.skeleton_baked = on.then(|| SkeletonParams {
            model_revision,
            selected: selected_bones.to_vec(),
            hovered: hovered_bone,
            scale: debug.skeleton_joint_scale,
            color: debug.skeleton_color,
            selected_color: debug.skeleton_selected_color,
            hover_color: debug.skeleton_hover_color,
            curves: trajectories.map(TrajectoryParams::of),
        });
    }

    /// Build (or free) the animation curves: the shown paths, their frame dots
    /// and the current-frame markers, rebuilt when the paths or the selection
    /// narrowing them change and dropped the moment the overlay goes away
    /// (invariant 3). Playback rebuilds nothing — the markers ride the pose on
    /// the GPU.
    pub(super) fn sync_trajectories(
        &mut self,
        model: &ModelData,
        trajectories: Option<&TrajectoryOverlay<'_>>,
    ) {
        let unchanged = match (&self.active.views.trajectory_baked, trajectories) {
            (None, None) => true,
            (Some(baked), Some(overlay)) => baked.matches(overlay),
            _ => false,
        };
        if unchanged {
            return;
        }
        let geometry = trajectories
            .map(|overlay| {
                let deforms = self.active.deform_layout.is_some();
                trajectory_geometry(model, overlay, deforms)
            })
            .unwrap_or_default();
        let views = &mut self.active.views;
        let label = c"animation curves";
        rebuild(&mut views.trajectory_line_buf, &mut self.refused, || {
            optional_scene_vertices(&geometry.lines, label)
        });
        rebuild(&mut views.trajectory_dot_buf, &mut self.refused, || {
            optional_scene_vertices(&geometry.dots, label)
        });
        rebuild(&mut views.trajectory_marker_buf, &mut self.refused, || {
            optional_scene_vertices(&geometry.markers, label)
        });
        views.trajectory_baked = trajectories.map(TrajectoryParams::of);
    }
}
