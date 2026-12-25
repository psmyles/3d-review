//! What a load measures after it is on screen, on a worker thread of its own.
//!
//! **The model is published as soon as it is drawable, then measured.** A
//! request's parse stops at the geometry, materials, scene graph, rest-pose
//! bounds and tangents — everything the first frame needs — and what it leaves
//! out is made here, against the `Arc` already on screen, each result posted as
//! its own [`ModelMeasured`] and folded into the UI where it belongs: the source
//! capture, the pick BVH, each clip's motion envelope, and the per-draw-group
//! stats table. On a 2.8M-triangle scene that is the mesh on screen in ~1.8 s
//! instead of ~5 s. Clips attached from other files are measured here too, on
//! the model they play on.

use std::sync::Arc;
use std::time::Instant;

use review_import::{
    CancelToken, ImportError, ImportProgress, ImportStage, PendingExtras, measure_clip_bounds,
    measure_clip_bounds_of,
};
use review_model::{AttachedAnimation, Bounds, MeshGroupStats, ModelData, SceneBvh, SourceExtras};
use review_ui::ActivityId;

use super::parse::{ModelLoadProgress, StageClock, progress_message};
use crate::events::UserEvent;
use crate::jobs::{JobKind, Post, Worker};
use crate::{App, keys, prof};

/// What one load leaves to be measured once it is on screen.
pub(super) struct MeasureJob {
    /// Whether [`Self::model`] is still the one on screen (`LoadQueue::model_token`).
    pub(super) wanted: CancelToken,
    pub(super) model: Arc<ModelData>,
    /// `Some` when [`Self::model`] has just been put on screen: its source
    /// capture, pick BVH, own clip envelopes and stats table are measured too.
    pub(super) new_model: Option<PendingExtras>,
    /// Attached files whose clip envelopes to measure, by their file index.
    pub(super) attached: Vec<(usize, Arc<AttachedAnimation>)>,
    /// For the log line that says when the worker was done.
    pub(super) started: Instant,
}

/// The source-property capture, marshaled on the worker right after the model
/// was published. `Ok(None)` when this build cannot capture; `Err` when the
/// capture did not describe the model (nothing is kept, and the export says so).
#[derive(Debug)]
pub(crate) struct SourceExtrasReady {
    /// Checked as [`ModelMeasured::wanted`] is.
    wanted: CancelToken,
    extras: Result<Option<Arc<SourceExtras>>, ImportError>,
}

/// One of the measurements a load defers until after it is drawn.
#[derive(Debug)]
pub(crate) enum ModelMeasurement {
    /// The model's own clips' motion envelopes, parallel to
    /// `ModelData::animations`.
    ClipBounds(Vec<Option<Bounds>>),
    /// An attached file's clip envelopes, on the model they play on.
    AttachedClipBounds {
        file: usize,
        bounds: Vec<Option<Bounds>>,
    },
    /// The per-(node, material) table behind the `GPU Verts` row and the stats
    /// card's scoped columns.
    MeshGroups(Vec<MeshGroupStats>),
    /// The triangle BVH the viewport pick and the dimension labels query.
    SceneBvh(Arc<SceneBvh>),
    /// The job has ended, measured out or stopped: the loading card comes down.
    /// Exactly one message per job ends it, this or [`Self::Failed`].
    Finished,
    /// The job broke off, and why.
    Failed(String),
}

/// A measurement arriving from a measuring worker.
#[derive(Debug)]
pub(crate) struct ModelMeasured {
    /// Whether the model it describes is still the one on screen: if not, it is
    /// dropped.
    wanted: CancelToken,
    measurement: ModelMeasurement,
    /// The loading card this job's request opened.
    activity: ActivityId,
}

/// Measure everything `measure` asks for, posting each result as it lands, until the
/// model leaves the screen. `job` is the token of its loading card, `activity`, whose
/// Cancel stops only what the viewer can do without.
fn run(measure: MeasureJob, activity: ActivityId, job: &CancelToken, post: Post<'_>) {
    let MeasureJob {
        wanted,
        model,
        new_model,
        attached,
        started,
    } = measure;
    let measure_groups = new_model.is_some();
    let clock = StageClock::new(model.name.clone());
    let report = |stage: ImportStage| {
        clock.enter(stage);
        post(UserEvent::ModelLoadProgress(ModelLoadProgress {
            message: progress_message(ImportProgress::stage(stage)),
            fraction: None,
            activity,
        }));
    };
    let measured = |measurement| {
        post(UserEvent::ModelMeasured(Box::new(ModelMeasured {
            wanted: wanted.clone(),
            measurement,
            activity,
        })));
    };
    // Checked before each stage below. Together they are the majority of a large
    // load — on a 2.8M-triangle scene the mesh groups alone are ~2.6 s — and none
    // of it is worth doing once the user has opened something else.
    let superseded = || {
        if !wanted.is_cancelled() {
            return false;
        }
        clock.finish();
        log::debug!("measuring {} superseded", model.name);
        true
    };
    // The card's Cancel, which only the measurements nothing depends on obey:
    // the capture and the pick index come first and always finish, because the
    // export, the audit and every click on the model wait for them, and they are
    // a small share of the job. What it skips is the clip envelopes and the
    // draw-group table, which the viewer already reads as "not measured".
    let stopped = || {
        if superseded() {
            return true;
        }
        if !job.is_cancelled() {
            return false;
        }
        clock.finish();
        log::debug!("measuring {} stopped from its card", model.name);
        true
    };

    if let Some(pending) = new_model {
        if superseded() {
            return;
        }
        {
            let _z = prof::zone!("Marshal Extras");
            report(ImportStage::Extras);
            let extras = pending.marshal(&model).map(|extras| extras.map(Arc::new));
            post(UserEvent::SourceExtrasReady(Box::new(SourceExtrasReady {
                wanted: wanted.clone(),
                extras,
            })));
        }
        if superseded() {
            return;
        }
        {
            // Before the clip envelopes, because this is what the pointer needs: a
            // user reaching for a part of the model the moment it appears should
            // be able to click it.
            let _z = prof::zone!("Build Scene BVH");
            report(ImportStage::Measuring);
            measured(ModelMeasurement::SceneBvh(Arc::new(SceneBvh::build(
                &model,
            ))));
        }
        if stopped() {
            return;
        }
        {
            let _z = prof::zone!("Measure Clip Bounds");
            measured(ModelMeasurement::ClipBounds(measure_clip_bounds(&model)));
        }
    }
    for (file, animation) in &attached {
        if stopped() {
            return;
        }
        let _z = prof::zone!("Measure Attached Clip Bounds");
        report(ImportStage::Measuring);
        measured(ModelMeasurement::AttachedClipBounds {
            file: *file,
            bounds: measure_clip_bounds_of(&model, &animation.clips),
        });
    }
    // Last: the slowest of them, and the one only a number on the stats card
    // waits for.
    if measure_groups {
        if stopped() {
            return;
        }
        let _z = prof::zone!("Measure Mesh Groups");
        report(ImportStage::Finishing);
        measured(ModelMeasurement::MeshGroups(model.mesh_group_stats()));
    }
    clock.finish();
    log::debug!(
        "measuring {} finished {:.2} s after the request",
        model.name,
        started.elapsed().as_secs_f64()
    );
}

impl App {
    /// Measure on a worker thread, under the loading card `activity` its files were
    /// read under, and with that card's token.
    pub(super) fn spawn_measure(
        &mut self,
        measure: MeasureJob,
        activity: ActivityId,
        job: CancelToken,
    ) {
        self.jobs.becomes(activity, JobKind::Measure);
        let wanted = measure.wanted.clone();
        let ended = move |measurement| {
            UserEvent::ModelMeasured(Box::new(ModelMeasured {
                wanted,
                measurement,
                activity,
            }))
        };
        let failed = {
            let ended = ended.clone();
            move |reason| ended(ModelMeasurement::Failed(reason))
        };
        let run = move |post: Post<'_>| {
            run(measure, activity, &job, post);
            ended(ModelMeasurement::Finished)
        };
        self.spawn_job(Worker::Thread("model-measure"), run, failed);
    }

    /// Fold one deferred measurement into the UI. The model it describes is
    /// already on screen; a measurement of one no longer there is dropped.
    pub(crate) fn handle_model_measured(&mut self, message: ModelMeasured) {
        if message.wanted.is_cancelled() {
            return;
        }
        match message.measurement {
            // Framing and the bounding box describe the selected clip's whole
            // motion; until this lands they describe the whole model instead.
            ModelMeasurement::ClipBounds(bounds) => self.ui.set_clip_bounds(0, bounds),
            ModelMeasurement::AttachedClipBounds { file, bounds } => {
                self.ui.set_clip_bounds(file, bounds);
            }
            // Fills in the `GPU Verts` row and the scoped stats columns, and
            // spares the main thread building the same table itself.
            ModelMeasurement::MeshGroups(groups) => self.ui.set_mesh_group_stats(groups),
            // Until this lands the viewport cannot be picked and the dimension
            // labels do not occlude; both simply start working when it does.
            ModelMeasurement::SceneBvh(bvh) => self.scene_bvh = Some(bvh),
            ModelMeasurement::Finished => self.end_job(message.activity),
            ModelMeasurement::Failed(detail) => {
                self.end_job(message.activity);
                self.notifications
                    .warning(keys::app_notifications::couldnt_measure(detail));
                // Whether it had got to the capture or not, none is coming any more.
                self.audit_capture_settled();
            }
        }
        self.request_redraw();
    }

    /// Keep the source-property capture of the model on screen. A capture of a
    /// model no longer shown is dropped.
    pub(crate) fn handle_source_extras_ready(&mut self, message: SourceExtrasReady) {
        if message.wanted.is_cancelled() {
            return;
        }
        // Landed or failed, the capture has settled: the audit can run now
        // rather than run twice.
        self.audit_capture_settled();
        match message.extras {
            Ok(extras) => {
                let landed = extras.is_some();
                self.scene_extras = extras;
                // An Opt run started before this — the one a load starts in
                // the workspace at once — had none of it to carry; the audit
                // waits for the capture, but Opt does not, so it runs again.
                if landed {
                    self.opt_capture_landed();
                    // The capture is what names the model's own textures.
                    self.load_imported_textures();
                }
            }
            Err(error) => {
                // The model stays; only the re-export fidelity is lost, and the
                // export report will say so.
                self.scene_extras = None;
                log::warn!("source properties dropped: {error}");
                // A warning, not an error: the model loaded and is on screen.
                self.notifications
                    .warning(keys::app_notifications::couldnt_read_properties(
                        error.to_string(),
                    ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::jobs::JobKind;
    use crate::test_scene::{Paint, Part, TestScene, viewer};

    use super::*;

    /// The loading card's Cancel comes once the model is on screen. The export, the
    /// audit and every click on the model wait for the capture and the pick index, so
    /// those are made all the same, and the rest is left out.
    #[test]
    fn a_model_whose_measuring_is_cancelled_can_still_be_picked_and_exported() {
        let scene = TestScene::new("measure_cancelled");
        scene.export(
            &[Part("Body", None, "Wood")],
            &[Paint("Wood", [0.5; 3], None)],
        );
        for cancelled in [false, true] {
            let mut app = viewer();
            let (activity, job) = app.begin_job(JobKind::Read, "");
            if cancelled {
                app.cancel_job(activity);
            }
            let staged = review_import::load_model_staged(scene.model(), &|_| {});
            let staged = staged.expect("the test scene opens");
            app.scene_model = Arc::new(staged.model);
            app.spawn_measure(
                MeasureJob {
                    wanted: app.loads.model_token(),
                    model: Arc::clone(&app.scene_model),
                    new_model: Some(staged.extras),
                    attached: Vec::new(),
                    started: Instant::now(),
                },
                activity,
                job,
            );
            assert!(app.scene_bvh.is_some() && app.scene_extras.is_some());
            assert_eq!(app.ui.stats.gpu_vertex_count == 0, cancelled);
            assert_eq!(app.jobs.count(JobKind::Measure), 0);
        }
    }
}
