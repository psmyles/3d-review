//! The animation clock and the pose it evaluates for the renderer.
//!
//! Split out of `main.rs` as its own concern, like the undo history: `frame.rs`
//! calls [`App::tick_animation`] once per redraw and keeps pacing frames while
//! [`App::animation_playing`]; the evaluated [`DeformPose`] rides into the
//! `SceneFrame` with a revision the renderer re-uploads the palette on. The UI
//! owns *which* clip is selected and whether playback is requested
//! ([`review_ui::AnimationUiState`], edited in place by the Outliner tab and the
//! transport); the clock, the pose and the redraw pacing live here (invariants 2
//! and 6). Playback is view state and never enters the undo history.

use std::time::Instant;

use review_model::{AnimContext, ClipId, Clips, DeformPose, NodePath, Pose, anim};

use crate::App;

/// Cap on one frame's advance of the clip clock. Playback keeps the redraw loop
/// continuous, so consecutive frames are one refresh interval apart; a larger gap
/// means the window was hidden or the thread stalled, and jumping the clip by that
/// gap would read as a skip. Unlike the camera transition's 33 ms guard this is
/// generous, so a real-time clip never runs slow on a slow frame.
const MAX_STEP_SECONDS: f64 = 0.25;

/// The clock + evaluated pose, grouped out of [`App`].
pub(crate) struct AnimationSubsystem {
    /// Per-model evaluation context, rebuilt when the scene revision moves.
    context: Option<AnimContext>,
    /// The scene revision `context` (and `pose`) describe; `u64::MAX` = none.
    model_revision: u64,
    pose: Pose,
    /// The palette + shape weights the renderer deforms with — valid while
    /// [`Self::active`].
    pub(crate) deform: DeformPose,
    /// Whether `deform` describes the current model (a model needing the deform
    /// path has had a pose evaluated). `frame.rs` hands the renderer the pose only
    /// while this is set.
    pub(crate) active: bool,
    /// Bumped on every re-evaluation; the renderer keys its palette upload on it.
    pub(crate) pose_revision: u64,
    /// Wall-clock instant of the previous playing frame; `None` while paused.
    last_tick: Option<Instant>,
    /// The `(clip, time bits)` the current pose was evaluated for, so a paused
    /// clip re-evaluates nothing.
    evaluated: Option<(Option<ClipId>, u64)>,
    /// The selected clip's motion paths while the animation curves are on;
    /// `None` otherwise (invariant 3). See [`App::sync_animation_paths`].
    pub(crate) paths: Option<ClipPaths>,
    /// Bumped whenever `paths` changes; the renderer keys its curve buffers on
    /// it.
    pub(crate) paths_revision: u64,
}

/// One clip's motion paths, and the `(model revision, clip)` they were sampled
/// for. Attached files are only ever appended, so a clip's id stays good for as
/// long as the model revision does.
pub(crate) struct ClipPaths {
    key: (u64, ClipId),
    pub(crate) paths: Vec<NodePath>,
}

impl Default for AnimationSubsystem {
    fn default() -> Self {
        Self {
            context: None,
            model_revision: u64::MAX,
            pose: Pose::default(),
            deform: DeformPose::default(),
            active: false,
            pose_revision: 0,
            last_tick: None,
            evaluated: None,
            paths: None,
            paths_revision: 0,
        }
    }
}

impl AnimationSubsystem {
    /// The per-model evaluation context the pose was built against, or `None`
    /// before one exists. Handed out for the CPU deform the viewport pick runs,
    /// which has to mirror exactly what the shader was given.
    pub(crate) fn context(&self) -> Option<&AnimContext> {
        self.context.as_ref()
    }
}

impl App {
    /// Whether a clip is playing in the 3D workspace — the redraw loop keeps
    /// pacing frames while it is.
    pub(crate) fn animation_playing(&self) -> bool {
        self.ui.mode.shows_pose()
            && self.ui.animation.playing
            && self.ui.animation.selected_clip.is_some()
    }

    /// Drop the evaluated pose and clock: the model is about to change. The
    /// context is rebuilt lazily by the next tick, from the model then loaded.
    pub(crate) fn reset_animation(&mut self) {
        self.animation = AnimationSubsystem::default();
    }

    /// Advance the clock to `now` while playing, then re-evaluate the pose when the
    /// selected clip or the time moved. Runs once per frame from `render`.
    pub(crate) fn tick_animation(&mut self, now: Instant) {
        let model = self.scene.model.clone();
        // A handful of `Arc`s, cloned so a clip can be held while the playback
        // state beside it changes.
        let attached = self.ui.attached_animations.clone();
        let clips = Clips::new(&model, &attached);
        let anim = &mut self.animation;

        // Clips attached from another file can move a model that would not move by
        // itself, so they count as well as its own deform.
        if !model.needs_deform() && clips.is_empty() {
            // A static model draws its raw buffers; nothing to evaluate.
            if anim.active || anim.context.is_some() {
                *anim = AnimationSubsystem::default();
            }
            self.ui.animation.playing = false;
            return;
        }

        let rebuilt = anim.model_revision != self.scene.revision;
        if rebuilt {
            anim.context = Some(AnimContext::new(&model));
            anim.pose = Pose::new(&model);
            anim.model_revision = self.scene.revision;
            anim.evaluated = None;
            anim.last_tick = None;
        }

        // A clip that no longer resolves (a stale selection) reads as the rest
        // pose.
        let state = &mut self.ui.animation;
        let clip = state.selected_clip.and_then(|id| clips.get(id));
        if clip.is_none() {
            state.selected_clip = None;
            state.playing = false;
        }

        // The clock only runs in the 3D workspace: elsewhere the pose is not
        // drawn, and resuming from a paused clock mustn't jump ahead.
        let playing = state.playing && self.ui.mode.shows_pose();
        if let (true, Some(clip)) = (playing, clip) {
            let step = anim
                .last_tick
                .map_or(0.0, |last| now.duration_since(last).as_secs_f64())
                .min(MAX_STEP_SECONDS);
            anim.last_tick = Some(now);
            let advanced = state.time + step * state.speed.factor();
            if advanced > clip.time_end {
                if state.looping {
                    state.time = clip.wrap_time(advanced);
                } else {
                    state.time = clip.time_end;
                    state.playing = false;
                }
            } else {
                state.time = advanced;
            }
        } else {
            anim.last_tick = None;
        }

        // Framing and the bounding box describe the selected clip's whole motion —
        // once it has been measured. That happens on the import worker just after
        // the model is drawn (`loading.rs`), so a clip selected in the first
        // moments of a load frames on the whole model until its envelope lands.
        let selected = state.selected_clip;
        let key = (selected, state.time.to_bits());
        let time = state.time;
        let clip_envelope = selected.and_then(|id| self.ui.clip_envelope(id));
        self.ui.bounds = clip_envelope.or(model.bounds);

        if anim.evaluated != Some(key) || rebuilt {
            let Some(context) = anim.context.as_ref() else {
                return;
            };
            anim::evaluate_pose(&model, context, clip, time, &mut anim.pose);
            anim::build_palette(&model, context, &anim.pose, &mut anim.deform);
            anim.pose_revision = anim.pose_revision.wrapping_add(1);
            anim.evaluated = Some(key);
            anim.active = true;
        }
    }

    /// Sample the selected clip's motion paths while the animation curves are
    /// on, and drop them the moment they are not wanted (invariant 3).
    ///
    /// Runs after the egui pass rather than in [`Self::tick_animation`], so the
    /// transport's toggle and a clip picked in the Outliner draw in the frame
    /// they were clicked in. Resampled only when the clip or the model changes:
    /// the selection narrows the paths at draw time
    /// ([`Self::shown_animation_paths`]), and playback never touches them.
    pub(crate) fn sync_animation_paths(&mut self) {
        let state = &self.ui.animation;
        let key = state
            .selected_clip
            .filter(|_| state.show_curves && self.ui.mode.shows_pose())
            .map(|clip| (self.scene.revision, clip));
        let anim = &mut self.animation;
        if anim.paths.as_ref().map(|paths| paths.key) == key {
            return;
        }
        // Sampled against the context `tick_animation` built for this very
        // model; a load that landed since waits a frame for its own.
        let model = &self.scene.model;
        let clips = Clips::new(model, &self.ui.attached_animations);
        let next = key.and_then(|key| {
            let context = anim
                .context
                .as_ref()
                .filter(|_| anim.model_revision == key.0)?;
            let clip = clips.get(key.1)?;
            let paths = anim::clip_paths(model, context, clip);
            Some(ClipPaths { key, paths })
        });
        if anim.paths.is_none() && next.is_none() {
            return;
        }
        anim.paths = next;
        anim.paths_revision = anim.paths_revision.wrapping_add(1);
    }

    /// Which of the sampled paths the animation curves show, as indices into
    /// them: the selection's, when it names something with a path, and every
    /// path otherwise — see [`anim::selected_paths`] for the rule.
    pub(crate) fn shown_animation_paths(&self) -> Vec<u32> {
        let Some(sampled) = self.animation.paths.as_ref() else {
            return Vec::new();
        };
        anim::selected_paths(
            &self.scene.model,
            &sampled.paths,
            &self.ui.selected_bone_nodes(),
            &self.ui.selected_node_set(),
            &self.ui.hidden_mesh_nodes(),
        )
    }

    /// Space: play / pause the selected clip. Resuming restarts the clock so the
    /// pause itself is never counted as elapsed time.
    pub(crate) fn toggle_playback(&mut self) {
        let attached = self.ui.attached_animations.clone();
        let clips = Clips::new(&self.scene.model, &attached);
        let state = &mut self.ui.animation;
        let Some(clip) = state.selected_clip.and_then(|id| clips.get(id)) else {
            return;
        };
        state.toggle_playback(clip);
        self.animation.last_tick = None;
    }

    /// `,` / `.`: step the selected clip one frame back / forward at its own
    /// frame rate, pausing playback.
    pub(crate) fn step_frame(&mut self, delta: i64) {
        let attached = self.ui.attached_animations.clone();
        let clips = Clips::new(&self.scene.model, &attached);
        let state = &mut self.ui.animation;
        let Some(clip) = state.selected_clip.and_then(|id| clips.get(id)) else {
            return;
        };
        state.time = clip.step_frame_time(state.time, delta);
        state.playing = false;
        self.animation.last_tick = None;
        self.redraw.requested = true;
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use glam::Vec3;
    use review_model::{
        AnimationClip, Key, ModelData, NodeTrack, SceneNode, demo_skinned_cube_model,
    };
    use review_ui::{PlaybackSpeed, WorkspaceMode};

    use super::*;
    use crate::scene::Scene;

    const CLIP: ClipId = ClipId { file: 0, clip: 0 };

    /// The skinned cube, whose bone moves from second 1 of its one clip to second 3.
    fn moving_cube() -> ModelData {
        let mut model = demo_skinned_cube_model();
        let translation = [(1.0, 0.0), (3.0, 2.0)].map(|(time, x)| Key {
            time,
            value: Vec3::X * x,
        });
        model.animations.push(AnimationClip {
            time_begin: 1.0,
            time_end: 3.0,
            tracks: vec![NodeTrack {
                node: 1,
                translation: translation.to_vec(),
                ..NodeTrack::default()
            }],
            ..AnimationClip::default()
        });
        model
    }

    /// A viewer playing that clip from its start, and the moment it began to.
    fn playing() -> (App, Instant) {
        let mut app = App {
            scene: Scene::showing(moving_cube()),
            ..App::default()
        };
        app.ui.select_clip(&app.scene.model, Some(CLIP));
        app.ui.animation.playing = true;
        let start = Instant::now();
        app.tick_animation(start);
        (app, start)
    }

    fn after(start: Instant, milliseconds: u64) -> Instant {
        start + Duration::from_millis(milliseconds)
    }

    fn assert_time(app: &App, expected: f64) {
        let time = app.ui.animation.time;
        assert!((time - expected).abs() < 1e-9, "at {time}, not {expected}");
    }

    /// A second of the clip takes a second to play, at the speed that was picked. A
    /// frame that came very late does not make it skip.
    #[test]
    fn a_clip_plays_in_real_time() {
        let (mut app, start) = playing();
        assert_time(&app, 1.0);
        app.tick_animation(after(start, 100));
        assert_time(&app, 1.1);
        app.ui.animation.speed = PlaybackSpeed::Double;
        app.tick_animation(after(start, 200));
        assert_time(&app, 1.3);
        app.ui.animation.speed = PlaybackSpeed::Normal;
        app.tick_animation(after(start, 60_000));
        assert_time(&app, 1.3 + MAX_STEP_SECONDS);
    }

    #[test]
    fn a_clip_starts_over_or_stops_on_its_last_frame() {
        for (looping, end) in [(true, 1.1), (false, 3.0)] {
            let (mut app, start) = playing();
            app.ui.animation.looping = looping;
            app.ui.animation.time = 2.9;
            app.tick_animation(after(start, 200));
            assert_time(&app, end);
            assert_eq!(app.ui.animation.playing, looping);
        }
    }

    /// The clip goes on from where it was, however long it stood still: paused, or
    /// behind a workspace that does not show it.
    #[test]
    fn standing_still_is_not_played_afterwards() {
        let paused: fn(&mut App, bool) = |app, still| app.ui.animation.playing = !still;
        let elsewhere: fn(&mut App, bool) = |app, still| {
            app.ui.mode = [WorkspaceMode::ThreeD, WorkspaceMode::Uv][usize::from(still)];
        };
        for stand_still in [paused, elsewhere] {
            let (mut app, start) = playing();
            stand_still(&mut app, true);
            app.tick_animation(after(start, 100));
            stand_still(&mut app, false);
            app.tick_animation(after(start, 200));
            assert_time(&app, 1.0);
            app.tick_animation(after(start, 250));
            assert_time(&app, 1.05);
        }
    }

    /// The renderer uploads a pose each time its revision moves, so a paused clip
    /// must leave it alone and a step must not.
    #[test]
    fn a_pose_is_worked_out_when_the_time_moves() {
        let (mut app, start) = playing();
        app.ui.animation.playing = false;
        let (still, pose) = (app.animation.pose_revision, app.animation.deform.clone());
        app.tick_animation(after(start, 100));
        assert_eq!(app.animation.pose_revision, still);
        app.step_frame(1);
        app.tick_animation(after(start, 200));
        assert_ne!(app.animation.pose_revision, still);
        assert_ne!(app.animation.deform, pose);
    }

    /// Another model stands in its own pose, without the last one's clip on it.
    #[test]
    fn another_model_is_posed_afresh() {
        let (mut app, start) = playing();
        // Its skin is on a bone the last model did not have.
        let mut other = demo_skinned_cube_model();
        other.nodes.insert(1, SceneNode::default());
        other.skin.as_mut().expect("a skinned cube").clusters[0].bone = 2;
        app.scene = Scene {
            revision: 7,
            ..Scene::showing(other)
        };
        app.tick_animation(after(start, 100));
        assert_eq!(app.ui.animation.selected_clip, None);
        assert!(!app.ui.animation.playing);
        let rest = anim::rest_deform(&app.scene.model);
        assert_eq!(Some(&app.animation.deform), rest.as_ref());
    }
}
