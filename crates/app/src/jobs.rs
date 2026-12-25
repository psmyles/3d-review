//! The work done beside the viewer: starting it, and the Working card each job has.
//!
//! **A card belongs to a job.** Its Cancel only names the card, so the card has to say
//! what it stands for: [`App::begin_job`] is the one way to put one up, and asks for a
//! [`JobKind`], which [`App::cancel_job`] has an answer for or does not compile.
//!
//! **A job ends in one event, whatever happens to it** ([`App::spawn_job`]): the thread
//! that could not be started and the work that panicked end in the same event as the
//! work that failed, with the reason in it. So one handler takes the card down, says
//! what went wrong and starts what was waiting.
//!
//! The jobs without a card - a file dialog, the update check, installing the command
//! line tool - are not here: each is one thing at a time, and says itself how it went.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};

use review_localization::Key;
use review_model::CancelToken;
use review_ui::ActivityId;

use crate::events::UserEvent;
use crate::{App, keys, prof};

/// What a Working card stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JobKind {
    /// Reading the files of an open request (`loading/parse.rs`).
    Read,
    /// Measuring the model once it is on screen, under the card its files were read
    /// under (`loading/measure.rs`).
    Measure,
    /// Finding and decoding the textures the model names (`imported_textures.rs`).
    ModelTextures,
    /// Decoding one texture, imported or changed on disk (`texture_manager.rs`).
    Texture,
    /// A run of the Opt stack (`opt/process.rs`).
    Optimize,
    /// Writing an export (`opt/export.rs`).
    Export,
    /// Checking the model (`audit/mod.rs`).
    Audit,
}

impl JobKind {
    /// What is said when its Cancel is clicked. An export says it itself when it lands,
    /// since it can have replaced its files by the time the click reaches it.
    fn cancelled(self) -> Option<Key> {
        match self {
            JobKind::Read => Some(keys::app_notifications::LOAD_CANCELLED),
            JobKind::Measure => Some(keys::app_notifications::MEASURING_CANCELLED),
            JobKind::ModelTextures => Some(keys::app_notifications::MODEL_TEXTURES_CANCELLED),
            JobKind::Texture => Some(keys::app_notifications::TEXTURE_CANCELLED),
            JobKind::Optimize => Some(keys::app_notifications::OPTIMIZATION_CANCELLED),
            JobKind::Export => None,
            JobKind::Audit => Some(keys::app_audit::CANCELLED),
        }
    }
}

/// The jobs whose cards are up.
#[derive(Debug, Default)]
pub(crate) struct Jobs {
    running: Vec<Job>,
}

#[derive(Debug)]
struct Job {
    card: ActivityId,
    kind: JobKind,
    /// What the job's token reads: moved to stop it.
    stop: Arc<AtomicU64>,
}

impl Jobs {
    /// Take the job of `card` off the list and tell it to stop. What it was, or `None`
    /// if it has ended.
    fn stop(&mut self, card: ActivityId) -> Option<JobKind> {
        let at = self.running.iter().position(|job| job.card == card)?;
        let job = self.running.swap_remove(at);
        job.stop.fetch_add(1, Ordering::Relaxed);
        Some(job.kind)
    }

    /// The job of `card` goes on as another kind.
    pub(crate) fn becomes(&mut self, card: ActivityId, kind: JobKind) {
        if let Some(job) = self.running.iter_mut().find(|job| job.card == card) {
            job.kind = kind;
        }
    }

    /// How many jobs of `kind` have a card up.
    #[cfg(test)]
    pub(crate) fn count(&self, kind: JobKind) -> usize {
        self.running.iter().filter(|job| job.kind == kind).count()
    }
}

/// Where a job runs.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Worker {
    /// On a thread of its own, by this name.
    Thread(&'static str),
    /// On the next free one of the texture decode threads.
    Decoder,
}

/// How a job says something on the way: an event for [`App::handle_event`].
pub(crate) type Post<'a> = &'a (dyn Fn(UserEvent) + Sync);

impl App {
    /// Put up the card of a new job, and give the token that tells the job it has been
    /// stopped. A run of which only the newest counts is told through its own instead
    /// ([`crate::latest_run`]), and has a card only once it takes long.
    pub(crate) fn begin_job(
        &mut self,
        kind: JobKind,
        title: impl Into<String>,
    ) -> (ActivityId, CancelToken) {
        let card = self.notifications.begin_activity(title);
        let stop = Arc::new(AtomicU64::new(0));
        let token = CancelToken::new(Arc::clone(&stop), 0);
        self.jobs.running.push(Job { card, kind, stop });
        self.redraw.requested = true;
        (card, token)
    }

    /// The job of `card` has ended: take the card down. One that was stopped has none
    /// any more, and ending it does nothing.
    pub(crate) fn end_job(&mut self, card: ActivityId) {
        self.jobs.running.retain(|job| job.card != card);
        self.notifications.end_activity(card);
    }

    /// Stop every job of `kind`, whose work nothing waits for any more, and take their
    /// cards down.
    pub(crate) fn stop_jobs(&mut self, kind: JobKind) {
        let stopped = self.jobs.running.extract_if(.., |job| job.kind == kind);
        for job in stopped {
            job.stop.fetch_add(1, Ordering::Relaxed);
            self.notifications.end_activity(job.card);
        }
    }

    /// A Working card's Cancel: stop its job, take the card down, and say so.
    pub(crate) fn cancel_job(&mut self, card: ActivityId) {
        self.notifications.end_activity(card);
        self.request_redraw();
        // It can have ended between the click and now.
        let Some(kind) = self.jobs.stop(card) else {
            return;
        };
        log::info!("{kind:?} job cancelled");
        match kind {
            JobKind::Read => self.stop_reading(),
            // The model stays, with what nothing can do without: its worker makes the
            // capture and the pick index in any case, and leaves out the rest.
            JobKind::Measure => {}
            JobKind::ModelTextures => self.gate_textures_abandoned(),
            JobKind::Texture => self.textures.forget_decode(card),
            JobKind::Optimize => self.opt_run_cancelled(),
            // Followed until it lands, since it may still replace its files.
            JobKind::Export => {}
            JobKind::Audit => self.audit_cancelled(),
        }
        if let Some(words) = kind.cancelled() {
            self.notifications.info(review_localization::tr(words));
        }
    }

    /// Do `work` on `worker`, and hand the event it ends in to [`Self::handle_event`],
    /// along with any it posts on the way.
    ///
    /// `failed` makes that event out of the reason there is none: no thread could be
    /// started for the work, or it panicked. (In a release build a panic that is not in
    /// an import or a decode ends the viewer, `docs/ARCHITECTURE.md`, Platform decisions
    /// D24.)
    ///
    /// Without an event loop, in a test, the work is done here and now.
    pub(crate) fn spawn_job<W, F>(&mut self, worker: Worker, work: W, failed: F)
    where
        W: FnOnce(Post<'_>) -> UserEvent + Send + 'static,
        F: FnOnce(String) -> UserEvent + Clone + Send + 'static,
    {
        let Some(proxy) = self.proxy.clone() else {
            let (post, posted) = mpsc::channel();
            let last = outcome(work, &|event| drop(post.send(event)), failed);
            for event in posted.try_iter().chain([last]) {
                self.handle_event(event);
            }
            return;
        };
        let not_started = failed.clone();
        let job = move || {
            // A send failure only means that the event loop has exited.
            let post = |event| drop(proxy.send_event(event));
            post(outcome(work, &post, failed));
        };
        let started = match worker {
            Worker::Thread(name) => std::thread::Builder::new()
                .name(name.to_owned())
                .spawn(move || {
                    prof::thread_name(name);
                    job();
                })
                .map(drop)
                .map_err(|error| error.to_string()),
            Worker::Decoder => self.textures.workers.submit(Box::new(job)),
        };
        if let Err(reason) = started {
            log::error!("could not start a worker ({worker:?}): {reason}");
            self.handle_event(not_started(reason));
        }
    }
}

/// The event `work` ends in, or the one `failed` makes of its panic.
fn outcome(
    work: impl FnOnce(Post<'_>) -> UserEvent,
    post: Post<'_>,
    failed: impl FnOnce(String) -> UserEvent,
) -> UserEvent {
    // Nothing the work was in the middle of is looked at again: it owns what it uses,
    // but for the job's token.
    catch_unwind(AssertUnwindSafe(|| work(post))).unwrap_or_else(|panic| {
        let words = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied());
        failed(words.unwrap_or("panicked").to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two exports, or a load and an Opt run, can go at once: a click stops the one
    /// whose card it was on.
    #[test]
    fn a_cancel_stops_the_job_of_its_card_alone() {
        let mut app = App::default();
        for kind in [
            JobKind::Read,
            JobKind::Measure,
            JobKind::ModelTextures,
            JobKind::Texture,
            JobKind::Optimize,
            JobKind::Export,
            JobKind::Audit,
        ] {
            let (first, first_job) = app.begin_job(kind, "");
            let (other, other_job) = app.begin_job(JobKind::Export, "");
            app.cancel_job(first);
            assert!(first_job.is_cancelled(), "{kind:?}");
            assert!(!other_job.is_cancelled(), "{kind:?}");
            app.end_job(other);
            assert!(app.jobs.running.is_empty(), "{kind:?}");
        }
    }

    /// The click can reach a job that has just ended, whose place another has taken.
    #[test]
    fn a_cancel_that_comes_too_late_stops_nothing() {
        let mut app = App::default();
        let (ended, _) = app.begin_job(JobKind::Read, "");
        app.end_job(ended);
        let (_, next) = app.begin_job(JobKind::Read, "");
        app.cancel_job(ended);
        assert!(!next.is_cancelled());
        assert_eq!(app.jobs.count(JobKind::Read), 1);
    }

    #[test]
    fn stopping_a_kind_of_job_leaves_the_others_running() {
        let mut app = App::default();
        let (_, texture) = app.begin_job(JobKind::Texture, "");
        let (_, another) = app.begin_job(JobKind::Texture, "");
        let (_, export) = app.begin_job(JobKind::Export, "");
        app.stop_jobs(JobKind::Texture);
        assert!(texture.is_cancelled() && another.is_cancelled());
        assert!(!export.is_cancelled());
        assert_eq!(app.jobs.count(JobKind::Texture), 0);
        assert_eq!(app.jobs.count(JobKind::Export), 1);
    }

    /// Work that panics ends in the event that says so, with the reason in it, and
    /// what it had posted by then arrives first.
    #[test]
    fn work_that_panics_ends_in_its_failure() {
        let said = Arc::new(std::sync::Mutex::new(Vec::new()));
        let post = {
            let said = Arc::clone(&said);
            move |_| said.lock().expect("one thread").push("posted".to_owned())
        };
        let failed = {
            let said = Arc::clone(&said);
            move |reason: String| {
                said.lock().expect("one thread").push(reason);
                UserEvent::LogUpdated
            }
        };
        let level = 3;
        let work = move |post: Post<'_>| {
            post(UserEvent::LogUpdated);
            panic!("no level {level}");
        };
        outcome(work, &post, failed);
        assert_eq!(*said.lock().expect("one thread"), ["posted", "no level 3"]);
    }
}
