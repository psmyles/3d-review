//! When the ambient occlusion is allowed to keep averaging, and what noise pattern
//! each accumulated frame uses.
//!
//! GTAO estimates a pixel's visibility from a handful of horizon samples, and at any
//! affordable sample count one frame's estimate carries visible noise. Every shipped
//! implementation answers that by averaging over time — usually by reprojecting a
//! history buffer through the camera's motion, which needs velocity vectors and a
//! disocclusion heuristic, and which is really there to serve a game that is never
//! still.
//!
//! A model viewer is the opposite case: it is still most of the time, and when it
//! moves the user is orbiting rather than reading detail. So there is no
//! reprojection here at all. While anything that could change a pixel's occlusion
//! changes, the estimate is used as-is; the moment everything holds still, each
//! frame's estimate is folded into a running mean and the image converges. After
//! [`AO_CONVERGED_FRAMES`] frames it stops: the result cannot improve further, the
//! passes are skipped entirely, and the viewer goes back to being idle (invariant 6
//! — this is a real animation that ends on its own, not a spin loop).
//!
//! Everything here is plain data with no GPU types, so the decision is unit-testable
//! and the one place it is made.

use crate::{GtaoSettings, OrbitCamera, SceneDebugOptions, SceneFrame, SceneLook};

use super::gpu_types::{buffer_view_value, skin_weight_value, vertex_color_value};
use super::slot::SlotId;
use super::uniforms::gtao_view_radius;

/// How many frames are averaged before the result is called converged.
///
/// 24 because that is exactly one pass through the temporal pattern set below —
/// 6 slice rotations × 4 step offsets — so every accumulated frame contributes a
/// distinct sampling pattern and none is counted twice. At 60 Hz it is 0.4 s after
/// the camera stops.
pub(super) const AO_CONVERGED_FRAMES: u32 = 24;

/// Jimenez 2016's temporal slice rotations, in turns. Six evenly spread rotations,
/// ordered so consecutive frames are maximally far apart rather than adjacent —
/// which matters because the image is on screen during the sequence, not only after
/// it.
const TEMPORAL_ROTATIONS: [f32; 6] = [
    60.0 / 360.0,
    300.0 / 360.0,
    180.0 / 360.0,
    240.0 / 360.0,
    120.0 / 360.0,
    0.0,
];

/// Jimenez 2016's temporal step offsets, in fractions of a step. Advances once per
/// full cycle of the rotations, so the two sequences do not repeat together until
/// all 24 combinations have been used.
const TEMPORAL_OFFSETS: [f32; 4] = [0.0, 0.5, 0.25, 0.75];

/// This frame's place in the temporal sequence, as `(slice rotation, step offset)`
/// in turns / steps. Index 0 is the plain spatial pattern, which is what a moving
/// frame gets.
pub(super) fn temporal_pattern(index: u32) -> (f32, f32) {
    let rotation = TEMPORAL_ROTATIONS[(index % 6) as usize];
    let offset = TEMPORAL_OFFSETS[((index / 6) % 4) as usize];
    (rotation, offset)
}

/// Everything that decides what the occlusion of a pixel is. If any of it moves, the
/// frames already averaged describe a different image and have to be thrown away.
///
/// Compared by value every frame, so it is deliberately all `Copy` scalars — no
/// slice, no `Vec`, nothing that would allocate or walk.
///
/// What is *not* in here matters as much as what is. The selection highlight's colour
/// and opacity never touch the G-buffer, so including them would restart the average
/// for nothing. The MSAA level does not either: the GTAO targets are single-sample by
/// design and an AA change does not recreate them.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct AoKey {
    /// World → view and view → clip. Between them they pin the camera completely:
    /// position, orientation, zoom, and the perspective/orthographic switch.
    view: [[f32; 4]; 4],
    proj: [[f32; 4]; 4],
    /// How far the search reaches, which follows from the distance to the camera's
    /// pivot and the model's size as well as from the settings.
    radius: f32,
    gtao: GtaoSettings,
    model_revision: u64,
    /// The evaluated pose, or `None` for the buffers as they are. While a clip plays
    /// this moves every frame, which keeps the average at a single sample — correct,
    /// since each frame is a different pose and blending them would smear.
    pose: Option<u64>,
    /// The UV set the mesh was built with, which an opacity map is looked up by.
    uv_channel: u32,
    render_backfaces: bool,
    /// What `surface_cut_out` in `review.glsl` reads of the view being shown: whether
    /// it cuts at all, and whether by the material's coverage or the vertices'.
    cut_by: [f32; 3],
    drawn: AoDrawn,
}

/// What the renderer's own state adds to the frame for the occlusion passes.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct AoDrawn {
    pub(super) slot: SlotId,
    /// Stands for the hidden meshes ([`super::slot::ModelSlot::visibility_generation`]).
    pub(super) visibility_generation: u64,
    /// Stands for the materials ([`crate::material::MaterialTable::cutout_revision`]).
    pub(super) cutout_revision: u64,
    /// The occlusion targets, in pixels.
    pub(super) size: (u32, u32),
}

impl AoKey {
    /// Read the key out of the frame's own inputs.
    ///
    /// Every one of them is answered for by name, so a new setting does not compile
    /// until it is decided here whether the occlusion depends on it. The rest (`_`)
    /// shade the surface, are drawn over it, or belong to the composite.
    pub(super) fn new(camera: OrbitCamera, scene: &SceneFrame<'_>, drawn: AoDrawn) -> Self {
        let SceneFrame {
            // `model_revision` says which it is.
            model: _,
            model_revision,
            look,
            // An isolated part keeps the shadows the others cast on it.
            selection: _,
            // `AoDrawn::visibility_generation`.
            hidden_meshes: _,
            wire_meshes: _,
            selected_bones: _,
            selected_nodes: _,
            hover: _,
            hover_bone: _,
            pose,
            pose_revision,
            scene_bounds: _,
            pixels_per_point: _,
            audit: _,
            trajectories: _,
        } = *scene;
        let SceneLook {
            debug,
            projection,
            environment: _,
            gtao,
            tonemap: _,
            anti_aliasing: _,
            background: _,
            transparent_background: _,
            palette: _,
        } = look;
        let SceneDebugOptions {
            shading_mode: _,
            wireframe_overlay: _,
            // These three through `cut_by`.
            active_material: _,
            buffer_view: _,
            vertex_color_mode: _,
            // `AoDrawn::cutout_revision`.
            material_mode: _,
            uv_checker_texture: _,
            indexed_color: _,
            uv_checker_tiling: _,
            uv_channel,
            show_grid: _,
            show_bounding_box: _,
            show_pivot: _,
            show_skeleton: _,
            skeleton_joint_scale: _,
            skeleton_color: _,
            hover_color: _,
            skeleton_hover_color: _,
            skeleton_selected_color: _,
            face_normals: _,
            vertex_normals: _,
            face_normal_length: _,
            vertex_normal_length: _,
            face_normal_color: _,
            vertex_normal_color: _,
            uv_seams: _,
            uv_seam_color: _,
            uv_seam_channel: _,
            wireframe_color: _,
            wireframe_width: _,
            wire_mesh_color: _,
            bounding_box_color: _,
            bounding_box_scope: _,
            render_backfaces,
            // Also through `cut_by`.
            heat_map: _,
            // The passes do not run under it ([`super::gpu::SceneGpu::gtao_active`]).
            overdraw: _,
        } = *debug;
        Self {
            view: camera.view_matrix_for(*projection).to_cols_array_2d(),
            proj: camera.projection_matrix(*projection).to_cols_array_2d(),
            radius: gtao_view_radius(camera, *gtao),
            gtao: *gtao,
            model_revision,
            pose: pose.map(|_| pose_revision),
            uv_channel,
            render_backfaces,
            cut_by: [
                vertex_color_value(*debug),
                buffer_view_value(*debug),
                skin_weight_value(*debug),
            ],
            drawn,
        }
    }
}

/// One target set's accumulation state. The Opt split holds two sets and therefore
/// two of these, so its halves converge independently.
#[derive(Clone, Copy, Default)]
pub(super) struct AoAccumState {
    /// What the frames already averaged were computed for. `None` before the first.
    key: Option<AoKey>,
    /// How many frames are in the running mean.
    frames: u32,
    /// Which of the two history targets holds that mean.
    current: usize,
    /// Whether GTAO ran at all this frame — so an idle viewer with AO switched off
    /// does not report itself as converging forever.
    active: bool,
}

/// What [`AoAccumState::advance`] decided for this frame.
#[derive(Clone, Copy, Default)]
pub(super) struct AoPlan {
    /// Whether the GTAO passes run at all. `false` once converged: the last denoised
    /// result is still in its target and nothing else writes there, so the composite
    /// keeps reading the same image.
    pub(super) run: bool,
    /// The history target holding the mean so far, and the one this frame writes.
    pub(super) read: usize,
    pub(super) write: usize,
    /// This frame's weight in the running mean: `1/(n+1)`. Exactly `1.0` means the
    /// history was discarded, which the shader reads as "do not sample it" — the
    /// target may never have been written.
    pub(super) weight: f32,
    /// Which entry of the temporal pattern set this frame uses.
    pub(super) temporal_index: u32,
}

impl AoAccumState {
    /// Decide this frame's accumulation and advance the state.
    ///
    /// `None` means GTAO is not running this frame (switched off, no mesh, one of the
    /// flat data-inspection views or an overdraw view, or a viewport that draws no 3D
    /// scene into this set at all). That neither advances nor resets: coming back to
    /// a view you left is the common case, and the key comparison already catches
    /// anything that actually changed while you were away.
    ///
    /// Every render entry point idles each of its sets this way before it decides
    /// anything, so a set the frame does not run GTAO into reports itself idle rather
    /// than whatever it last reported — the UV and Tex viewports never run it at all,
    /// and before this they left [`Self::converging`] answering for the 3D view they
    /// replaced, which kept the app redrawing at the refresh rate indefinitely.
    pub(super) fn advance(&mut self, key: Option<AoKey>) -> AoPlan {
        let Some(key) = key else {
            self.active = false;
            return AoPlan {
                run: false,
                read: self.current,
                write: self.current,
                weight: 0.0,
                temporal_index: self.frames,
            };
        };
        self.active = true;
        if self.key != Some(key) {
            self.key = Some(key);
            self.frames = 0;
        }
        if self.frames >= AO_CONVERGED_FRAMES {
            return AoPlan {
                run: false,
                read: self.current,
                write: self.current,
                weight: 0.0,
                temporal_index: self.frames,
            };
        }
        let plan = AoPlan {
            run: true,
            read: self.current,
            write: 1 - self.current,
            // 1/(n+1): frame 0 takes the whole result, frame 1 half, and so on, which
            // is a plain running mean rather than an exponential one. A mean is right
            // here because the sequence is finite and every frame is equally valid;
            // an exponential blend would keep the earliest patterns weighted forever.
            weight: 1.0 / (self.frames + 1) as f32,
            temporal_index: self.frames,
        };
        self.current = plan.write;
        self.frames += 1;
        plan
    }

    /// Whether more frames would still improve this set's result — the term that
    /// keeps the app redrawing (invariant 6).
    pub(super) fn converging(&self) -> bool {
        self.active && self.frames < AO_CONVERGED_FRAMES
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ActiveMaterial, CameraProjection, ModelData, TonemapOperator, VertexColorMode};
    use review_model::DeformPose;

    const DRAWN: AoDrawn = AoDrawn {
        slot: SlotId::Source,
        visibility_generation: 0,
        cutout_revision: 0,
        size: (800, 600),
    };

    fn key_of(look: &SceneLook) -> AoKey {
        let model = ModelData::default();
        AoKey::new(
            OrbitCamera::default(),
            &SceneFrame::new(&model, 1, look),
            DRAWN,
        )
    }

    /// A key that differs from another only in the AO radius, which stands in for
    /// "the user changed something".
    fn key(radius: f32) -> Option<AoKey> {
        let mut look = SceneLook::default();
        look.gtao.radius = radius;
        Some(key_of(&look))
    }

    /// What changes the surface the occlusion is worked out from starts the average
    /// over; what shades it or is drawn over it does not, since the picture would only
    /// turn noisy for nothing.
    #[test]
    fn the_average_starts_over_for_the_surface_and_not_for_its_shading() {
        let starts_over = |edit: fn(&mut SceneLook)| {
            let mut look = SceneLook::default();
            edit(&mut look);
            key_of(&look) != key_of(&SceneLook::default())
        };
        let flipped = |look: &mut SceneLook| look.debug.render_backfaces ^= true;
        assert!(starts_over(flipped), "faces seen from behind occlude too");
        assert!(
            starts_over(|look| look.debug.uv_channel = 1),
            "another UV set puts an opacity map elsewhere"
        );
        assert!(
            starts_over(|look| {
                look.debug.active_material = ActiveMaterial::VertexColors;
                look.debug.vertex_color_mode = VertexColorMode::RgbAlpha;
            }),
            "the vertices' alpha cuts instead of the material's"
        );
        assert!(starts_over(|look| {
            look.projection = CameraProjection::Orthographic;
        }));

        assert!(!starts_over(|look| look.debug.wireframe_overlay ^= true));
        assert!(!starts_over(|look| look.debug.show_grid ^= true));
        assert!(!starts_over(|look| {
            look.debug.active_material = ActiveMaterial::UvChecker;
        }));
        assert!(!starts_over(|look| look.environment.intensity += 1.0));
        assert!(!starts_over(|look| {
            look.tonemap.operator = TonemapOperator::Linear;
        }));
    }

    /// The Opt workspace draws the model unposed with the pose's own revision still
    /// standing, so the two are told apart by there being a pose at all.
    #[test]
    fn a_posed_model_is_not_the_same_surface_as_its_buffers() {
        let (model, look) = (ModelData::default(), SceneLook::default());
        let pose = DeformPose::default();
        let bound = SceneFrame::new(&model, 1, &look);
        let posed = SceneFrame {
            pose: Some(&pose),
            ..bound
        };
        let key = |scene: &SceneFrame<'_>| AoKey::new(OrbitCamera::default(), scene, DRAWN);
        assert!(key(&bound) != key(&posed));
    }

    /// In a perspective view the matrices do not say how far off the pivot is, and the
    /// search reaches further the more of the scene is in view.
    #[test]
    fn the_reach_of_the_search_is_part_of_the_key() {
        let (model, look) = (ModelData::default(), SceneLook::default());
        let scene = SceneFrame::new(&model, 1, &look);
        let near = OrbitCamera {
            scene_radius: 0.001,
            ..OrbitCamera::default()
        };
        assert!(
            AoKey::new(near, &scene, DRAWN) != AoKey::new(OrbitCamera::default(), &scene, DRAWN)
        );
    }

    /// The first frame under a key must not read the history: nothing has written it.
    #[test]
    fn the_first_frame_replaces_rather_than_blends() {
        let mut state = AoAccumState::default();
        let plan = state.advance(key(0.35));
        assert!(plan.run);
        assert_eq!(plan.weight, 1.0);
    }

    /// Each further still frame takes a smaller share, which is a running mean.
    #[test]
    fn each_frame_takes_its_share_of_the_mean() {
        let mut state = AoAccumState::default();
        state.advance(key(0.35));
        assert_eq!(state.advance(key(0.35)).weight, 0.5);
        assert_eq!(state.advance(key(0.35)).weight, 1.0 / 3.0);
    }

    /// Consecutive frames must alternate targets, or a pass would read the target it
    /// is writing.
    #[test]
    fn the_history_targets_alternate() {
        let mut state = AoAccumState::default();
        let first = state.advance(key(0.35));
        let second = state.advance(key(0.35));
        assert_ne!(first.read, first.write);
        assert_eq!(second.read, first.write);
        assert_eq!(second.write, first.read);
    }

    /// Anything that changes the image discards the average — here, a slider drag.
    #[test]
    fn a_changed_key_starts_the_average_over() {
        let mut state = AoAccumState::default();
        state.advance(key(0.35));
        state.advance(key(0.35));
        let plan = state.advance(key(0.4));
        assert_eq!(
            plan.weight, 1.0,
            "a new key must not blend into the old mean"
        );
    }

    /// The whole point of the counter: it stops, and the viewer can go idle.
    ///
    /// Note where `converging` goes false — right after the *last* sample is taken,
    /// not a frame later. That frame has already been drawn with the full average in
    /// it, so asking for one more would only redraw an identical image.
    #[test]
    fn the_average_stops_once_converged() {
        let mut state = AoAccumState::default();
        for frame in 1..=AO_CONVERGED_FRAMES {
            assert!(state.advance(key(0.35)).run, "frame {frame} must run");
            assert_eq!(
                state.converging(),
                frame < AO_CONVERGED_FRAMES,
                "frame {frame} should only ask for another while samples remain"
            );
        }
        assert!(!state.advance(key(0.35)).run);
        assert!(!state.converging());
    }

    /// A frame with AO switched off neither advances nor resets, and never reports
    /// itself as still converging — that would spin the redraw loop forever.
    #[test]
    fn an_inactive_frame_holds_its_place() {
        let mut state = AoAccumState::default();
        state.advance(key(0.35));
        state.advance(key(0.35));
        let idle = state.advance(None);
        assert!(!idle.run);
        assert!(!state.converging());
        // Back into the same view: it picks up where it left off.
        assert_eq!(state.advance(key(0.35)).weight, 1.0 / 3.0);
    }

    /// 24 frames must be 24 *different* patterns, or the extra frames average the
    /// same noise over and over and the image never cleans up.
    #[test]
    fn every_accumulated_frame_uses_a_distinct_pattern() {
        let mut seen: Vec<(u32, u32)> = Vec::new();
        for index in 0..AO_CONVERGED_FRAMES {
            let (rotation, offset) = temporal_pattern(index);
            // Compared as scaled integers: these are exact sixths/quarters, but the
            // test should not depend on float equality to say so.
            seen.push(((rotation * 360.0) as u32, (offset * 4.0) as u32));
        }
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), AO_CONVERGED_FRAMES as usize);
    }

    /// A target recreation invalidates the history buffers themselves, so the next
    /// frame has to write rather than blend. `TargetSet::sync` recreates a resized set
    /// whole, accumulator included, which is this.
    #[test]
    fn a_recreated_set_forces_the_next_frame_to_replace() {
        let mut state = AoAccumState::default();
        state.advance(key(0.35));
        state.advance(key(0.35));
        state = AoAccumState::default();
        assert_eq!(state.advance(key(0.35)).weight, 1.0);
    }

    /// A recreated set has nothing averaging in it, so it must not ask for frames.
    /// This is the resize in the UV viewport: the targets are recreated by a view that
    /// never runs GTAO, so no later frame would come along and clear the answer. (The
    /// reset this replaced cleared the frame count and kept `active`, which reads as
    /// "zero of 24 frames in" — converging, for good.)
    #[test]
    fn a_recreated_set_is_not_converging() {
        let mut state = AoAccumState::default();
        state.advance(key(0.35));
        assert!(
            state.converging(),
            "one sample in, the average is under way"
        );
        state = AoAccumState::default();
        assert!(!state.converging(), "a fresh set must not ask for frames");
    }

    /// Leaving the 3D view mid-average — an orbit or a slider drag just ended, a few
    /// frames in — for a viewport that runs no GTAO: idling the set is what stops the
    /// redraw, and coming back resumes the same average rather than starting over.
    #[test]
    fn leaving_mid_average_stops_the_redraw_and_coming_back_resumes() {
        let mut state = AoAccumState::default();
        for _ in 0..3 {
            state.advance(key(0.35));
        }
        assert!(state.converging());
        // The UV or Tex viewport: every frame idles the set and nothing advances it.
        for _ in 0..5 {
            let plan = state.advance(None);
            assert!(!plan.run, "an idle frame must not run the passes");
            assert!(
                !state.converging(),
                "an idle set must not keep the app redrawing"
            );
        }
        assert_eq!(
            state.advance(key(0.35)).weight,
            1.0 / 4.0,
            "the fourth sample of the same view"
        );
        assert!(state.converging());
    }

    /// A converged set stays converged across an idle stretch: going back to it is not
    /// a reason to run the passes again.
    #[test]
    fn a_converged_set_stays_converged_across_an_idle_stretch() {
        let mut state = AoAccumState::default();
        for _ in 0..AO_CONVERGED_FRAMES {
            state.advance(key(0.35));
        }
        state.advance(None);
        assert!(!state.advance(key(0.35)).run);
        assert!(!state.converging());
    }
}
