//! Everything the scene renderer caches *per model*:
//! [`ModelSlot`](super::slot::ModelSlot) — the uploaded mesh buffers, the
//! build-on-demand derived views and the selection / visibility draw lists, each with
//! the bake key it was built for — and the `sync_*` builders that reconcile them with
//! the live frame.
//!
//! Invariant 3 lives here: a derived view's buffer exists only while its toggle is
//! on, is rebuilt when its baked parameters drift, and is dropped the moment the
//! toggle goes off, so the steady-state shaded view holds no derived buffers. The
//! passes that *draw* these buffers are in [`super::gpu`].
//!
//! What is left here is the mesh upload itself and the UV viewport's views; the
//! rest is beside it: [`super::slot`] defines the per-model state,
//! [`super::deform_gpu`] the deform tables, [`super::line_views`] the derived
//! overlays and [`super::draw_lists`] the index ordering.

use review_model::ModelData;

use crate::geometry::deform::DeformLayout;
use crate::geometry::{UvNodeScope, model_mesh, uv_edge_indices, uv_fill_triangles, uv_points};
use crate::material::build_part_key;
use crate::rhi::{GpuResult, IndexBuffer};
use crate::{MaterialMode, UvShadingMode};

use super::deform_gpu::DeformGpu;
use super::gpu::SceneGpu;
use super::line_views::{optional_storage_buffer, rebuild};
use super::slot::{MeshBuffers, NO_MODEL, UvLayout, UvViewParams};
use super::vertex::SceneVertices;

/// How opaque the UV island fill is over a texture: enough to read the islands
/// by, little enough to see the image they cover.
const UV_FILL_OVER_TEXTURE_OPACITY: f32 = 0.35;

impl SceneGpu {
    /// Free both slots' UV viewport buffers (invariant 3) — this frame is a 3D one,
    /// so nothing draws them.
    ///
    /// The counterpart to [`Self::sync_uv_view`]'s build arm, and the only derived view
    /// whose builder is reached from a *different* entry point than the 3D
    /// `sync_frame`: without a free arm here one visit to the UV tab left the whole
    /// layout resident for the rest of the session, since the bake keys alone are only
    /// invalidated by a model swap.
    pub(crate) fn release_uv_views(&mut self) {
        for slot in [&mut self.active, &mut self.idle] {
            slot.views.uv = UvLayout::default();
        }
        // What was refused holds no memory, and is still not news on the next visit.
        self.uv_texture.take_if(|texture| !texture.is_refused());
        self.uv_checker = None;
    }

    /// Build-on-demand for the UV viewport's layout (invariant 3): where the corners lie
    /// is uploaded again only when the model or the channel changes; the edges when
    /// those or the laid-out nodes do; the island fill when any of that or the shading
    /// mode does, and freed in Wire mode — so panning/zooming rebuilds nothing. All
    /// compare against the borrowed inputs, so a steady frame allocates nothing.
    /// Leaving the viewport frees everything, in [`Self::release_uv_views`].
    ///
    /// `selected` is the Outliner's node selection (sorted; empty for none) and
    /// `hidden` its hidden meshes: the view lays out the selection when there is
    /// one, else every node, and never a hidden one ([`UvNodeScope`]). `dimmed`
    /// lowers the fill's opacity, for a texture drawn behind it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn sync_uv_view(
        &mut self,
        model: &ModelData,
        model_revision: u64,
        channel: u32,
        shading_mode: UvShadingMode,
        selected: &[u32],
        hidden: &[u32],
        dimmed: bool,
    ) {
        let layout = &mut self.active.views.uv;
        let points_current = layout.points_baked == Some((model_revision, channel));
        let edges_current = layout
            .edges_baked
            .as_ref()
            .is_some_and(|params| params.matches(model_revision, channel, selected, hidden));
        let fill_current = match (shading_mode, &layout.fill_baked) {
            (UvShadingMode::Wire, baked) => baked.is_none(),
            (mode, Some((params, baked_mode, baked_dimmed))) => {
                *baked_mode == mode
                    && *baked_dimmed == dimmed
                    && params.matches(model_revision, channel, selected, hidden)
            }
            (_, None) => false,
        };
        if points_current && edges_current && fill_current {
            return;
        }

        let scope = UvNodeScope::new(model, selected, hidden);
        let params = || UvViewParams {
            model_revision,
            channel,
            selected: selected.to_vec(),
            hidden: hidden.to_vec(),
        };
        if !(points_current && edges_current) {
            let points = uv_points(model, channel);
            if !points_current {
                rebuild(&mut layout.points, &mut self.refused, || {
                    optional_storage_buffer(&points, c"UV points")
                });
                layout.points_baked = Some((model_revision, channel));
            }
            if !edges_current {
                let edges = uv_edge_indices(model, &points, &scope);
                rebuild(&mut layout.edges, &mut self.refused, || {
                    optional_storage_buffer(&edges, c"UV edges")
                });
                layout.edges_baked = Some(params());
            }
        }
        if !fill_current {
            let opacity = if dimmed {
                UV_FILL_OVER_TEXTURE_OPACITY
            } else {
                1.0
            };
            let fill = match shading_mode {
                UvShadingMode::Wire => Vec::new(),
                UvShadingMode::Shaded => uv_fill_triangles(model, channel, false, opacity, &scope),
                UvShadingMode::Islands => uv_fill_triangles(model, channel, true, opacity, &scope),
            };
            rebuild(&mut layout.fill, &mut self.refused, || {
                optional_storage_buffer(&fill, c"UV islands")
            });
            layout.fill_baked = match shading_mode {
                UvShadingMode::Wire => None,
                mode => Some((params(), mode, dimmed)),
            };
        }
    }

    /// Reconcile the Unique-mode per-triangle mesh-part key: baked by `model_revision`
    /// while Unique is active, freed back to empty otherwise (invariant 3).
    pub(super) fn sync_unique_parts(
        &mut self,
        model: &ModelData,
        model_revision: u64,
        mode: MaterialMode,
    ) {
        let want = matches!(mode, MaterialMode::Unique).then_some(model_revision);
        if self.active.unique_baked == want {
            return;
        }
        match want {
            Some(_) => {
                let (key, count) = build_part_key(model);
                self.active.unique_part_key = key;
                self.active.unique_part_count = count;
            }
            None => {
                self.active.unique_part_key = Vec::new();
                self.active.unique_part_count = 0;
            }
        }
        self.active.unique_baked = want;
    }

    /// Rebuild the mesh buffers + per-material draw ranges when the model, UV channel
    /// or material mode changes (the index reorder groups by the active mode's key).
    /// An empty model leaves `mesh` as `None`. Call after [`Self::sync_unique_parts`].
    ///
    /// `posed` says a pose is being handed over for `model` this frame. That is
    /// what builds the deform path for a model that would not deform by itself —
    /// a rigid one with clips attached from another file — and once built it is
    /// kept for as long as the model is, so leaving the workspace that draws the
    /// pose does not rebuild the mesh.
    pub(super) fn sync_mesh(
        &mut self,
        model: &ModelData,
        model_revision: u64,
        uv_channel: u32,
        mode: MaterialMode,
        posed: bool,
    ) -> GpuResult<()> {
        let model_changed = self.active.mesh_revision != model_revision;
        let deform_arrived = posed
            && !model_changed
            && self.active.deform_layout.is_none()
            && !model.nodes.is_empty();
        if !model_changed
            && !deform_arrived
            && self.active.mesh_uv_channel == uv_channel
            && self.active.mesh_material_mode.groups_by_part() == mode.groups_by_part()
        {
            return Ok(());
        }
        // The last mesh goes, and this one is on record as built, before anything here
        // can fail: a mesh the device refuses is reported once and then missing. On
        // record only afterwards, it would be built again in full for every frame.
        self.active.mesh = None;
        self.active.mesh_revision = model_revision;
        self.active.mesh_uv_channel = uv_channel;
        self.active.mesh_material_mode = mode;
        let key = match mode {
            MaterialMode::Unique if !self.active.unique_part_key.is_empty() => {
                Some(self.active.unique_part_key.as_slice())
            }
            _ => None,
        };
        // The deform layout and its GPU tables are a property of the model alone:
        // built and uploaded on a model change, and carried across a UV-channel or
        // material-mode rebuild, which only reorders the mesh's own buffers. Once
        // uploaded the influence and morph tables are dropped from the CPU side
        // (invariant 1 - the morph table is the model's blend shapes over again);
        // only the per-corner lanes stay, since every mesh-derived overlay copies
        // them.
        //
        // The tables are built whether or not there is a mesh: a skeleton with no
        // mesh (an animation file opened on its own) is posed through the same
        // palette, by its overlay's node lanes.
        if model_changed || deform_arrived {
            self.active.deform = None;
            self.active.deform_layout = DeformLayout::build(model, posed);
            if let Some(layout) = &mut self.active.deform_layout {
                self.active.deform = DeformGpu::new(layout)?;
                layout.release_tables();
            }
        }
        if deform_arrived {
            // The derived views copied the lanes the mesh had before it could
            // deform; back to the slot's "nothing derived yet" sentinel, so they
            // rebuild with the new ones this frame.
            self.active.views_revision = NO_MODEL;
        }
        let (vertices, indices, ranges) = model_mesh(model, self.active.lanes(), uv_channel, key);
        if !indices.is_empty() {
            self.active.mesh = Some(MeshBuffers {
                vertices: SceneVertices::new(&vertices, self.active.lanes(), c"mesh")?,
                indices: IndexBuffer::new(&indices, c"mesh")?,
                ranges,
            });
        }
        Ok(())
    }
}
