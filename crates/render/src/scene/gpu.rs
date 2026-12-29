//! The scene renderer. It owns the GPU-side scene resources (pipelines, buffers,
//! offscreen targets, IBL maps, material table) built lazily on the first frame and
//! drives the per-frame render: the scene draws into offscreen linear-HDR MRT
//! targets, and a composite job tone-maps + sRGB-encodes them into the frame's
//! swapchain pass behind the egui chrome.
//!
//! The full shaded look is the skybox + the per-material PBR/IBL `fs_main` (the
//! material uniform block + its seven texture slots + the IBL maps + the UV checker),
//! drawn one indexed range per material, plus the live tone-map operator switch, the
//! debug line views and the selection highlight.
//!
//! ## Bindings are per program, not per pass
//!
//! sokol takes bindings as a *value* re-applied after every `apply_pipeline`, and it
//! validates that a draw supplies exactly what its shader declared — no more and no
//! less. So there is no "bind the shared scene state once per pass" step any more:
//! each draw assembles the set its own program asks for ([`SceneGpu::mesh_bindings`]
//! for anything running `fs_main`, [`SceneGpu::line_bindings`] for the ones that
//! sample nothing, and the skybox's own), and applies exactly the uniform blocks
//! that program declares.
//!
//! *Exactly* is the operative word for the uniform blocks and for every declared
//! slot, and shdc decides it: a resource a program does not actually read is
//! stripped from its reflection. Leaving a declared slot empty is a validation
//! failure, and so is applying a uniform block the program does not declare. A view
//! or sampler bound in a slot it does *not* declare is merely never read — sokol
//! validates and gathers bindings by walking the shader's slots, not the value's —
//! which is what lets [`SceneGpu::clip_bindings`] hand over a material's seven
//! slots to a program that reads one. Three consequences worth knowing:
//!
//! * `fs_main` never samples the environment cube (the skybox does), so the mesh
//!   binds three IBL maps, not four.
//! * `fs_line` reads none of the fragment-stage scene uniforms, so the line
//!   pipelines apply only the vertex block — while `fs_selection`, which reads the
//!   highlight colour, takes both.
//! * `vs_main` declares all four deform tables and the lanes that index them, so every
//!   program sharing it must bind all five. That is what [`DeformDummies`] is for: a
//!   model without a skin has none of them.
//!
//! ## Ambient occlusion
//!
//! GTAO is a run of offscreen passes before the composite (see [`super::gtao`] for the
//! sequence), and it reads a G-buffer of its own rather than the scene MRT: a
//! **single-sample** mesh-only pass writes the view normal and view Z, so MSAA edge
//! averaging never blends a normal across a silhouette. The occlusion and denoise
//! passes are fullscreen `R16F`, and the composite darkens only the AO-eligible ambient
//! attachment by the result — an additive correction over the radiance, so direct and
//! emissive light are never darkened.
//!
//! The pass sequencing lives here; the pieces it sequences are beside it:
//! [`super::targets`] owns the attachments, [`super::gtao`] the occlusion
//! passes, [`super::draw`] the draw verbs, [`super::uv`] the UV viewport, and
//! [`super::uniforms`] the per-frame uniform blocks.

use bytemuck::Zeroable;

use crate::geometry::deform::NO_DEFORM;
use crate::geometry::uv_grid_lines;
use crate::ibl::IblMaps;
use crate::material::{MaterialKey, MaterialState, MaterialTable, effective_materials};
use crate::rhi::{
    Bindings, Cull, DEPTH_MIP_COLORS, Depth, DepthBias, Frame, GBUFFER_COLORS, GpuError, GpuResult,
    OCCLUSION_COLORS, Pipeline, PipelineDesc, Sampler, StorageBuffer, Texture, Topology, Zone,
    shader,
};
use crate::shaders::generated;
use crate::{EnvironmentSettings, GhostStyle, OrbitCamera, SceneFrame, ShadingMode};

use super::checker::CheckerGpu;
use super::gpu_types::{InfluenceEntry, MorphEntry, PaletteEntry, SceneUniforms};
use super::line_views::note_refusal;
use super::opt::ghost_tint;
use super::pipelines::{
    LinePipelineSet, SCENE_VERTEX_LAYOUT, ScenePipelineSet, build_line_pipelines,
    build_scene_pipelines,
};
use super::slot::{ModelSlot, SlotId};
use super::targets::{BackbufferRect, TargetSet, TargetSetId};
use super::uniforms::{LineWidths, flat_display, post_uniforms, scene_uniforms};
use super::vertex::SceneVertices;

/// Vertices in a fullscreen triangle — the skybox and the composite, both of which
/// build their corners from `gl_VertexIndex`.
pub(super) const FULLSCREEN_VERTICES: usize = 3;

/// One-element stand-ins for the four deform tables and the lanes that index them.
///
/// `vs_main` declares all five storage buffers, and sokol validates that a draw binds
/// every view its shader declared — so a static model, or a skinned one whose morph
/// table is empty, still has to bind *something*. These are that something, all zeroes
/// and never read: the uniform's deform flag is off, or no vertex is flagged as moving,
/// or its lane has an empty run.
pub(super) struct DeformDummies {
    pub(super) influences: StorageBuffer<InfluenceEntry>,
    pub(super) palette: StorageBuffer<PaletteEntry>,
    pub(super) morph: StorageBuffer<MorphEntry>,
    pub(super) weights: StorageBuffer<f32>,
    pub(super) lanes: StorageBuffer<[u32; 4]>,
}

impl DeformDummies {
    pub(super) fn new() -> GpuResult<Self> {
        Ok(Self {
            influences: StorageBuffer::immutable(
                &[InfluenceEntry::zeroed()],
                c"deform influences (dummy)",
            )?,
            palette: StorageBuffer::immutable(
                &[PaletteEntry::zeroed()],
                c"deform palette (dummy)",
            )?,
            morph: StorageBuffer::immutable(&[MorphEntry::zeroed()], c"morph deltas (dummy)")?,
            weights: StorageBuffer::immutable(&[0.0f32], c"morph weights (dummy)")?,
            lanes: StorageBuffer::immutable(&[NO_DEFORM], c"deform lanes (dummy)")?,
        })
    }

    pub(super) fn bind(&self, bindings: &mut Bindings) {
        bindings.storage(generated::VIEW_DEFORM_INFLUENCES, &self.influences);
        bindings.storage(generated::VIEW_DEFORM_PALETTE, &self.palette);
        bindings.storage(generated::VIEW_MORPH_DELTAS, &self.morph);
        bindings.storage(generated::VIEW_MORPH_WEIGHTS, &self.weights);
        bindings.storage(generated::VIEW_DEFORM_LANES, &self.lanes);
    }
}

/// The scene GPU resources, built once (lazily) on the first render. The offscreen
/// targets are recreated on resize; the mesh buffers when the model changes; the IBL
/// maps when the environment changes.
pub(crate) struct SceneGpu {
    /// Every pipeline that draws into the multisampled scene pass, held as the one
    /// set [`build_scene_pipelines`] returns.
    pub(super) scene: ScenePipelineSet,
    /// Every pipeline that draws into the single-sample line pass. Built once:
    /// unlike [`Self::scene`], nothing in it depends on the AA level.
    pub(super) lines: LinePipelineSet,
    /// The composite, drawn into the frame's swapchain pass as a deferred job.
    pub(super) composite: Pipeline,
    /// Mesh-only single-sample view-normal/Z G-buffer pass, back-face culled like
    /// [`ScenePipelineSet::mesh`], and its unculled twin for the Backface Rendering
    /// option. It must cull as the shaded mesh does: a face the scene pass culled
    /// is not on screen, and written here it would replace the surface that is.
    pub(super) gtao_gbuffer_pipeline: Pipeline,
    pub(super) gtao_gbuffer_double_sided: Pipeline,
    /// One level of the depth prefilter chain, fullscreen.
    pub(super) gtao_depth_mip_pipeline: Pipeline,
    /// Horizon-based occlusion, fullscreen.
    pub(super) gtao_pipeline: Pipeline,
    /// 5×5 edge-aware denoise, fullscreen, run once to three times.
    pub(super) gtao_denoise_pipeline: Pipeline,
    /// Linear clamp — the composite's input sampler and the IBL sampler.
    pub(super) sampler: Sampler,
    /// Point-clamp sampler for the GTAO passes, so view normals and depths are never
    /// blended across geometry edges.
    pub(super) gtao_sampler: Sampler,
    /// The UV-checker material's texture, loaded only while that material is on.
    /// It is sampled through the material table's anisotropic sampler.
    pub(super) checker: CheckerGpu,
    /// The image-based-lighting maps, reloaded on environment change.
    pub(super) ibl: IblMaps,
    /// The editable per-material table.
    pub(super) materials: MaterialTable,
    /// Stand-ins for the deform tables a model doesn't have.
    pub(super) dummies: DeformDummies,
    /// The static 0..1 UV reference grid (built once; model-independent).
    pub(super) uv_grid: SceneVertices,
    /// The image the UV viewport lays its islands over, uploaded while it is on
    /// screen and dropped with the other UV views (invariant 3).
    pub(super) uv_texture: Option<super::uv::UvTextureGpu>,
    /// The UV viewport's checkerboard background, while it is the one picked.
    pub(super) uv_checker: Option<super::uv::UvCheckerGpu>,
    /// Everything one view renders through: made by the first frame, at the size it
    /// renders at, and `None` again only while the device refuses to make one
    /// ([`TargetSet::sync`]).
    pub(super) targets: Option<TargetSet>,
    /// A second set for the Opt split's right-hand view, at the same half-width size
    /// as the first — so the two together cost what one full-width set would.
    ///
    /// It exists because the composite is a *deferred* job (`docs/ARCHITECTURE.md`,
    /// Platform decisions: one swapchain pass): both halves' passes have run by the
    /// time either composite does, so a shared set would show the second view's
    /// contents in both. `None` outside the split (invariant 3).
    pub(super) split_targets: Option<TargetSet>,
    /// The MSAA level the pipelines are built for.
    pub(super) sample_count: u32,
    /// The last *requested* AA level, before capability clamping — cached so the
    /// (cheap, but per-frame) adapter query only runs when the request changes.
    pub(super) requested_sample_count: u32,
    /// Everything cached for the model currently being drawn.
    pub(super) active: ModelSlot,
    /// The *other* model's cache, held so the Opt workspace can show two meshes
    /// without rebuilding either one every frame. See [`SceneGpu::activate`].
    pub(super) idle: ModelSlot,
    /// Which model `active` currently holds.
    pub(super) active_slot: SlotId,
    /// The overdraw views' pipelines, while one is on (invariant 3). Their count
    /// targets are the target sets' and their index lists the slots'.
    pub(super) overdraw: Option<super::overdraw::OverdrawGpu>,
    /// The first thing the device refused in this frame ([`Self::take_refusal`]).
    pub(super) refused: Option<GpuError>,
}

impl std::fmt::Debug for SceneGpu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SceneGpu").finish_non_exhaustive()
    }
}

impl SceneGpu {
    /// Build the scene GPU resources for `sample_count` MSAA. Called once, on the
    /// first 3D frame, at the live AA level — so the first frame needs no rebuild.
    pub(crate) fn new(sample_count: u32) -> GpuResult<Self> {
        let sample_count = sample_count.max(1);
        let composite_shader = shader::make(
            generated::post_shader_desc,
            shader::bytecode!("post"),
            c"composite",
        )?;
        // The G-buffer shares `vs_main` with the mesh, so it takes the same vertex
        // layout and indexed draws; it culls exactly as the shaded mesh does (see the
        // field) and writes its own depth.
        let gtao_gbuffer = |cull: Cull, label: &'static std::ffi::CStr| {
            Pipeline::new(&PipelineDesc {
                attributes: &SCENE_VERTEX_LAYOUT,
                indexed: true,
                topology: Topology::Triangles,
                cull,
                depth: Depth::WRITE,
                depth_bias: DepthBias::default(),
                depth_format: Some(crate::rhi::SCENE_DEPTH_FORMAT),
                ..PipelineDesc::offscreen(
                    shader::make(
                        generated::gtao_gbuffer_shader_desc,
                        shader::bytecode!("gtao_gbuffer"),
                        label,
                    )?,
                    GBUFFER_COLORS,
                    label,
                )
            })
        };
        let gtao_gbuffer_pipeline = gtao_gbuffer(Cull::Back, c"gtao gbuffer")?;
        let gtao_gbuffer_double_sided = gtao_gbuffer(Cull::None, c"gtao gbuffer double-sided")?;
        let gtao_pipeline = Pipeline::new(&PipelineDesc::offscreen(
            shader::make(
                generated::gtao_shader_desc,
                shader::bytecode!("gtao"),
                c"gtao",
            )?,
            OCCLUSION_COLORS,
            c"gtao",
        ))?;
        let gtao_denoise_pipeline = Pipeline::new(&PipelineDesc::offscreen(
            shader::make(
                generated::gtao_denoise_shader_desc,
                shader::bytecode!("gtao_denoise"),
                c"gtao denoise",
            )?,
            OCCLUSION_COLORS,
            c"gtao denoise",
        ))?;
        let gtao_depth_mip_pipeline = Pipeline::new(&PipelineDesc::offscreen(
            shader::make(
                generated::gtao_depth_mip_shader_desc,
                shader::bytecode!("gtao_depth_mip"),
                c"gtao depth mip",
            )?,
            DEPTH_MIP_COLORS,
            c"gtao depth mip",
        ))?;

        Ok(Self {
            scene: build_scene_pipelines(sample_count)?,
            lines: build_line_pipelines()?,
            composite: Pipeline::new(&PipelineDesc::swapchain(composite_shader, c"composite"))?,
            gtao_gbuffer_pipeline,
            gtao_gbuffer_double_sided,
            gtao_depth_mip_pipeline,
            gtao_pipeline,
            gtao_denoise_pipeline,
            sampler: Sampler::linear_clamp()?,
            gtao_sampler: Sampler::point_clamp()?,
            checker: CheckerGpu::new()?,
            ibl: IblMaps::from_baked(EnvironmentSettings::default().map)?,
            materials: MaterialTable::new()?,
            dummies: DeformDummies::new()?,
            // Pullable: `vs_line` reads each line's ends through a storage view.
            uv_grid: SceneVertices::new(&uv_grid_lines(), &[], c"uv grid")?,
            uv_texture: None,
            uv_checker: None,
            targets: None,
            split_targets: None,
            sample_count,
            requested_sample_count: sample_count,
            active: ModelSlot::new(),
            idle: ModelSlot::new(),
            active_slot: SlotId::Source,
            overdraw: None,
            refused: None,
        })
    }

    /// Render the scene: skybox + mesh (per-material PBR/IBL) + grid + overlays into
    /// the offscreen HDR MRT, then queue the composite (tone map + sRGB, over the
    /// viewport background) into the frame's swapchain pass.
    pub(crate) fn render(
        &mut self,
        frame: &mut Frame<'_>,
        scene: &SceneFrame<'_>,
        material_states: &[MaterialState],
        material_revision: u64,
        camera: OrbitCamera,
    ) -> GpuResult<()> {
        // Nothing is converging until this frame says so (`idle_ao_history`).
        self.idle_ao_history();
        // Every workspace but Opt draws the source model, and Opt may have left the
        // processed slot active. Without this the source mesh would be synced *into*
        // the processed slot — rebuilding both, and discarding the processed cache on
        // every switch between workspaces.
        self.activate(SlotId::Source);
        // One view, so what only the Opt comparison draws with goes (invariant 3),
        // and no UV layout beside it.
        self.release_opt_views();
        self.release_uv_views();

        let size = frame.size();
        self.sync_frame(frame, scene, material_states, material_revision, size)?;
        self.sync_ao_history(TargetSetId::Primary, camera, scene);
        self.record_view(
            frame,
            scene,
            camera,
            self.target_set(TargetSetId::Primary)?,
            BackbufferRect::full(size),
        )
    }

    /// Draw the active slot's model into `dest`: the scene pass, then the composite.
    /// Assumes [`Self::sync_frame`] has already run for this model.
    pub(super) fn record_view(
        &self,
        frame: &mut Frame<'_>,
        scene: &SceneFrame<'_>,
        camera: OrbitCamera,
        targets: &TargetSet,
        dest: BackbufferRect,
    ) -> GpuResult<()> {
        self.record_view_with_ghost(frame, scene, camera, targets, dest, None)
    }

    /// [`Self::record_view`], optionally drawing the *idle* slot's mesh as a ghost
    /// inside the same scene pass — the Opt workspace's overlay comparison.
    pub(super) fn record_view_with_ghost(
        &self,
        frame: &mut Frame<'_>,
        scene: &SceneFrame<'_>,
        camera: OrbitCamera,
        targets: &TargetSet,
        dest: BackbufferRect,
        ghost: Option<(GhostStyle, [f32; 3])>,
    ) -> GpuResult<()> {
        let uniforms = scene_uniforms(
            camera,
            scene.look.projection,
            scene.look.environment,
            scene.selection,
            scene.look.debug,
            self.active.deform_enabled(),
        );
        if self.record_overdraw(frame, scene, targets, &uniforms, dest) {
            return Ok(());
        }
        let lines = LineWidths::new(scene, camera, targets.color.size());
        let gtao_active = self.gtao_active(scene);
        self.record_scene_pass(
            frame,
            scene,
            targets,
            &uniforms,
            &lines,
            ghost.map(|(style, tint)| {
                // The ghost's own uniform: the same camera and projection, with the flat
                // fill colour swapped in. Under sokol nothing has to be *restored*
                // afterwards — uniforms are applied per draw, so the next draw's own call
                // is the restore.
                //
                // The ghost is the idle slot's mesh in its bind pose: the Opt workspace
                // compares static geometry, so neither mesh deforms there.
                let mut ghost_uniforms = scene_uniforms(
                    camera,
                    scene.look.projection,
                    scene.look.environment,
                    scene.selection,
                    scene.look.debug,
                    false,
                );
                ghost_uniforms.selection_color = ghost_tint(style, tint);
                (style, ghost_uniforms)
            }),
        );
        // The occlusion hands back the target it landed in, rather than the composite
        // going looking for it: which of the denoise ping-pongs holds the result
        // depends on the pass count, and on a converged frame on the pass count of the
        // run that last actually happened.
        let ao = gtao_active.then(|| self.record_gtao(frame, camera, scene, targets, &uniforms));
        self.queue_composite(
            frame,
            &post_uniforms(
                scene.look.background,
                scene.look.transparent_background,
                gtao_active,
                scene.look.tonemap,
                flat_display(scene),
            ),
            targets,
            ao,
            dest,
        );
        Ok(())
    }

    /// Make `slot` the active one. A no-op when it already is; otherwise a single
    /// `mem::swap`, which is why alternating between two models within a frame costs
    /// nothing.
    pub(super) fn activate(&mut self, slot: SlotId) {
        if self.active_slot == slot {
            return;
        }
        std::mem::swap(&mut self.active, &mut self.idle);
        self.active_slot = slot;
    }

    /// Drop what only the Opt comparison draws with (invariant 3): the split's
    /// second target set (a full MSAA HDR set with its G-buffer and AO chain), both
    /// slots' ghost wireframes, and everything derived from the processed mesh.
    /// The processed mesh itself stays uploaded, so returning to Opt redraws it
    /// without a rebuild.
    ///
    /// Called by every single-view path that is not Opt - the 3D scene, the UV
    /// viewport and the Tex viewport - since leaving the workspace is not an event
    /// the renderer sees, only a frame that draws something else. The Aud split
    /// draws through the second target set itself, so it takes only the
    /// mesh-derived half ([`Self::release_opt_derived`]).
    pub(crate) fn release_opt_views(&mut self) {
        self.release_split_targets();
        self.release_opt_derived();
    }

    /// [`Self::release_opt_views`] without the split's target set: both slots' ghost
    /// wireframes and everything derived from the processed mesh.
    pub(super) fn release_opt_derived(&mut self) {
        self.release_ghost_wireframes();
        match self.active_slot {
            SlotId::Processed => self.active.release_derived(),
            SlotId::Source => self.idle.release_derived(),
        }
    }

    /// Drop what only a 3D frame draws (invariant 3), for a frame that shows the model
    /// flat (the UV viewport) or not at all (the Tex viewport): the Opt comparison's
    /// resources, everything derived from the source mesh but its UV layout, the
    /// overdraw view and the UV checker. No ambient occlusion runs there either, so
    /// nothing is converging ([`Self::idle_ao_history`]).
    ///
    /// The mesh and its textures stay uploaded, so returning to 3D costs no rebuild,
    /// for as long as they are the model's: one loaded in these viewports is uploaded
    /// by the next 3D frame, and the last one is not held until that comes.
    pub(crate) fn release_scene_views(&mut self, model_revision: u64) {
        self.idle_ao_history();
        self.release_opt_views();
        self.release_overdraw();
        self.release_checker();
        self.release_outdated_source(model_revision);
        self.source_slot().release_scene_views();
    }

    /// Drop the source mesh and its textures if they are another model's than
    /// `model_revision`.
    pub(super) fn release_outdated_source(&mut self, model_revision: u64) {
        if self.source_slot().release_unless(model_revision) {
            self.materials.release_unheld();
        }
    }

    fn source_slot(&mut self) -> &mut ModelSlot {
        match self.active_slot {
            SlotId::Source => &mut self.active,
            SlotId::Processed => &mut self.idle,
        }
    }

    /// See [`crate::Renderer::take_refused_textures`].
    pub(crate) fn take_refused_textures(&mut self) -> Vec<std::path::PathBuf> {
        self.materials.take_refused()
    }

    /// Drop the processed model's cached buffers (invariant 3), whichever slot
    /// currently holds them.
    pub(crate) fn release_processed(&mut self) {
        if self.active_slot == SlotId::Processed {
            self.active.release();
        } else {
            self.idle.release();
        }
    }

    /// Reconcile every GPU resource with this frame's inputs: the offscreen targets,
    /// the Unique-mode part key, the mesh buffers + effective material table, the
    /// pose, the derived line views, the selection / visibility draw lists, the IBL
    /// maps and the UV checker.
    ///
    /// Only what no view can do without fails it. The rest is drawn without where the
    /// device refuses it, and handed back at the end of the frame
    /// ([`Self::take_refusal`]).
    pub(super) fn sync_frame(
        &mut self,
        frame: &Frame<'_>,
        scene: &SceneFrame<'_>,
        material_states: &[MaterialState],
        material_revision: u64,
        target_size: (u32, u32),
    ) -> GpuResult<()> {
        self.sync_targets(
            frame,
            target_size,
            scene.look.anti_aliasing.effective_sample_count(),
        )?;

        // The Unique-mode part key, then the mesh + the effective material table
        // (both depend on the active material mode's grouping).
        self.sync_unique_parts(
            scene.model,
            scene.model_revision,
            scene.look.debug.material_mode,
        );
        let mesh = self.sync_mesh(
            scene.model,
            scene.model_revision,
            scene.look.debug.uv_channel,
            scene.look.debug.material_mode,
            scene.pose.is_some(),
        );
        self.go_without(mesh);
        let material_key = MaterialKey::new(
            material_revision,
            scene.look.debug.material_mode,
            self.active.unique_part_count,
        );
        if !self.materials.is_current(material_key) {
            let effective = effective_materials(
                scene.look.debug.material_mode,
                material_states,
                self.active.unique_part_count,
            );
            self.materials.sync(&effective, material_key);
        }

        // The pose (palette + shape weights) the vertex shader deforms with, uploaded
        // only when its revision moves; then build-on-demand / free-on-off for the
        // derived overlays (invariant 3).
        self.sync_pose(scene.pose, scene.pose_revision)?;
        self.sync_line_views(
            scene.model,
            scene.model_revision,
            scene.look.debug,
            scene.selection.selection,
            scene.hidden_meshes,
            scene.selected_nodes,
            scene.scene_bounds,
        );
        self.sync_skeleton(
            scene.model,
            scene.model_revision,
            scene.look.debug,
            scene.selected_bones,
            scene.hover_bone,
            scene.trajectories.as_ref(),
        );
        self.sync_trajectories(scene.model, scene.trajectories.as_ref());
        self.sync_skin_weights(
            scene.model,
            scene.model_revision,
            scene.look.debug,
            scene.selected_bones,
        );
        self.sync_heat_map(scene.model, scene.model_revision, scene.look.debug);
        self.sync_indexed_colors(
            scene.model,
            scene.model_revision,
            scene.look.debug,
            &scene.look.palette,
        );
        self.sync_overdraw(scene)?;
        self.sync_audit_overlay(scene.model, scene.audit.as_ref());
        self.sync_wire_meshes(
            scene.model,
            scene.wire_meshes,
            scene.look.debug.wire_mesh_color,
        );
        self.sync_selection(
            scene.model,
            scene.model_revision,
            scene.selection,
            scene.selected_nodes,
            scene.hidden_meshes,
            scene.look.debug.material_mode,
        );
        self.sync_hover(
            scene.model,
            scene.model_revision,
            scene.hover,
            scene.hidden_meshes,
            scene.look.debug.material_mode,
        );
        self.sync_visibility(
            scene.model,
            scene.model_revision,
            scene.hidden_meshes,
            scene.look.debug.material_mode,
        );

        // Reload the IBL maps when the chosen environment changes (a pure upload),
        // and load or drop the UV checker with its material (invariant 3).
        let environment = scene.look.environment.map;
        if self.ibl.environment != environment {
            match IblMaps::from_baked(environment) {
                Ok(maps) => self.ibl = maps,
                Err(error) => {
                    // Lit by the last one's maps, which stand for this one until
                    // another is picked: these are not asked for again.
                    self.ibl.environment = environment;
                    note_refusal(&mut self.refused, error);
                }
            }
        }
        let checker = self.checker.sync(&scene.look.debug);
        self.go_without(checker);
        Ok(())
    }

    /// Draw the frame without what `built` could not make ([`super::line_views::rebuild`]).
    pub(super) fn go_without(&mut self, built: GpuResult<()>) {
        if let Err(error) = built {
            note_refusal(&mut self.refused, error);
        }
    }

    /// The first thing the device refused in the frame just drawn, which was drawn
    /// without it. Each is said once: nothing refused is tried again until what it is
    /// made from changes.
    pub(crate) fn take_refusal(&mut self) -> GpuResult<()> {
        self.refused.take().map_or(Ok(()), Err)
    }

    /// The offscreen 2-MRT scene pass — skybox, the mesh draw list, the hover and
    /// selection fills, the x-ray ghost — and then the line views over it.
    ///
    /// The lines antialias their own edges, so they gain nothing from MSAA and pay a
    /// blend per sample for every pixel they cover, which a dense wireframe makes a
    /// great many. At 2×+ they therefore go in a pass of their own after this one has
    /// resolved ([`Self::record_line_pass`]); at 1× this pass is single-sample anyway
    /// and they are simply drawn last in it. Either way they come after every fill,
    /// so the two paths look the same.
    pub(super) fn record_scene_pass(
        &self,
        frame: &mut Frame<'_>,
        scene: &SceneFrame<'_>,
        targets: &TargetSet,
        uniforms: &SceneUniforms,
        lines: &LineWidths,
        ghost: Option<(GhostStyle, SceneUniforms)>,
    ) {
        // Clear the scene colour + ambient to zero radiance *and* zero alpha: the
        // alpha is the composite's coverage mask, so the cleared background reads as
        // "no geometry" and the post pass paints the chosen viewport background there
        // (in display space, after tone mapping).
        frame.zone_begin(targets.zone(Zone::Scene));
        frame.begin_offscreen_pass(
            &[&targets.color, &targets.ambient],
            Some(&targets.depth),
            [0.0; 4],
            c"scene",
        );

        let checker = self.checker.texture();

        // Back to front: the skybox behind everything, the mesh, the hover and
        // selection fills over it, then the ghost.
        if scene.look.environment.draws_skybox() {
            self.draw_skybox(frame, uniforms);
        }
        self.draw_mesh_list(frame, scene, checker, uniforms);
        self.draw_highlights(frame, scene, uniforms);
        let wireframe_ghost = match &ghost {
            Some((GhostStyle::Xray, ghost_uniforms)) => {
                self.draw_xray_ghost(frame, ghost_uniforms);
                None
            }
            Some((GhostStyle::Wireframe, ghost_uniforms)) => Some(ghost_uniforms),
            None => None,
        };

        let views = LineViews {
            scene,
            checker,
            uniforms,
            lines,
            wireframe_ghost,
        };
        if targets.color.sample_count() > 1 {
            frame.end_pass();
            if self.has_line_views(&views) {
                self.record_line_pass(frame, targets, &views);
            }
        } else {
            self.draw_line_views(frame, &views);
            frame.end_pass();
        }
        frame.zone_end(targets.zone(Zone::Scene));
    }

    /// The single-sample pass the lines draw in when the scene pass was
    /// multisampled: over the scene's *resolved* colour and ambient, against a
    /// depth-only redraw of the mesh in the scratch depth — the multisampled depth
    /// cannot be read, and a line has to be hidden behind the surface just as it was.
    ///
    /// The one thing given up is the occlusion's antialiasing: where a line passes
    /// behind the mesh's silhouette it is now cut on whole pixels rather than on
    /// samples. A line's *own* edges are unaffected — the shader smooths those.
    fn record_line_pass(&self, frame: &mut Frame<'_>, targets: &TargetSet, views: &LineViews<'_>) {
        frame.begin_resolved_pass(
            &[&targets.color, &targets.ambient],
            &targets.scratch_depth,
            c"lines",
        );
        self.draw_depth_prepass(frame, views.scene, views.uniforms);
        self.draw_line_views(frame, views);
        frame.end_pass();
    }

    /// Whether this frame draws any line at all — so that a view with the grid off
    /// and nothing else switched on does not pay for a line pass with nothing in it.
    fn has_line_views(&self, views: &LineViews<'_>) -> bool {
        let debug = views.scene.look.debug;
        let derived = &self.active.views;
        (debug.show_grid)
            || (wireframe_on(views.scene) && derived.wireframe_edges.is_some())
            || derived.bounding_box_buf.is_some()
            || derived.face_normal_buf.is_some()
            || derived.vertex_normal_buf.is_some()
            || derived.uv_seam_buf.is_some()
            || derived.pivot_buf.is_some()
            || derived.skeleton_fill_buf.is_some()
            || derived.skeleton_line_buf.is_some()
            || derived.trajectory_line_buf.is_some()
            || derived.trajectory_marker_buf.is_some()
            || (views.wireframe_ghost.is_some() && self.idle.ghost_wireframe_edges.is_some())
            || derived.audit_edges.is_some()
            || derived.audit_dots.is_some()
            || derived.wire_mesh_edges.is_some()
    }

    /// The skybox, behind all geometry.
    fn draw_skybox(&self, frame: &mut Frame<'_>, uniforms: &SceneUniforms) {
        // Skybox background first, behind all geometry, when shown. It declares only
        // the environment cube and the IBL sampler, so that is all it binds.
        let mut bindings = Bindings::new();
        self.ibl.bind_env(&mut bindings);
        bindings.sampler(generated::SMP_IBL_SAMPLER, &self.sampler);
        frame.apply_pipeline(&self.scene.skybox);
        frame.apply_bindings(&bindings);
        // `vs_skybox` builds its ray from the fragment block alone, so the vertex
        // block is not declared here and applying it would fail validation.
        frame.apply_uniforms(generated::UB_SCENE_FS, uniforms);
        frame.draw(0, FULLSCREEN_VERTICES);
    }

    /// The mesh itself, one draw per material range, from whichever index list
    /// is in effect ([`Self::mesh_draw_list`]).
    fn draw_mesh_list(
        &self,
        frame: &mut Frame<'_>,
        scene: &SceneFrame<'_>,
        checker: &Texture,
        uniforms: &SceneUniforms,
    ) {
        let debug = scene.look.debug;
        let (Some(mesh), Some((index_buffer, ranges))) =
            (&self.active.mesh, self.mesh_draw_list(scene))
        else {
            return;
        };
        let pipeline = if debug.render_backfaces {
            &self.scene.mesh_double_sided
        } else {
            &self.scene.mesh
        };
        // The skin-weight heat map is a drop-in replacement for the mesh's vertex
        // buffer: same length, same order, so the index buffer, the per-material
        // ranges and the solo / visibility lists all stay valid. It keeps the real
        // normals (the shader Lambert-shades it) and is selected by
        // `projection_params.w`, so the material bound per range is simply ignored.
        let replaced = self.active.views.weights_buf.as_ref();
        frame.apply_pipeline(pipeline);
        frame.apply_uniforms(generated::UB_SCENE_VS, uniforms);
        frame.apply_uniforms(generated::UB_SCENE_FS, uniforms);
        for range in ranges {
            let material = self.materials.entry(range.material);
            let mut bindings = self.mesh_bindings(checker, material);
            match replaced {
                Some(vertices) => mesh.vertices.bind_replaced(&mut bindings, vertices),
                None => mesh.vertices.bind(&mut bindings),
            }
            bindings.mesh_indices(index_buffer);
            frame.apply_bindings(&bindings);
            frame.apply_uniforms(generated::UB_MATERIAL, material.uniform());
            frame.draw(range.first_index as usize, range.index_count as usize);
        }
    }

    /// The grid, the wireframe and every derived line view, then the skeleton and
    /// the always-on-top markers, then the Opt overlay's wireframe ghost — all
    /// through the single-sample line pipelines, into whichever pass the caller has
    /// open (see [`Self::record_scene_pass`]).
    fn draw_line_views(&self, frame: &mut Frame<'_>, views: &LineViews<'_>) {
        let &LineViews {
            scene,
            checker,
            uniforms,
            lines,
            wireframe_ghost,
        } = views;
        let debug = scene.look.debug;
        // The floor grid, then the derived line overlays (wireframe / bounding box /
        // face+vertex normals / UV seams) on top of the mesh. All are depth-tested
        // (Reversed-Z `GreaterEqual`, no depth write — the mesh pushed its surface back
        // so coplanar edges win). Each buffer is `None` while its view is off. Seams go
        // last: they sit exactly on wireframe edges, and with equal depth and no depth
        // write the later draw is the one that shows.
        if debug.show_grid {
            frame.apply_pipeline(&self.lines.grid);
            frame.apply_uniforms(generated::UB_SCENE_FS, uniforms);
            frame.apply_uniforms(generated::UB_GRID_PARAMS, &lines.grid);
            frame.draw(0, FULLSCREEN_VERTICES);
        }
        // The wireframe sits between the grid and the rest: it is the one line view
        // drawn over the mesh vertex buffer, on its own pipeline, at its own width.
        if wireframe_on(scene) {
            self.draw_wireframe(frame, uniforms, &lines.wireframe, debug.wireframe_color);
        }
        let line_views = [
            &self.active.views.bounding_box_buf,
            &self.active.views.face_normal_buf,
            &self.active.views.vertex_normal_buf,
            &self.active.views.uv_seam_buf,
        ];
        self.draw_lines(
            frame,
            &self.lines.line,
            line_views.into_iter().flatten(),
            uniforms,
            &lines.overlay,
        );

        // The animation curves and their frame dots, always on top like the
        // skeleton they colour, and under it: a path runs through every joint it
        // follows, and the bone drawn over it is what says which joint that is.
        let views = &self.active.views;
        self.draw_lines(
            frame,
            &self.lines.line_overlay,
            views.trajectory_line_buf.iter(),
            uniforms,
            &lines.trajectory,
        );
        self.draw_lines(
            frame,
            &self.lines.line_overlay,
            views.trajectory_dot_buf.iter(),
            uniforms,
            &lines.trajectory_dot,
        );

        // Skeleton fills go first, under their own outlines: translucent octahedra,
        // with the per-bone selection tint already baked into the buffer.
        if let Some(fill) = &self.active.views.skeleton_fill_buf {
            let mut bindings = self.mesh_bindings(checker, self.materials.fallback());
            fill.bind(&mut bindings);
            frame.apply_pipeline(&self.lines.fill_overlay);
            frame.apply_bindings(&bindings);
            frame.apply_uniforms(generated::UB_SCENE_VS, uniforms);
            frame.apply_uniforms(generated::UB_SCENE_FS, uniforms);
            frame.apply_uniforms(generated::UB_MATERIAL, self.materials.fallback().uniform());
            frame.draw(0, fill.count());
        }
        // Pivot marker + the skeleton's outlines: the always-on-top line pipeline
        // (depth compare `Always`), so they read *through* the mesh instead of being
        // occluded inside it.
        let overlay_lines = [
            &self.active.views.pivot_buf,
            &self.active.views.skeleton_line_buf,
        ];
        self.draw_lines(
            frame,
            &self.lines.line_overlay,
            overlay_lines.into_iter().flatten(),
            uniforms,
            &lines.overlay,
        );
        // Each curve's current-frame marker, over the bones: it sits on a joint,
        // and under the outline it would be covered by exactly the bone it marks.
        self.draw_lines(
            frame,
            &self.lines.line_overlay,
            self.active.views.trajectory_marker_buf.iter(),
            uniforms,
            &lines.trajectory_marker,
        );

        // The Opt overlay's wireframe ghost, over everything, at the wireframe's width.
        if let Some(ghost_uniforms) = wireframe_ghost {
            self.draw_wireframe_ghost(frame, ghost_uniforms, &lines.wireframe);
        }

        // The wire-drawn meshes (collision meshes) at the wireframe's width: faint
        // and always on top, so one inside the model still shows, then solid where
        // it is in view.
        let views = &self.active.views;
        self.draw_lines(
            frame,
            &self.lines.line_overlay,
            views.wire_mesh_edges_hidden.iter(),
            uniforms,
            &lines.wireframe,
        );
        self.draw_lines(
            frame,
            &self.lines.line,
            views.wire_mesh_edges.iter(),
            uniforms,
            &lines.wireframe,
        );

        // The Aud workspace's offender edges and dots, last so nothing covers them:
        // first faint and always on top, so an offender inside or behind the model
        // still shows, then solid and depth-tested over it where it is in view.
        let views = &self.active.views;
        self.draw_lines(
            frame,
            &self.lines.line_overlay,
            views.audit_edges_hidden.iter(),
            uniforms,
            &lines.audit_edge,
        );
        self.draw_lines(
            frame,
            &self.lines.line,
            views.audit_edges.iter(),
            uniforms,
            &lines.audit_edge,
        );
        self.draw_lines(
            frame,
            &self.lines.line_overlay,
            views.audit_dots_hidden.iter(),
            uniforms,
            &lines.audit_dot,
        );
        self.draw_lines(
            frame,
            &self.lines.line,
            views.audit_dots.iter(),
            uniforms,
            &lines.audit_dot,
        );
    }

    /// The hover preview and the selection highlight, over the mesh.
    fn draw_highlights(
        &self,
        frame: &mut Frame<'_>,
        scene: &SceneFrame<'_>,
        uniforms: &SceneUniforms,
    ) {
        let debug = scene.look.debug;
        let selection = scene.selection;
        // Hover preview, then the selection highlight over it: two flat-colour
        // fills redrawing those triangles on top of the mesh, each through
        // `fs_selection` with its own tint in the uniform. Selection goes last so
        // it wins where the two meet.
        //
        // The highlight *persists* for as long as something is selected, so
        // unlike the flash it used to be this is not skipped once any animation
        // ends — only an alpha of zero skips it, which is the case where there
        // would be nothing to see.
        if let (Some(mesh), Some(index)) = (&self.active.mesh, &self.active.hover_index) {
            self.draw_highlight(frame, index, &mesh.vertices, uniforms, debug.hover_color);
        }
        if selection.selection.is_active()
            && uniforms.selection_color[3] > 0.0
            && let (Some(mesh), Some(index)) = (&self.active.mesh, &self.active.selection_index)
        {
            self.draw_highlight(
                frame,
                index,
                &mesh.vertices,
                uniforms,
                uniforms.selection_color,
            );
        }
        // The Aud workspace's offending faces, worst severity last so it wins
        // where two overlap.
        if let (Some(mesh), Some(audit)) = (&self.active.mesh, scene.audit.as_ref()) {
            for (severity, fill) in self.active.views.audit_fills.iter().enumerate() {
                if let Some(index) = fill {
                    self.draw_highlight(
                        frame,
                        index,
                        &mesh.vertices,
                        uniforms,
                        audit.colors[severity],
                    );
                }
            }
        }
    }
}

/// What drawing one view's lines needs, gathered once so the inline (1×) and
/// separate-pass (2×+) paths of [`SceneGpu::record_scene_pass`] are handed the same
/// thing.
pub(super) struct LineViews<'a> {
    pub(super) scene: &'a SceneFrame<'a>,
    pub(super) checker: &'a Texture,
    pub(super) uniforms: &'a SceneUniforms,
    pub(super) lines: &'a LineWidths,
    /// The Opt overlay's ghost uniforms (its tint in `selection_color`), when the
    /// ghost is drawn as a wireframe.
    pub(super) wireframe_ghost: Option<&'a SceneUniforms>,
}

/// Whether the model wireframe is drawn: the overlay toggle, or the Wireframe-only
/// shading mode, which draws the edges as the only geometry.
pub(super) fn wireframe_on(scene: &SceneFrame<'_>) -> bool {
    scene.look.debug.wireframe_overlay
        || matches!(scene.look.debug.shading_mode, ShadingMode::Wireframe)
}
