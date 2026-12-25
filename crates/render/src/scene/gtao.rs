//! The ambient-occlusion passes.
//!
//! Horizon-based occlusion over a *separate single-sample* view-normal/view-Z
//! G-buffer — its own mesh-only pass, not an MSAA attachment, because MSAA edge
//! averaging would corrupt the normals it reads. The composite applies the
//! result as a scalar darkening of the diffuse ambient only, so direct and
//! emissive light are never darkened.
//!
//! The frame's shape, in order:
//!
//! 1. **G-buffer** — the mesh again, writing the view normal + Z and (as a second
//!    attachment) the positive linear depth the chain below reduces.
//! 2. **Depth prefilter** — four passes, each halving the level above. A tap far
//!    from its pixel then reads a level that stands for the whole neighbourhood it
//!    represents, instead of one aliased texel of whatever thin thing was there.
//! 3. **Occlusion** — the horizon search, which also folds its result into the
//!    running mean (see [`super::ao_accum`]) so nothing needs a separate blend pass.
//! 4. **Denoise** — one to three edge-aware passes, ping-ponged.
//!
//! Every one of them is skipped on a frame whose result has converged: the image is
//! still in the target the last run left it in and nothing else writes there, so an
//! idle viewer showing ambient occlusion costs *less* than it did before this, not
//! more.

use crate::rhi::{Bindings, ColorTarget, Frame, Zone};
use crate::shaders::generated;
use crate::{GtaoSettings, OrbitCamera, SceneFrame, ShadingMode};

use super::gpu_types::SceneUniforms;

use super::ao_accum::{AoDrawn, AoKey, AoPlan};
use super::gpu::FULLSCREEN_VERTICES;
use super::gpu::SceneGpu;
use super::targets::{DEPTH_MIP_LEVELS, TargetSet, TargetSetId};
use super::uniforms::{
    build_gtao_mip_uniforms, build_gtao_uniforms, flat_display, gtao_view_radius,
};

impl SceneGpu {
    /// Whether GTAO should run for this frame: enabled, a shaded surface is drawn, and
    /// the view is neither one of the flat data-inspection ones nor an overdraw view.
    ///
    /// Only the ambient light of a shaded surface is darkened. Unlit shading writes none
    /// (`fs_main`), Wireframe shading draws the mesh as its edges alone, and with every
    /// part hidden there is no surface either, so nothing on screen would show the
    /// result.
    ///
    /// The overdraw views replace the whole view with a layer count
    /// ([`Self::record_overdraw`]), so nothing would draw the occlusion or read it.
    /// Leaving them out of this test did not run the passes either — the view returns
    /// before them — but it did let [`Self::sync_ao_history`] count each such frame as
    /// an accumulated sample, so the average "converged" on frames that wrote nothing:
    /// turning the view off showed the occlusion from before the camera last moved,
    /// and after a resize, targets nothing had ever written.
    pub(super) fn gtao_active(&self, scene: &SceneFrame<'_>) -> bool {
        scene.look.gtao.enabled
            && matches!(scene.look.debug.shading_mode, ShadingMode::Shaded)
            && self.mesh_draw_list(scene).is_some()
            && !flat_display(scene)
            && !scene.look.debug.overdraw.is_active()
    }

    /// Decide what this frame's occlusion should do — average another sample into the
    /// running mean, start it over, or nothing at all — and record it on the target
    /// set for [`Self::record_gtao`] to carry out.
    ///
    /// Split from the recording because this is the one part that *mutates*: it lives
    /// in the `sync_*` family with the rest of the per-frame reconciliation, which
    /// keeps every `record_*` taking `&self`.
    pub(super) fn sync_ao_history(
        &mut self,
        set: TargetSetId,
        camera: OrbitCamera,
        scene: &SceneFrame<'_>,
    ) {
        let active = self.gtao_active(scene);
        let slot = self.active_slot;
        let visibility_generation = self.active.visibility_generation;
        let cutout_revision = self.materials.cutout_revision();
        let Some(targets) = self.target_set_mut(set) else {
            return;
        };
        let drawn = AoDrawn {
            slot,
            visibility_generation,
            cutout_revision,
            size: targets.gtao_gbuffer.size(),
        };
        targets.ao_plan = targets
            .ao
            .advance(active.then(|| AoKey::new(camera, scene, drawn)));
    }

    /// The GTAO passes, in the order described at the top of this module. Hands back
    /// the target the composite should read — which is the last denoise output
    /// whether or not anything ran this frame.
    ///
    /// Nothing is unbound between passes: a sokol pass ends before the next begins,
    /// so the target a pass wrote is free to be sampled by the next one — which is
    /// what the old `unbind_ps_srvs` calls were guarding by hand.
    pub(super) fn record_gtao<'t>(
        &self,
        frame: &mut Frame<'_>,
        camera: OrbitCamera,
        scene: &SceneFrame<'_>,
        targets: &'t TargetSet,
        scene_uniforms: &SceneUniforms,
    ) -> &'t ColorTarget {
        let gtao = scene.look.gtao;
        let plan = targets.ao_plan;
        let output = targets.ao_output(gtao.quality);
        if !plan.run {
            // Converged: the result cannot improve, so the cheapest correct thing is
            // to leave every target exactly as it is.
            return output;
        }

        let uniforms = build_gtao_uniforms(
            camera,
            scene.look.projection,
            gtao,
            targets.gtao_raw_size(),
            plan,
        );

        self.record_gtao_gbuffer(frame, scene, targets, scene_uniforms);
        self.record_depth_mips(frame, targets, gtao_view_radius(camera, gtao));
        self.record_occlusion(frame, targets, &uniforms, plan);
        self.record_denoise(frame, targets, &uniforms, gtao);
        output
    }

    /// The mesh again, into the single-sample normal/Z target and the full-resolution
    /// level of the depth chain beside it, clearing both and its own depth.
    ///
    /// The surface it writes is the one the scene pass drew: the same culling, and
    /// the same alpha clip — which is why it draws one range per material, binding
    /// each range's material as the shaded mesh does. A leaf card drawn here as the
    /// quad under its cutout occluded the surface behind it as a solid sheet.
    fn record_gtao_gbuffer(
        &self,
        frame: &mut Frame<'_>,
        scene: &SceneFrame<'_>,
        targets: &TargetSet,
        scene_uniforms: &SceneUniforms,
    ) {
        frame.zone_begin(targets.zone(Zone::GtaoGbuffer));
        frame.begin_offscreen_pass(
            &[&targets.gtao_gbuffer, &targets.gtao_depth_mips[0]],
            Some(&targets.scratch_depth),
            [0.0; 4],
            c"gtao gbuffer",
        );
        if let Some(mesh) = &self.active.mesh {
            // Match the shaded mesh's visibility so a hidden mesh casts no AO; solo is
            // deliberately left out, so only the per-mesh hide filters the occlusion.
            // `None` while the filter is active means every mesh is hidden.
            let list = if self.active.visible_active {
                self.active
                    .visible_index
                    .as_ref()
                    .map(|index| (index, self.active.visible_ranges.as_slice()))
            } else {
                Some((&mesh.indices, mesh.ranges.as_slice()))
            };
            if let Some((index, ranges)) = list {
                let pipeline = if scene.look.debug.render_backfaces {
                    &self.gtao_gbuffer_double_sided
                } else {
                    &self.gtao_gbuffer_pipeline
                };
                frame.apply_pipeline(pipeline);
                frame.apply_uniforms(generated::UB_SCENE_VS, scene_uniforms);
                frame.apply_uniforms(generated::UB_SCENE_FS, scene_uniforms);
                self.draw_clipped_ranges(frame, &mesh.vertices, index, ranges);
            }
        }
        frame.end_pass();
        frame.zone_end(targets.zone(Zone::GtaoGbuffer));
    }

    /// Reduce the depth chain, one level per pass. Level 0 already holds the
    /// G-buffer pass's output, so this starts at 1.
    fn record_depth_mips(&self, frame: &mut Frame<'_>, targets: &TargetSet, radius: f32) {
        frame.zone_begin(targets.zone(Zone::GtaoDepthMips));
        for level in 1..DEPTH_MIP_LEVELS {
            let source = &targets.gtao_depth_mips[level - 1];
            let uniforms = build_gtao_mip_uniforms(source.size(), radius);
            frame.begin_offscreen_pass(
                &[&targets.gtao_depth_mips[level]],
                None,
                [0.0; 4],
                c"gtao depth mip",
            );
            let mut bindings = Bindings::new();
            bindings.target(generated::VIEW_DEPTH_SRC, source);
            bindings.sampler(generated::SMP_GTAO_SAMPLER, &self.gtao_sampler);
            frame.apply_pipeline(&self.gtao_depth_mip_pipeline);
            frame.apply_bindings(&bindings);
            frame.apply_uniforms(generated::UB_GTAO_MIP_PARAMS, &uniforms);
            frame.draw(0, FULLSCREEN_VERTICES);
            frame.end_pass();
        }
        frame.zone_end(targets.zone(Zone::GtaoDepthMips));
    }

    /// The horizon search over the G-buffer + depth chain, blended into the running
    /// mean as it is written.
    fn record_occlusion(
        &self,
        frame: &mut Frame<'_>,
        targets: &TargetSet,
        uniforms: &super::gpu_types::GtaoUniforms,
        plan: AoPlan,
    ) {
        frame.zone_begin(targets.zone(Zone::Gtao));
        frame.begin_offscreen_pass(&[&targets.ao_history[plan.write]], None, [0.0; 4], c"gtao");
        let mut bindings = Bindings::new();
        bindings.target(generated::VIEW_GBUFFER, &targets.gtao_gbuffer);
        bindings.target(generated::VIEW_DEPTH_MIP0, &targets.gtao_depth_mips[0]);
        bindings.target(generated::VIEW_DEPTH_MIP1, &targets.gtao_depth_mips[1]);
        bindings.target(generated::VIEW_DEPTH_MIP2, &targets.gtao_depth_mips[2]);
        bindings.target(generated::VIEW_DEPTH_MIP3, &targets.gtao_depth_mips[3]);
        bindings.target(generated::VIEW_DEPTH_MIP4, &targets.gtao_depth_mips[4]);
        // Bound even on a reset frame, when the shader will not read it: sokol
        // requires every view the program declares to be filled.
        bindings.target(generated::VIEW_AO_HISTORY, &targets.ao_history[plan.read]);
        bindings.sampler(generated::SMP_GTAO_SAMPLER, &self.gtao_sampler);
        frame.apply_pipeline(&self.gtao_pipeline);
        frame.apply_bindings(&bindings);
        frame.apply_uniforms(generated::UB_GTAO_PARAMS, uniforms);
        frame.draw(0, FULLSCREEN_VERTICES);
        frame.end_pass();
        frame.zone_end(targets.zone(Zone::Gtao));
    }

    /// The edge-aware denoise, one to three passes by quality, ping-ponging between
    /// the two denoise targets. The first reads the accumulated occlusion; each later
    /// one reads what the one before it wrote.
    fn record_denoise(
        &self,
        frame: &mut Frame<'_>,
        targets: &TargetSet,
        uniforms: &super::gpu_types::GtaoUniforms,
        gtao: GtaoSettings,
    ) {
        let passes = gtao.quality.denoise_passes().max(1) as usize;
        let plan = targets.ao_plan;
        frame.zone_begin(targets.zone(Zone::GtaoDenoise));
        for pass in 0..passes {
            let source = if pass == 0 {
                &targets.ao_history[plan.write]
            } else {
                &targets.ao_denoise[(pass - 1) % 2]
            };
            frame.begin_offscreen_pass(
                &[&targets.ao_denoise[pass % 2]],
                None,
                [0.0; 4],
                c"gtao denoise",
            );
            let mut bindings = Bindings::new();
            bindings.target(generated::VIEW_GBUFFER, &targets.gtao_gbuffer);
            bindings.target(generated::VIEW_AO_IN, source);
            bindings.sampler(generated::SMP_GTAO_SAMPLER, &self.gtao_sampler);
            frame.apply_pipeline(&self.gtao_denoise_pipeline);
            frame.apply_bindings(&bindings);
            frame.apply_uniforms(generated::UB_GTAO_PARAMS, uniforms);
            frame.draw(0, FULLSCREEN_VERTICES);
            frame.end_pass();
        }
        frame.zone_end(targets.zone(Zone::GtaoDenoise));
    }

    /// Whether any view's occlusion would still improve with another frame. The app
    /// turns this into one more paced redraw (invariant 6); it goes false on its own
    /// once the average has converged.
    pub(crate) fn ao_converging(&self) -> bool {
        [&self.targets, &self.split_targets]
            .into_iter()
            .flatten()
            .any(|set| set.ao.converging())
    }
}
