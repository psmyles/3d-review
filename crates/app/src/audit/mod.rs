//! The Aud workspace's app-side machinery: running the audit on a background
//! thread and handing the report to the UI.
//!
//! ## When it runs
//!
//! On every load, once the model is on screen *and* its source-property capture
//! has settled (landed, or failed): several checks read the capture, and running
//! before it lands would mean running twice. That is after the mesh is drawn and
//! beside the import worker's remaining measurements, so startup and the time to
//! a drawn model are untouched. The worker's own parallelism leaves two cores to
//! the main thread and the import worker.
//!
//! Only the newest run counts ([`crate::latest_run`]): a profile edit stops the one
//! going on. A re-run hands the previous report back as `reuse`, so editing one
//! threshold re-measures one rule.

mod highlight;
mod profile;
mod report;

use std::sync::Arc;
use std::time::Duration;

use review_audit::{AuditInput, AuditProfile, AuditReport, RunOptions};
use review_model::{CancelToken, ModelData, SourceExtras};
use review_ui::{AuditFocus, AuditIntent};

pub(crate) use highlight::{AUDIT_PICK_TOLERANCE_POINTS, AuditHighlight, offender_near};

use crate::events::UserEvent;
use crate::jobs::{JobKind, Post, Worker};
use crate::keys;
use crate::last_used::LastUsed;
use crate::latest_run::LatestRun;
use crate::rematch::Rematch;
use crate::{App, prof};

/// How long a run may take before the user is told it is still going.
const ACTIVITY_NOTICE_AFTER: Duration = Duration::from_millis(500);

/// What a run covers: the model and the profile it was asked for.
type Coverage = (u64, u64);

/// A finished run, posted back by the audit worker.
#[derive(Debug)]
pub(crate) struct AuditDone {
    run: CancelToken,
    coverage: Coverage,
    /// The report, or why there is none.
    result: Result<AuditReport, String>,
}

/// Everything the audit needs on the app side. Always present — it holds a
/// handful of counters until there is a model to check.
#[derive(Debug, Default)]
pub(crate) struct AuditSubsystem {
    run: LatestRun,
    /// The model the capture has settled for — what makes a run worth starting.
    ready_for: Option<u64>,
    /// What the newest run was started for.
    covers: Option<Coverage>,
    /// What the report on screen describes, so a re-run can reuse it only when
    /// it describes the same model.
    report_for: Option<u64>,
    /// The profile kept for the next launch.
    last_used: LastUsed,
    /// What the viewport highlights for the focus.
    pub(crate) highlight: highlight::AuditHighlight,
}

impl AuditSubsystem {
    /// Whether the model and profile on screen want a run they have not had:
    /// the capture has settled for this model, there is geometry to check, and
    /// no run has been started for exactly this pair.
    fn wants_run(&self, coverage: Coverage, has_geometry: bool) -> bool {
        self.ready_for == Some(coverage.0) && has_geometry && self.covers != Some(coverage)
    }

    /// Ask for a run over `coverage`. Whether a worker should start now.
    fn request(&mut self, coverage: Coverage) -> bool {
        self.covers = Some(coverage);
        self.run.request()
    }

    /// Forget the outgoing model, and stop its run without owing another: the next
    /// model's run waits for its own capture.
    fn forget_model(&mut self) {
        self.ready_for = None;
        self.covers = None;
        self.report_for = None;
        self.run.abandon();
    }
}

impl App {
    /// The source-property capture of the model on screen has settled, one way
    /// or the other: the audit may run.
    pub(crate) fn audit_capture_settled(&mut self) {
        self.audit.ready_for = Some(self.scene_revision);
    }

    /// Drop everything that describes the outgoing model and stop its run.
    ///
    /// `moved` when the new model is the one on screen opened again: the view and
    /// the finding in it stay then, so that fixing a finding and exporting again
    /// shows whether it is fixed.
    pub(crate) fn reset_audit_for_new_model(&mut self, moved: Option<&Rematch>) {
        self.audit.forget_model();
        self.stop_jobs(JobKind::Audit);
        let (view, focus) = (self.ui.aud.view, self.ui.aud.focus);
        self.ui.aud.reset_for_new_model();
        if let Some(moved) = moved {
            self.ui.aud.view = view;
            self.ui.aud.focus = focus.and_then(|focus| carry_focus(focus, moved));
            self.audit.highlight.follow(self.ui.aud.focus);
        }
    }

    /// Reconcile the audit with the model and profile on screen. Every frame, in
    /// every workspace: the toolbar shows the count from anywhere.
    pub(crate) fn sync_audit(&mut self) {
        let has_geometry = !self.scene_model.is_empty();
        let wanted: Coverage = (self.scene_revision, self.ui.aud.profile_revision);
        if self.audit.wants_run(wanted, has_geometry) && self.audit.request(wanted) {
            self.spawn_audit();
        }

        if self.audit.run.is_slow(ACTIVITY_NOTICE_AFTER) {
            let (card, _) = self.begin_job(
                JobKind::Audit,
                review_localization::tr(keys::app_audit::AUDITING),
            );
            self.audit.run.put_up(card);
        }

        let running = self.audit.run.is_running();
        if self.ui.aud.running != running {
            self.ui.aud.running = running;
            self.redraw.requested = true;
        }

        // Never mid-drag, which would write the file on every frame.
        if !self.drag_in_progress {
            self.keep_audit_profile();
        }
    }

    /// The checking card's Cancel: stop the run in flight and start nothing
    /// until the model or the profile changes. The pair stays covered, so
    /// `wants_run` does not start it again.
    pub(crate) fn audit_cancelled(&mut self) {
        self.audit.run.abandon();
    }

    /// Start a worker for the model and profile on screen.
    ///
    /// When the run fails the pair stays covered, as Opt's does: that is reported
    /// once, and the next profile edit or the next model is a new pair that tries
    /// again. Leaving it uncovered would retry, and report, on every frame.
    fn spawn_audit(&mut self) {
        let model: Arc<ModelData> = Arc::clone(&self.scene_model);
        let extras: Option<Arc<SourceExtras>> = self.scene_extras.clone();
        let profile: Arc<AuditProfile> = Arc::clone(&self.ui.aud.profile);
        let coverage: Coverage = (self.scene_revision, self.ui.aud.profile_revision);
        // Reuse only a report of this same model.
        let reuse = (self.audit.report_for == Some(self.scene_revision))
            .then(|| self.ui.aud.report.clone())
            .flatten();
        let run = self.audit.run.start();
        let threads = std::thread::available_parallelism()
            .map_or(1, |cores| cores.get().saturating_sub(2).max(1));

        let done = {
            let run = run.clone();
            move |result| {
                UserEvent::AuditDone(Box::new(AuditDone {
                    run,
                    coverage,
                    result,
                }))
            }
        };
        let failed = {
            let done = done.clone();
            move |reason| done(Err(reason))
        };
        let audit = move |_: Post<'_>| {
            let _z = prof::zone!("Audit");
            let result = review_audit::run(
                AuditInput {
                    model: &model,
                    extras: extras.as_deref(),
                },
                &profile,
                reuse.as_deref(),
                RunOptions {
                    cancel: Some(&run),
                    threads,
                },
            );
            done(result.map_err(|error| review_labels::audit::explain_audit_error(&error)))
        };
        self.spawn_job(Worker::Thread("model-audit"), audit, failed);
    }

    /// Apply a finished run on the main thread.
    pub(crate) fn handle_audit_done(&mut self, done: AuditDone) {
        let finished = self.audit.run.finish(&done.run);
        if finished.current {
            match done.result {
                Ok(report) => {
                    log::info!(
                        "audited in {:.0} ms ({} B): {} errors, {} warnings, {} info",
                        report.elapsed_ms,
                        report.heap_bytes(),
                        report.summary.failed[2],
                        report.summary.failed[1],
                        report.summary.failed[0],
                    );
                    self.audit.report_for = Some(done.coverage.0);
                    self.ui.aud.report = Some(Arc::new(report));
                }
                // A run that was told to stop is not one: it is not current.
                Err(error) => {
                    log::error!("audit failed: {error}");
                    self.notifications.error(keys::app_audit::failed(error));
                }
            }
        }
        if finished.owed {
            self.spawn_audit();
        }
        if let Some(card) = self.audit.run.card_left_over() {
            self.end_job(card);
        }
        self.request_redraw();
    }

    /// Whether a run is still going — the gate waits for the audit to settle
    /// before it samples memory.
    pub(crate) fn audit_idle(&self) -> bool {
        self.audit.run.is_settled()
    }

    /// Carry out an Aud action the chrome raised.
    pub(crate) fn apply_audit_intent(&mut self, intent: AuditIntent) {
        match intent {
            AuditIntent::SaveProfile => self.save_audit_profile(false),
            AuditIntent::CopyCommand => self.copy_check_command(),
            AuditIntent::LoadProfile => self.load_audit_profile(),
            AuditIntent::SaveReport => self.save_audit_report(),
            AuditIntent::SummaryCopied => self
                .notifications
                .success(review_localization::tr(keys::app_audit::SUMMARY_COPIED).into_owned()),
        }
    }
}

/// The same finding on the next version of the model. A check stays in focus
/// when the object it was narrowed to is gone.
fn carry_focus(focus: AuditFocus, moved: &Rematch) -> Option<AuditFocus> {
    match focus {
        AuditFocus::Rule(rule) => Some(AuditFocus::Rule(rule)),
        AuditFocus::Offender(rule, node) => Some(match moved.node(node) {
            Some(node) => AuditFocus::Offender(rule, node),
            None => AuditFocus::Rule(rule),
        }),
        AuditFocus::Object(node) => moved.node(node).map(AuditFocus::Object),
    }
}

#[cfg(test)]
mod tests {
    use review_audit::{DiagnosticView, RuleId};

    use super::*;
    use crate::test_scene::{Paint, Part, TestScene, part, viewer};

    /// The artist fixes a finding and exports again, so what they were looking at
    /// is still there: the view, and the finding on the object it was on - or the
    /// check, with the object gone. Another model starts over.
    #[test]
    fn a_finding_stays_in_focus_when_its_model_is_opened_again() {
        let scene = TestScene::new("audit_focus");
        let paint = [Paint("Wood", [0.5; 3], None)];
        let named = |name| Part(name, None, "Wood");
        scene.export(&[named("Body"), named("Door")], &paint);
        let mut app = viewer();
        scene.open_in(&mut app);
        let rule = RuleId::NonManifoldEdges;
        let before = part(&app, "Door");
        app.ui.aud.focus = Some(AuditFocus::Offender(rule, before));
        app.ui.aud.view = Some(DiagnosticView::TexelDensity);

        scene.export(&[named("Antenna"), named("Body"), named("Door")], &paint);
        scene.reload_in(&mut app);
        let after = part(&app, "Door");
        assert_ne!(before, after, "or this would prove nothing");
        assert_eq!(app.ui.aud.focus, Some(AuditFocus::Offender(rule, after)));
        assert_eq!(app.ui.aud.view, Some(DiagnosticView::TexelDensity));

        scene.export(&[named("Antenna"), named("Body")], &paint);
        scene.reload_in(&mut app);
        assert_eq!(app.ui.aud.focus, Some(AuditFocus::Rule(rule)));

        scene.open_in(&mut app);
        assert_eq!(app.ui.aud.focus, None);
        assert_eq!(app.ui.aud.view, None);
    }

    /// Nothing runs before the capture has settled for this model, or on a
    /// model with nothing in it; once started, the same pair never runs twice.
    #[test]
    fn a_run_waits_for_the_capture_and_is_never_repeated() {
        let mut audit = AuditSubsystem::default();
        assert!(
            !audit.wants_run((1, 0), true),
            "the capture has not settled"
        );
        audit.ready_for = Some(1);
        assert!(!audit.wants_run((1, 0), false), "an empty model");
        assert!(audit.wants_run((1, 0), true));
        assert!(audit.request((1, 0)), "nothing in flight: start now");
        assert!(!audit.wants_run((1, 0), true), "already covered");
        assert!(
            audit.wants_run((1, 1), true),
            "a profile edit is a new pair"
        );
    }

    /// The checking card's Cancel leaves the model unchecked until the profile
    /// changes, and what the worker still sends is not shown.
    #[test]
    fn a_cancelled_check_waits_for_a_change_to_the_profile() {
        let scene = TestScene::new("audit_cancelled");
        scene.export(
            &[Part("Body", None, "Wood")],
            &[Paint("Wood", [0.5; 3], None)],
        );
        let mut app = viewer();
        scene.open_in(&mut app);
        app.sync_audit();
        let report = app.ui.aud.report.take().expect("the model is checked");

        app.ui.aud.edit_profile(|_| {});
        let (card, _) = app.begin_job(JobKind::Audit, "");
        let coverage = (app.scene_revision, app.ui.aud.profile_revision);
        app.audit.request(coverage);
        let run = app.audit.run.start();
        app.audit.run.put_up(card);

        app.cancel_job(card);
        app.handle_audit_done(AuditDone {
            run,
            coverage,
            result: Ok(AuditReport::clone(&report)),
        });
        app.sync_audit();
        assert!(app.ui.aud.report.is_none() && app.audit_idle());

        app.ui.aud.edit_profile(|_| {});
        app.sync_audit();
        assert!(app.ui.aud.report.is_some());
    }

    /// A new model stops the old one's run, and has one of its own once its capture has
    /// settled.
    #[test]
    fn a_new_model_waits_for_its_own_capture() {
        let mut audit = AuditSubsystem {
            ready_for: Some(1),
            ..Default::default()
        };
        assert!(audit.request((1, 0)));
        let old = audit.run.start();
        audit.forget_model();
        assert!(old.is_cancelled());
        assert!(!audit.wants_run((2, 0), true));
        audit.ready_for = Some(2);
        assert!(audit.wants_run((2, 0), true));
    }
}
