//! The offscreen attachments a frame draws into, and the backbuffer rect the
//! composite lands in.
//!
//! A [`TargetSet`] is the fourteen targets one view needs. The Opt split holds
//! *two* of them, each sized to half the viewport: the composite is a deferred
//! swapchain job, so both halves' passes have run before either composite does,
//! and one shared set would show the second view in both.

use std::ffi::CStr;

use crate::GtaoQuality;
use crate::rhi::{ColorTarget, DepthTarget, Format, Frame, GpuError, GpuResult, Zone};

use super::ao_accum::{AoAccumState, AoPlan};
use super::pipelines::build_scene_pipelines;

use super::gpu::SceneGpu;

/// A rectangle of the backbuffer for the composite to write into: the whole thing
/// for a single view, one half for each side of the Opt workspace's split.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BackbufferRect {
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl BackbufferRect {
    pub(crate) fn full(size: (u32, u32)) -> Self {
        Self {
            x: 0,
            y: 0,
            width: size.0,
            height: size.1,
        }
    }
}

/// Everything one view renders through: the 2-MRT scene attachments with their depth,
/// and GTAO's own single-sample targets.
///
/// They live together because they are always sized together and always belong to one
/// view. The Opt split holds two of these — at half width each, so the pair costs what
/// one full-width set would — because its composites are deferred and both halves'
/// results have to still be there when they run.
pub(super) struct TargetSet {
    /// Offscreen linear-HDR attachments: location 0 scene colour, location 1 ambient.
    pub(super) color: ColorTarget,
    pub(super) ambient: ColorTarget,
    pub(super) depth: DepthTarget,
    /// A **single-sample** depth buffer for the passes that cannot use [`Self::depth`]
    /// at 2×+ MSAA: the GTAO G-buffer pass and the line pass. Pure scratch — both
    /// clear it when they open and neither stores it — so the two share one rather
    /// than each holding a screen of depth. They never overlap: the line pass closes
    /// before the G-buffer pass opens.
    pub(super) scratch_depth: DepthTarget,
    /// GTAO's targets, all **single-sample**: the view-normal/Z G-buffer (HDR), the
    /// depth prefilter chain, and the two occlusion ping-pongs.
    pub(super) gtao_gbuffer: ColorTarget,
    /// The prefilter chain, level `k` at `max(1, size >> k)`. Level 0 is written by
    /// the G-buffer pass as its second attachment; the rest reduce the one above.
    ///
    /// Five separate images rather than one image's five mips, because sokol refuses
    /// to bind an image as a texture in the pass that attaches it — so a chain in one
    /// image could not be built a level at a time (`VALIDATE_ABND_TEXTURE_BINDING_
    /// VS_COLOR_ATTACHMENT`, silently black in a release build rather than an error).
    pub(super) gtao_depth_mips: [ColorTarget; DEPTH_MIP_LEVELS],
    /// The accumulated occlusion, ping-ponged: the occlusion pass reads the mean so
    /// far from one and writes the updated mean into the other.
    pub(super) ao_history: [ColorTarget; 2],
    /// The denoiser's ping-pong. The composite reads whichever one the last pass
    /// wrote ([`Self::ao_output`]).
    pub(super) ao_denoise: [ColorTarget; 2],
    /// How far this set's occlusion has converged, and what the next frame should do
    /// about it.
    pub(super) ao: AoAccumState,
    pub(super) ao_plan: AoPlan,
    /// The overdraw views' per-pixel count (`R16F`, single-sample), only while one
    /// is on (invariant 3; [`Self::sync_overdraw_count`]). One per set rather than
    /// one beside the count pipelines because the ramp that reads it is a deferred
    /// swapchain job: the Opt split counts both meshes before either ramp runs, so
    /// a shared count would show the second mesh's in both halves.
    pub(super) overdraw_count: Option<ColorTarget>,
    /// Which of the [`SceneGpu`]'s sets this is — what the GPU profiler files its
    /// passes under ([`Self::zone`]).
    pub(super) role: TargetSetId,
}

/// Levels in the GTAO depth prefilter chain, including the full-resolution level 0.
pub(super) const DEPTH_MIP_LEVELS: usize = 5;

impl TargetSet {
    fn new(width: u32, height: u32, sample_count: u32, role: TargetSetId) -> GpuResult<Self> {
        let (width, height) = (width.max(1), height.max(1));
        Ok(Self {
            color: ColorTarget::hdr(width, height, sample_count, c"scene colour")?,
            ambient: ColorTarget::hdr(width, height, sample_count, c"scene ambient")?,
            depth: DepthTarget::new(width, height, sample_count, c"scene depth")?,
            scratch_depth: DepthTarget::new(width, height, 1, c"scratch depth")?,
            gtao_gbuffer: ColorTarget::hdr(width, height, 1, c"gtao gbuffer")?,
            gtao_depth_mips: depth_mips(width, height)?,
            ao_history: occlusion_pair(width, height, c"gtao history")?,
            ao_denoise: occlusion_pair(width, height, c"gtao denoise")?,
            ao: AoAccumState::default(),
            ao_plan: AoPlan::default(),
            overdraw_count: None,
            role,
        })
    }

    /// The profiler zone a pass drawn into this set is timed under: the zone itself
    /// for the primary set, its right-view twin for the Opt split's second one — so
    /// a frame that draws the same passes into both does not time one over the other.
    pub(super) fn zone(&self, zone: Zone) -> Zone {
        match self.role {
            TargetSetId::Primary => zone,
            TargetSetId::Split => zone.in_split(),
        }
    }

    /// Mark this frame as one that runs no GTAO into this set (see
    /// [`AoAccumState::advance`]): its average holds its place, and it stops asking
    /// for frames.
    pub(super) fn idle_ao(&mut self) {
        self.ao_plan = self.ao.advance(None);
    }

    /// Build (or free) this set's overdraw count, at the set's own size.
    pub(super) fn sync_overdraw_count(&mut self, on: bool) -> GpuResult<()> {
        if !on {
            self.overdraw_count = None;
        } else if self.overdraw_count.is_none() {
            let (width, height) = self.color.size();
            self.overdraw_count = Some(overdraw_count(width, height)?);
        }
        Ok(())
    }

    /// Bring the set `slot` holds in line with the render size and the MSAA level, or
    /// make the first one. Steady-state frames allocate nothing.
    ///
    /// **The old targets go before the new ones are made.** A set is up to sixteen images,
    /// and a model may have left room for one set but not for two at once: made
    /// first, the new set is refused and a resize blanks the viewport for as long as
    /// the model is open.
    ///
    /// **All or nothing.** A creation that fails leaves `slot` empty, never holding a
    /// set of mixed sizes or sample counts - which would be drawn into as if it were
    /// whole - and an empty slot is what makes the next frame try again.
    fn sync(
        slot: &mut Option<Self>,
        size: (u32, u32),
        sample_count: u32,
        role: TargetSetId,
    ) -> GpuResult<()> {
        let size = (size.0.max(1), size.1.max(1));
        if slot
            .as_ref()
            .is_some_and(|set| set.color.size() == size && set.color.sample_count() == sample_count)
        {
            return Ok(());
        }
        // Everything is sized together, so another size is a whole new set - and a
        // new occlusion average, since the history it lived in goes with the old one.
        let same_size = slot.take().filter(|set| set.color.size() == size);
        *slot = Some(match same_size {
            Some(set) => set.with_sample_count(sample_count)?,
            None => Self::new(size.0, size.1, sample_count, role)?,
        });
        Ok(())
    }

    /// This set at another MSAA level. The scratch depth and GTAO's targets are
    /// single-sample by design, so only the three multisampled attachments are
    /// replaced and the occlusion average carries on.
    fn with_sample_count(self, sample_count: u32) -> GpuResult<Self> {
        let (width, height) = self.color.size();
        let Self {
            color,
            ambient,
            depth,
            scratch_depth,
            gtao_gbuffer,
            gtao_depth_mips,
            ao_history,
            ao_denoise,
            ao,
            ao_plan,
            overdraw_count,
            role,
        } = self;
        drop((color, ambient, depth));
        Ok(Self {
            color: ColorTarget::hdr(width, height, sample_count, c"scene colour")?,
            ambient: ColorTarget::hdr(width, height, sample_count, c"scene ambient")?,
            depth: DepthTarget::new(width, height, sample_count, c"scene depth")?,
            scratch_depth,
            gtao_gbuffer,
            gtao_depth_mips,
            ao_history,
            ao_denoise,
            ao,
            ao_plan,
            overdraw_count,
            role,
        })
    }

    /// The target the last denoise pass wrote, which is what the composite reads.
    ///
    /// Derived from the pass count rather than remembered, so it stays right on a
    /// frame where the passes were skipped entirely (converged): the image is still
    /// sitting in the target the last run left it in, and nothing else writes there.
    pub(super) fn ao_output(&self, quality: GtaoQuality) -> &ColorTarget {
        &self.ao_denoise[last_denoise_index(quality)]
    }

    /// The size the occlusion passes run at, which the shader needs and sokol cannot
    /// tell it.
    pub(super) fn gtao_raw_size(&self) -> (u32, u32) {
        self.ao_history[0].size()
    }
}

/// Which of a [`SceneGpu`]'s target sets a call means. The Opt split is the only
/// thing with two, and each converges its occlusion independently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TargetSetId {
    Primary,
    Split,
}

/// Which of the two denoise targets the final pass lands in.
pub(super) fn last_denoise_index(quality: GtaoQuality) -> usize {
    (quality.denoise_passes().max(1) as usize - 1) % 2
}

/// The prefilter chain at `width`×`height`, each level half the one before (never
/// below one texel).
///
/// Spelled out rather than built in a loop because the labels are `&CStr` literals
/// and the result is a fixed-size array: `array::try_from_fn` is still unstable, and
/// collecting into a `Vec` to unwrap back into an array would trade a compile-time
/// guarantee for a runtime one.
fn depth_mips(width: u32, height: u32) -> GpuResult<[ColorTarget; DEPTH_MIP_LEVELS]> {
    let level = |shift: u32, label: &CStr| {
        ColorTarget::single_channel(
            (width >> shift).max(1),
            (height >> shift).max(1),
            Format::R32F,
            label,
        )
    };
    Ok([
        level(0, c"gtao depth mip 0")?,
        level(1, c"gtao depth mip 1")?,
        level(2, c"gtao depth mip 2")?,
        level(3, c"gtao depth mip 3")?,
        level(4, c"gtao depth mip 4")?,
    ])
}

/// The overdraw views' count target.
fn overdraw_count(width: u32, height: u32) -> GpuResult<ColorTarget> {
    ColorTarget::single_channel(width, height, Format::R16F, c"overdraw count")
}

/// A ping-pong pair of occlusion targets.
fn occlusion_pair(width: u32, height: u32, label: &CStr) -> GpuResult<[ColorTarget; 2]> {
    Ok([
        ColorTarget::single_channel(width, height, Format::R16F, label)?,
        ColorTarget::single_channel(width, height, Format::R16F, label)?,
    ])
}

impl SceneGpu {
    /// Reconcile the offscreen targets and the scene pipelines with the size the
    /// scene renders at and the live MSAA level. Steady-state frames allocate
    /// nothing.
    ///
    /// `size` is not always the backbuffer's: the Opt split renders each half at half
    /// width so the composite maps its target onto its half of the backbuffer
    /// one-to-one instead of squashing a full-width image into it.
    pub(super) fn sync_targets(
        &mut self,
        frame: &Frame<'_>,
        size: (u32, u32),
        sample_count: u32,
    ) -> GpuResult<()> {
        let sample_count = self.sync_sample_count(frame, sample_count)?;
        TargetSet::sync(&mut self.targets, size, sample_count, TargetSetId::Primary)
    }

    /// Reconcile the MSAA level the scene pipelines are built for with what the AA
    /// setting asks for, and hand back the level the targets must match.
    ///
    /// The pipelines are rebuilt here, *before* any target is: their sample count is
    /// baked at creation but they own nothing the targets depend on, so a failure
    /// leaves every resource and every field describing the level still in force, and
    /// the next frame simply tries again. Recreating the targets first would strand
    /// them at the new level with pipelines built for the old one.
    pub(super) fn sync_sample_count(
        &mut self,
        frame: &Frame<'_>,
        requested: u32,
    ) -> GpuResult<u32> {
        // Only re-ask the adapter when the *request* moved (invariant 4): an
        // unsupported level degrades to the nearest supported one rather than failing
        // target creation on every frame.
        let requested = requested.max(1);
        if requested == self.requested_sample_count {
            return Ok(self.sample_count);
        }
        let sample_count = frame.clamp_msaa(requested);
        if sample_count != self.sample_count {
            self.scene = build_scene_pipelines(sample_count)?;
            self.sample_count = sample_count;
        }
        // Written only once the rebuild succeeded: caching the request past a failure
        // would report the level as satisfied and leave it silently dropped until the
        // user changed it again.
        self.requested_sample_count = requested;
        Ok(sample_count)
    }

    /// Build (or resize) the split's second target set. Called only by the splits;
    /// every other path uses [`Self::targets`] alone. Runs after the first half's
    /// `sync_frame`, so the MSAA level and the overdraw view's state are this
    /// frame's.
    pub(super) fn sync_split_targets(&mut self, size: (u32, u32)) -> GpuResult<()> {
        TargetSet::sync(
            &mut self.split_targets,
            size,
            self.sample_count,
            TargetSetId::Split,
        )?;
        let overdraw = self.overdraw.is_some();
        self.split_targets
            .as_mut()
            .map_or(Ok(()), |set| set.sync_overdraw_count(overdraw))
    }

    /// Drop the split's second set (invariant 3) — no split is on screen.
    pub(super) fn release_split_targets(&mut self) {
        self.split_targets = None;
    }

    /// Idle the ambient-occlusion average of every target set (see
    /// [`AoAccumState::advance`]). The first thing each render entry point does, so a
    /// set is only ever reported as converging by a frame that actually ran GTAO into
    /// it: [`Self::sync_ao_history`] re-activates exactly the sets this frame draws
    /// a 3D view into, and every other path — the UV and Tex viewports, the Aud
    /// split's UV half, a frame that fails before it gets that far — leaves them idle.
    pub(crate) fn idle_ao_history(&mut self) {
        for set in [&mut self.targets, &mut self.split_targets]
            .into_iter()
            .flatten()
        {
            set.idle_ao();
        }
    }

    /// A target set by name, once this frame has synced it.
    ///
    /// An error rather than a panic for one that is not there: a set the device
    /// refused has already failed the frame that asked for it, and drawing without
    /// one is a fault like any other the caller reports.
    pub(super) fn target_set(&self, set: TargetSetId) -> GpuResult<&TargetSet> {
        match set {
            TargetSetId::Primary => self.targets.as_ref(),
            TargetSetId::Split => self.split_targets.as_ref(),
        }
        .ok_or_else(|| GpuError::Backend(format!("the {set:?} render targets are missing")))
    }

    /// [`Self::target_set`] for the reconciliation that has to write to it.
    pub(super) fn target_set_mut(&mut self, set: TargetSetId) -> Option<&mut TargetSet> {
        match set {
            TargetSetId::Primary => self.targets.as_mut(),
            TargetSetId::Split => self.split_targets.as_mut(),
        }
    }
}
