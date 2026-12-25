//! Background runs of which only the newest counts: the Opt workspace's, and the
//! audit's.
//!
//! A drag on a setting asks for a run every frame, and each is out of date as soon as
//! the next one is asked for. So one worker runs at a time. A request made meanwhile
//! tells it to stop and is remembered as owed, and when the worker ends one more run is
//! started, with the settings as they are by then. That takes no timer, and a slow run
//! can never take the place of a newer one: a run is wanted for as long as its
//! [`CancelToken`] is live, which is both what its worker checks on the way and what
//! its result is checked by when it lands.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use review_model::CancelToken;
use review_ui::ActivityId;

/// Where the runs of one kind have got to.
#[derive(Debug, Default)]
pub(crate) struct LatestRun {
    /// The number of the newest request, which every run's token reads.
    newest: Arc<AtomicU64>,
    /// A worker is on a run, wanted or not.
    running: bool,
    /// A request came while the worker was busy, so one more run is owed.
    owed: bool,
    /// When the run began, until it has a card or was told to stop: a card must not go
    /// up for a worker that is only still winding down.
    since: Option<Instant>,
    /// The card saying that a run is taking a while.
    card: Option<ActivityId>,
}

/// What a worker ending its run means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Finished {
    /// The run answers the newest request, so its result is shown.
    pub(crate) current: bool,
    /// A request came while it ran: start one more.
    pub(crate) owed: bool,
}

impl LatestRun {
    /// Ask for a run, which stops the one going on. Whether to start it now: if not,
    /// the worker is busy, and [`Self::finish`] says when it is time.
    pub(crate) fn request(&mut self) -> bool {
        self.newest.fetch_add(1, Ordering::Relaxed);
        self.owed = true;
        !self.running
    }

    /// A worker is starting on the newest request: the token it carries.
    pub(crate) fn start(&mut self) -> CancelToken {
        self.running = true;
        self.owed = false;
        self.since = Some(Instant::now());
        CancelToken::new(
            Arc::clone(&self.newest),
            self.newest.load(Ordering::Relaxed),
        )
    }

    /// The worker that carried `run` has ended.
    pub(crate) fn finish(&mut self, run: &CancelToken) -> Finished {
        self.running = false;
        self.since = None;
        Finished {
            current: !run.is_cancelled(),
            owed: self.owed,
        }
    }

    /// Stop the run going on, and owe none in its place: its card was cancelled, or the
    /// model it was about is gone. Returns the card there was, for the caller to end.
    pub(crate) fn abandon(&mut self) -> Option<ActivityId> {
        self.newest.fetch_add(1, Ordering::Relaxed);
        self.owed = false;
        self.since = None;
        self.card.take()
    }

    /// Whether a worker is on a run.
    pub(crate) fn is_running(&self) -> bool {
        self.running
    }

    /// Whether nothing is running and nothing is owed.
    pub(crate) fn is_settled(&self) -> bool {
        !self.running && !self.owed
    }

    /// The card, if one is up.
    pub(crate) fn card(&self) -> Option<ActivityId> {
        self.card
    }

    /// Whether to put a card up: the run has taken `patience` and has none.
    pub(crate) fn is_slow(&self, patience: Duration) -> bool {
        self.card.is_none() && self.since.is_some_and(|since| since.elapsed() >= patience)
    }

    /// `card` is up for this run.
    pub(crate) fn put_up(&mut self, card: ActivityId) {
        self.card = Some(card);
    }

    /// The card to end once a result has landed: none while another run has already
    /// followed, which takes the card over, so that it does not blink through a drag.
    pub(crate) fn card_left_over(&mut self) -> Option<ActivityId> {
        if self.running { None } else { self.card.take() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card() -> ActivityId {
        review_ui::Notifications::default().begin_activity("")
    }

    /// Edits during a run coalesce: the run is told to stop, its result is dropped, and
    /// exactly one more is owed.
    #[test]
    fn requests_during_a_run_come_to_one_more() {
        let mut runs = LatestRun::default();
        assert!(runs.request(), "nothing is running: start now");
        let first = runs.start();
        assert!(!runs.request(), "the worker is busy: wait");
        assert!(!runs.request());
        assert!(first.is_cancelled());
        assert_eq!(
            runs.finish(&first),
            Finished {
                current: false,
                owed: true
            }
        );

        let second = runs.start();
        assert_eq!(
            runs.finish(&second),
            Finished {
                current: true,
                owed: false
            }
        );
        assert!(runs.is_settled());
    }

    /// What was abandoned is neither shown nor run again, and the next request waits for
    /// the worker still winding down rather than starting a second one beside it.
    #[test]
    fn an_abandoned_run_is_not_replaced() {
        let mut runs = LatestRun::default();
        runs.request();
        let run = runs.start();
        runs.request();
        runs.abandon();
        assert!(run.is_cancelled() && runs.is_running());
        assert!(!runs.request(), "its worker has not ended yet");
        runs.abandon();
        assert_eq!(
            runs.finish(&run),
            Finished {
                current: false,
                owed: false
            }
        );
    }

    /// A card goes up once, for a run that takes long, and not for one that was told to
    /// stop: its worker can take a moment to notice.
    #[test]
    fn a_card_goes_up_for_a_slow_run_that_is_still_wanted() {
        let mut runs = LatestRun::default();
        assert!(!runs.is_slow(Duration::ZERO), "nothing is running");
        runs.request();
        runs.start();
        assert!(!runs.is_slow(Duration::from_secs(60)));
        assert!(runs.is_slow(Duration::ZERO));
        let up = card();
        runs.put_up(up);
        assert!(!runs.is_slow(Duration::ZERO), "it has one");
        assert_eq!(runs.abandon(), Some(up));
        assert!(!runs.is_slow(Duration::ZERO), "it was told to stop");
    }

    /// A drag stops run after run, and the card stays up through all of them.
    #[test]
    fn a_card_is_kept_for_the_run_that_follows() {
        let mut runs = LatestRun::default();
        runs.request();
        let first = runs.start();
        let up = card();
        runs.put_up(up);
        runs.request();
        assert!(runs.finish(&first).owed);
        let second = runs.start();
        assert_eq!(runs.card_left_over(), None);
        runs.finish(&second);
        assert_eq!(runs.card_left_over(), Some(up));
    }
}
