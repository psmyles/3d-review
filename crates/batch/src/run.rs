//! One command's run over its models, from the report started to the exit status.
//!
//! A command says what it does to one model, and [`Run`] does the rest of what
//! `docs/cli.md` promises for it: a model that fails costs only itself, what is
//! said about it comes out together and in the models' order and is in the report
//! too, and the exit status is the verdict on the whole.
//!
//! Several models are worked on at once, since loading one is a single thread's
//! work. How many is bounded by how big they are, so a folder of scans cannot
//! fill the memory a folder of props never comes near. The model whose turn it is
//! prints as it goes, so a long one shows what it is doing; what the others have
//! to say waits for their turn.

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Condvar, Mutex, PoisonError, mpsc};

use review_import::gltf::separate_files;
use serde_json::Value;

use crate::Common;
use crate::console::{self, Bar};
use crate::inputs::{self, Model};
use crate::keys::batch as k;
use crate::report::{Entry, Report, Status};

/// The most models worked on at once, whatever their size. Measured on 14 cores:
/// six small ones at once are done five to six times as fast as one by one, and
/// eight no faster, while the heavier operations use every core for one model.
const MOST_AT_ONCE: usize = 6;

/// The most that is worked on at once, by the size of the models' files. An
/// optimize holds up to about 25 times its model's file in memory and a load up
/// to 15 times (measured over `assets/test_models`), so this keeps a run around
/// 4 GB. A bigger model is worked on alone.
const MOST_BYTES_AT_ONCE: u64 = 160 << 20;

/// How a run went, as its exit status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// Everything asked for was done.
    Worked = 0,
    /// Something was not.
    Failed = 1,
    /// The command line, or the rules it names, can't be followed: nothing ran.
    Refused = 2,
}

impl From<Exit> for ExitCode {
    fn from(exit: Exit) -> Self {
        Self::from(exit as u8)
    }
}

/// Why a model was left where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stopped {
    /// There was nothing to do, which is no failure: why.
    Skipped(String),
    /// What went wrong.
    Failed(String),
}

impl From<String> for Stopped {
    fn from(problem: String) -> Self {
        Self::Failed(problem)
    }
}

/// What the runner has to know of a command.
pub struct Command {
    /// Its word, as the report gives it.
    pub word: &'static str,
    /// The line that says a model did not work, from the model and the problem.
    pub failed: fn(String, String) -> String,
}

/// One model of a run, and what its command has ready for it.
pub struct Job<T> {
    /// The model as its heading and its report entry name it.
    pub label: String,
    /// The bytes its work starts from; 0 when it is settled already and only has
    /// to say so.
    pub size: u64,
    pub with: T,
}

impl<T> Job<T> {
    pub fn new(model: &Model, with: T) -> Self {
        Self {
            label: model.label(),
            size: model_size(&model.path),
            with,
        }
    }
}

/// The size a model counts as in a run: its file, and the ones a glTF keeps its
/// buffers in, which is where nearly all of it is then. One that cannot be read
/// counts as next to nothing, which is what finding that out costs.
pub fn model_size(path: &Path) -> u64 {
    let size = |path: &Path| std::fs::metadata(path).map_or(0, |file| file.len());
    let buffers = if inputs::is_gltf(path) {
        separate_files(path)
    } else {
        Vec::new()
    };
    let folder = path.parent().unwrap_or(Path::new(""));
    let beside: u64 = buffers.iter().map(|file| size(&folder.join(file))).sum();
    (size(path) + beside).max(1)
}

/// One command's run.
pub struct Run {
    command: Command,
    bar: Bar,
    /// How much of the run is over before the first model's turn, `0.0..=1.0`.
    ahead: f32,
    report: Report,
    refused: bool,
}

impl Run {
    /// Start a run, taking away the report an earlier one left. `generator` is the
    /// program and its version, as the report names what wrote it.
    pub fn start(common: &Common, generator: String, command: Command) -> Self {
        Self {
            bar: Bar::new(common.progress_bar),
            ahead: 0.0,
            report: Report::start(common.report.clone(), generator, command.word),
            command,
            refused: false,
        }
    }

    /// The models the command line names, every argument that cannot be used said
    /// and recorded (see [`inputs::gather`]).
    pub fn models(&mut self, common: &Common) -> Vec<Model> {
        inputs::gather(common, &mut self.report)
    }

    /// A model that never got as far as being worked on.
    pub fn unusable(&mut self, label: &str, problem: String) {
        console::warn(&(self.command.failed)(label.to_owned(), problem.clone()));
        self.report
            .add(Status::Failed, Entry::new(label), Some(problem));
    }

    /// Why the run stops before any model is worked on: said, and recorded.
    pub fn stop(&mut self, problem: String) {
        console::warn(&problem);
        self.report.problem(problem);
    }

    /// The same, for something the command line named that can't be followed at
    /// all, which is the exit status of a command line that can't.
    pub fn refuse(&mut self, problem: String) {
        self.stop(problem);
        self.refused = true;
    }

    /// A run-wide figure of the command's own: `written`, `errors`...
    pub fn total(&mut self, key: &str, value: Value) {
        self.report.total(key, value);
    }

    /// How many models came to `status`, so far.
    pub fn count(&self, status: Status) -> usize {
        self.report.count(status)
    }

    /// How far through the whole run it is before the first model's turn, for one that
    /// has something to do for all of them first.
    pub fn ahead(&mut self, fraction: f32) {
        self.ahead = fraction;
        self.bar.set(fraction);
    }

    /// How far through the models it is, `0.0..=1.0`.
    fn through(&self, fraction: f32) {
        self.bar.set(self.ahead + (1.0 - self.ahead) * fraction);
    }

    /// Work on every model of `jobs`: `work` on a thread of its own for each, and
    /// `landed` here, in the models' order, with what it came to.
    ///
    /// A model whose work panics fails like any other. What it had half made is
    /// gone with it, and nothing it wrote to is shared: a file goes in place only
    /// once it is whole.
    pub fn each<T: Sync, R: Send>(
        &mut self,
        jobs: &[Job<T>],
        work: impl Fn(&T, &Turn<'_>) -> Result<R, Stopped> + Sync,
        mut landed: impl FnMut(&T, Result<R, &Stopped>),
    ) {
        let Some(first) = jobs.first() else {
            return;
        };
        let count = jobs.len();
        let to_do = jobs.iter().filter(|job| job.size > 0).count();
        let cores = std::thread::available_parallelism().map_or(1, |cores| cores.get());
        let workers = to_do.min(MOST_AT_ONCE).min(cores / 2).max(1);
        // Two cores are left free, as the viewer leaves them.
        let threads = (cores.saturating_sub(2) / workers).max(1);

        let queue = Queue::default();
        let (sender, receiver) = mpsc::channel();
        std::thread::scope(|scope| {
            for _ in 0..workers {
                let (sender, queue, work) = (sender.clone(), &queue, &work);
                scope.spawn(move || {
                    while let Some(index) = queue.start(jobs) {
                        let job = &jobs[index];
                        // A closed channel means the run is over, and this
                        // thread's work with it.
                        let send = |said| {
                            let _ = sender.send((index, Message::Said(said)));
                        };
                        let turn = Turn::new(&job.label, threads, &send);
                        let came_to = caught(|| work(&job.with, &turn));
                        queue.finish(job.size);
                        let entry = turn.entry.into_inner();
                        let _ = sender.send((index, Message::Done(entry, came_to)));
                    }
                });
            }
            // The last sender goes with the last worker, which ends the loop below.
            drop(sender);

            let mut waiting: Vec<Waiting<R>> = jobs.iter().map(|_| Waiting::default()).collect();
            let mut turn = 0;
            heading(turn, count, first);
            for (index, message) in receiver {
                match message {
                    Message::Said(Said::Line(line)) if index == turn => line.print(),
                    Message::Said(Said::Line(line)) => waiting[index].lines.push(line),
                    Message::Said(Said::Progress(fraction)) => waiting[index].fraction = fraction,
                    Message::Done(entry, came_to) => {
                        waiting[index].fraction = 1.0;
                        waiting[index].done = Some((entry, came_to));
                    }
                }
                let through: f32 = waiting.iter().map(|model| model.fraction).sum();
                self.through(through / count as f32);
                while let Some((entry, came_to)) =
                    waiting.get_mut(turn).and_then(|model| model.done.take())
                {
                    self.land(&jobs[turn], entry, came_to, &mut landed);
                    turn += 1;
                    if let Some(next) = jobs.get(turn) {
                        heading(turn, count, next);
                        for line in waiting[turn].lines.drain(..) {
                            line.print();
                        }
                    }
                }
            }
        });
    }

    /// The same for models that something else works on, one after the other: `follow`
    /// hears what comes of each, and passes on what there is to say of it.
    pub fn follow<T>(
        &mut self,
        jobs: &[Job<T>],
        mut follow: impl FnMut(&T, &Turn<'_>) -> Result<(), Stopped>,
    ) {
        let count = jobs.len();
        for (index, job) in jobs.iter().enumerate() {
            heading(index, count, job);
            let through = |fraction| self.through((index as f32 + fraction) / count as f32);
            let send = |said| match said {
                Said::Line(line) => line.print(),
                Said::Progress(fraction) => through(fraction),
            };
            let turn = Turn::new(&job.label, 1, &send);
            let came_to = follow(&job.with, &turn);
            through(1.0);
            let entry = turn.entry.into_inner();
            self.land(job, entry, came_to, &mut |_, _| {});
        }
    }

    /// Say how a model ended, record it, and hand it to the command.
    fn land<T, R>(
        &mut self,
        job: &Job<T>,
        entry: Entry,
        came_to: Result<R, Stopped>,
        landed: &mut impl FnMut(&T, Result<R, &Stopped>),
    ) {
        let (status, problem) = match &came_to {
            Ok(_) => (Status::Done, None),
            Err(Stopped::Skipped(reason)) => {
                Line::Say(reason.clone()).print();
                (Status::Skipped, Some(reason.clone()))
            }
            Err(Stopped::Failed(problem)) => {
                Line::Warn((self.command.failed)(job.label.clone(), problem.clone())).print();
                (Status::Failed, Some(problem.clone()))
            }
        };
        match came_to {
            Ok(done) => landed(&job.with, Ok(done)),
            Err(stopped) => landed(&job.with, Err(&stopped)),
        }
        self.report.add(status, entry, problem);
    }

    /// End the run: the bar down, the report written, and how it went. `ok` is the
    /// command's own verdict, on top of every model having worked.
    pub fn finish(self, ok: bool) -> Exit {
        self.bar.clear();
        let ok = ok && !self.report.has_problem() && self.report.count(Status::Failed) == 0;
        let written = self.report.finish(ok);
        match (self.refused, ok && written) {
            (true, _) => Exit::Refused,
            (false, true) => Exit::Worked,
            (false, false) => Exit::Failed,
        }
    }
}

/// One model's turn: what its work says and records, from whichever thread it runs
/// on.
pub struct Turn<'a> {
    entry: RefCell<Entry>,
    /// This model's share of the cores, for work that is told how many threads to
    /// use.
    pub threads: usize,
    /// The last whole percent sent.
    percent: Cell<u32>,
    send: &'a dyn Fn(Said),
}

impl<'a> Turn<'a> {
    fn new(label: &str, threads: usize, send: &'a dyn Fn(Said)) -> Self {
        Self {
            entry: RefCell::new(Entry::new(label)),
            threads,
            percent: Cell::new(0),
            send,
        }
    }

    /// A line of results.
    pub fn say(&self, text: String) {
        (self.send)(Said::Line(Line::Say(text)));
    }

    /// Something that did not stop the model, and that someone should know: said on
    /// standard error, and one of its notices in the report.
    pub fn warn(&self, text: String) {
        (self.send)(Said::Line(Line::Warn(k::warning(text.clone()))));
        self.entry.borrow_mut().notice(text);
    }

    /// Something worth knowing that is not a problem: one of its notices too.
    pub fn note(&self, text: String) {
        (self.send)(Said::Line(Line::Say(k::note(text.clone()))));
        self.entry.borrow_mut().notice(text);
    }

    /// A field of the model's entry in the report.
    pub fn set(&self, key: &str, value: Value) {
        self.entry.borrow_mut().set(key, value);
    }

    /// How far through the model, `0.0..=1.0`.
    pub fn progress(&self, fraction: f32) {
        let percent = (fraction.clamp(0.0, 1.0) * 100.0) as u32;
        if percent > self.percent.get() {
            self.percent.set(percent);
            (self.send)(Said::Progress(fraction));
        }
    }
}

/// What a model's work sends to the thread that prints.
enum Said {
    Line(Line),
    Progress(f32),
}

/// One line under a model's heading.
enum Line {
    /// A result, on standard output.
    Say(String),
    /// A problem, on standard error.
    Warn(String),
}

impl Line {
    fn print(&self) {
        match self {
            Line::Say(text) => console::say(&format!("  {text}")),
            Line::Warn(text) => console::warn(&format!("  {text}")),
        }
    }
}

enum Message<R> {
    Said(Said),
    Done(Entry, Result<R, Stopped>),
}

/// What is held of a model until its turn.
struct Waiting<R> {
    lines: Vec<Line>,
    fraction: f32,
    done: Option<(Entry, Result<R, Stopped>)>,
}

impl<R> Default for Waiting<R> {
    fn default() -> Self {
        Self {
            lines: Vec::new(),
            fraction: 0.0,
            done: None,
        }
    }
}

fn heading<T>(index: usize, count: usize, job: &Job<T>) {
    console::heading(&format!("[{}/{count}] {}", index + 1, job.label));
}

/// What `work` on a model comes to, a panic in it being one more way to fail.
pub fn caught<R>(work: impl FnOnce() -> Result<R, Stopped>) -> Result<R, Stopped> {
    catch_unwind(AssertUnwindSafe(work))
        .unwrap_or_else(|payload| Err(Stopped::Failed(k::fault(fault(payload.as_ref())))))
}

/// What a panic said, as far as it can be read back.
fn fault(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_default()
}

/// The models still to be started, and how much is being worked on.
#[derive(Default)]
struct Queue {
    working: Mutex<Working>,
    /// A model was finished, so there may be room for the next.
    room: Condvar,
}

#[derive(Default)]
struct Working {
    next: usize,
    models: usize,
    bytes: u64,
}

impl Queue {
    /// The next model, once there is room for it, or `None` when every one has been
    /// started. Strictly in order: a smaller one let past a model that has to wait
    /// would only have its lines held until that one is done.
    fn start<T>(&self, jobs: &[Job<T>]) -> Option<usize> {
        let mut working = self.working.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            let index = working.next;
            let size = jobs.get(index)?.size;
            if working.models == 0 || working.bytes.saturating_add(size) <= MOST_BYTES_AT_ONCE {
                working.next += 1;
                working.models += 1;
                working.bytes += size;
                return Some(index);
            }
            working = self
                .room
                .wait(working)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn finish(&self, size: u64) {
        let mut working = self.working.lock().unwrap_or_else(PoisonError::into_inner);
        working.models -= 1;
        working.bytes -= size;
        drop(working);
        self.room.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::time::Duration;

    use super::*;
    use crate::console::BarMode;

    fn run() -> Run {
        let common = Common {
            inputs: Vec::new(),
            files_from: None,
            ending: None,
            recurse: false,
            report: None,
            progress_bar: BarMode::Off,
        };
        Run::start(
            &common,
            String::new(),
            Command {
                word: "test",
                failed: |file, problem| format!("{file}: {problem}"),
            },
        )
    }

    fn jobs(sizes: &[u64]) -> Vec<Job<usize>> {
        sizes
            .iter()
            .enumerate()
            .map(|(index, &size)| Job {
                label: format!("{index}.fbx"),
                size,
                with: index,
            })
            .collect()
    }

    /// A `.gltf` is a small file beside the one its geometry is in.
    #[test]
    fn a_gltf_counts_with_its_buffers() {
        let folder = std::env::temp_dir().join(format!("review-batch-size-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("data")).expect("folder");
        let model = folder.join("rock.gltf");
        let json = br#"{"buffers":[{"uri":"data/rock.bin"}]}"#;
        std::fs::write(&model, json).expect("file");
        std::fs::write(folder.join("data/rock.bin"), [0; 5000]).expect("file");
        assert_eq!(model_size(&model), json.len() as u64 + 5000);
        assert_eq!(model_size(&folder.join("gone.gltf")), 1);
        std::fs::remove_dir_all(&folder).expect("removed");
    }

    /// The first model takes the longest, and still lands first.
    #[test]
    fn models_land_in_their_order_whichever_is_done_first() {
        let mut order = Vec::new();
        run().each(
            &jobs(&[1; 8]),
            |&index, _| {
                std::thread::sleep(Duration::from_millis(8 * (8 - index as u64)));
                Ok(index)
            },
            |_, done| order.push(done.expect("done")),
        );
        assert_eq!(order, [0, 1, 2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn a_model_that_panics_fails_and_the_rest_are_done() {
        let mut run = run();
        let mut landed = Vec::new();
        run.each(
            &jobs(&[1; 4]),
            |&index, _| {
                assert!(index != 1, "no second model");
                match index {
                    2 => Err(Stopped::Skipped("nothing to do".to_owned())),
                    3 => Err("no such mesh".to_owned().into()),
                    _ => Ok(()),
                }
            },
            |&index, done| landed.push((index, done.map_err(Clone::clone))),
        );
        assert_eq!(landed[0], (0, Ok(())));
        assert!(
            matches!(&landed[1].1, Err(Stopped::Failed(problem)) if problem.contains("no second model")),
            "{landed:?}"
        );
        assert!(matches!(landed[2].1, Err(Stopped::Skipped(_))));
        assert_eq!(landed[3].1, Err(Stopped::Failed("no such mesh".to_owned())));
        assert_eq!(
            run.count(Status::Failed),
            2,
            "a skipped model is no failure"
        );
        assert_eq!(run.finish(true), Exit::Failed);
    }

    /// Big models wait for one another, one over the whole budget runs alone, and
    /// every one of them is started all the same.
    #[test]
    fn what_is_worked_on_at_once_stays_within_the_budget() {
        let sizes = [
            MOST_BYTES_AT_ONCE / 2,
            MOST_BYTES_AT_ONCE / 2,
            MOST_BYTES_AT_ONCE / 2,
            MOST_BYTES_AT_ONCE * 3,
            MOST_BYTES_AT_ONCE / 4,
            0,
        ];
        let (bytes, most) = (AtomicU64::new(0), AtomicU64::new(0));
        let (alone, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
        run().each(
            &jobs(&sizes),
            |&index, _| {
                let size = sizes[index];
                let now = bytes.fetch_add(size, Ordering::SeqCst) + size;
                if size > MOST_BYTES_AT_ONCE {
                    alone.store(usize::from(now == size), Ordering::SeqCst);
                } else {
                    most.fetch_max(now, Ordering::SeqCst);
                }
                std::thread::sleep(Duration::from_millis(20));
                bytes.fetch_sub(size, Ordering::SeqCst);
                Ok(())
            },
            |_, _| {
                done.fetch_add(1, Ordering::SeqCst);
            },
        );
        assert!(most.into_inner() <= MOST_BYTES_AT_ONCE);
        assert_eq!(alone.into_inner(), 1, "the oversized one had company");
        assert_eq!(done.into_inner(), sizes.len());
    }
}
