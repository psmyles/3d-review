//! The run report: `--report <file.json>`, or `--report -` for standard output.
//!
//! One document for every command, shaped for a tool that turns a run into
//! results: the counts a step shows (`models`, `done`, `skipped`, `failed`, and
//! each command's own totals) sit flat at the top, beside `ok` - which is the
//! exit status as a field - and every model's own account is an entry in
//! `results`. Field names are ids, never prose; prose is only ever in a
//! `problem` or a `notices` line, already in the reader's language.
//!
//! A run that could read its command line always writes one, even when it
//! stops before the first model (`problem` says why), and a report left at the
//! path by an earlier run is removed first - so a tool reading the file after a
//! run that died part-way finds nothing rather than an earlier answer. A
//! command line refused outright writes none, but still removes that earlier
//! one when the path can be read off it.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub use review_audit::report::figure;
use review_model::Bounds;
use serde_json::{Map, Value, json};

use crate::console;
use crate::keys::batch as k;

/// The report's schema id and version. Fields are only ever added within a
/// version; a change to what one means is a new version.
pub const SCHEMA: &str = "3d-review.cli-report";
pub const VERSION: u32 = 1;

/// What a model came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Done,
    Skipped,
    Failed,
}

impl Status {
    fn id(self) -> &'static str {
        match self {
            Status::Done => "done",
            Status::Skipped => "skipped",
            Status::Failed => "failed",
        }
    }
}

/// One model's entry, as the command fills it in.
pub struct Entry {
    fields: Map<String, Value>,
    notices: Vec<String>,
}

impl Entry {
    pub fn new(file: &str) -> Self {
        let mut fields = Map::new();
        fields.insert("file".into(), json!(file));
        Self {
            fields,
            notices: Vec::new(),
        }
    }

    pub fn set(&mut self, key: &str, value: Value) {
        self.fields.insert(key.into(), value);
    }

    /// Something worth saying that did not stop the model: a warning from the
    /// load or the run, a note on the export.
    pub fn notice(&mut self, text: String) {
        self.notices.push(text);
    }
}

pub struct Report {
    path: Option<PathBuf>,
    /// The program that wrote it and its version, as every report names one.
    generator: String,
    command: &'static str,
    results: Vec<Value>,
    done: usize,
    skipped: usize,
    failed: usize,
    problem: Option<String>,
    totals: Map<String, Value>,
}

/// Whether `path` is what a command line calls standard output. A file of that name
/// is `./-`.
fn is_stdout(path: &Path) -> bool {
    path.as_os_str() == "-"
}

/// Take away a report an earlier run left at `path`, so nobody reads it as this
/// run's. What every run does first - and what a refused command line does
/// instead of running, since it writes no report of its own.
pub fn discard_stale(path: &Path) {
    if !is_stdout(path) && path.is_file() {
        let _ = std::fs::remove_file(path);
    }
}

impl Report {
    pub fn start(path: Option<PathBuf>, generator: String, command: &'static str) -> Self {
        if let Some(path) = &path {
            discard_stale(path);
            if is_stdout(path) {
                console::leave_stdout_to_the_report();
            }
        }
        Self {
            path,
            generator,
            command,
            results: Vec::new(),
            done: 0,
            skipped: 0,
            failed: 0,
            problem: None,
            totals: Map::new(),
        }
    }

    pub fn add(&mut self, status: Status, mut entry: Entry, problem: Option<String>) {
        match status {
            Status::Done => self.done += 1,
            Status::Skipped => self.skipped += 1,
            Status::Failed => self.failed += 1,
        }
        entry.set("status", json!(status.id()));
        if let Some(problem) = problem {
            entry.set("problem", json!(problem));
        }
        let notices = std::mem::take(&mut entry.notices);
        entry.set("notices", json!(notices));
        self.results.push(Value::Object(entry.fields));
    }

    /// Why the run stopped before (or instead of) working on any model.
    pub fn problem(&mut self, text: String) {
        self.problem = Some(text);
    }

    pub fn has_problem(&self) -> bool {
        self.problem.is_some()
    }

    /// How many models came to `status`, so far.
    pub fn count(&self, status: Status) -> usize {
        match status {
            Status::Done => self.done,
            Status::Skipped => self.skipped,
            Status::Failed => self.failed,
        }
    }

    /// A command's own run-wide figure: `written`, `errors`, `triangles`...
    pub fn total(&mut self, key: &str, value: Value) {
        self.totals.insert(key.into(), value);
    }

    /// Write the report, when one was asked for. `false` when it could not be
    /// written, which fails the run: a tool waiting on the file would otherwise
    /// read nothing and be told everything worked.
    pub fn finish(self, ok: bool) -> bool {
        let Some(path) = &self.path else {
            return true;
        };
        let mut document = Map::new();
        document.insert("schema".into(), json!(SCHEMA));
        document.insert("version".into(), json!(VERSION));
        document.insert("generator".into(), json!(self.generator));
        document.insert("created_unix".into(), json!(now_unix()));
        document.insert("command".into(), json!(self.command));
        document.insert("ok".into(), json!(ok));
        document.insert("problem".into(), json!(self.problem));
        document.insert("models".into(), json!(self.results.len()));
        document.insert("done".into(), json!(self.done));
        document.insert("skipped".into(), json!(self.skipped));
        document.insert("failed".into(), json!(self.failed));
        document.extend(self.totals);
        document.insert("results".into(), Value::Array(self.results));

        let written = serde_json::to_string_pretty(&Value::Object(document))
            .map_err(|error| error.to_string())
            .and_then(|json| write(path, &json).map_err(|error| error.to_string()));
        match written {
            Ok(()) => true,
            Err(reason) => {
                console::warn(
                    &k::ReportFailed {
                        file: path.display().to_string(),
                        reason,
                    }
                    .text(),
                );
                false
            }
        }
    }
}

fn write(path: &Path, json: &str) -> std::io::Result<()> {
    if is_stdout(path) {
        let mut out = std::io::stdout().lock();
        writeln!(out, "{json}")?;
        return out.flush();
    }
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    // Replaced rather than overwritten, so a reader never sees half of one.
    review_optimize::write_bytes_replacing(path, json)
}

/// A box as a report gives it: in metres and the file's own axes, since import scales
/// every file to metres and leaves its axes as they are. `null` for an empty one.
pub fn bounds_m(bounds: Option<Bounds>) -> Value {
    let triple = |v: [f32; 3]| json!(v.map(figure));
    bounds
        .filter(|bounds| !bounds.is_empty())
        .map_or(Value::Null, |bounds| {
            json!({
                "min": triple(bounds.min.to_array()),
                "max": triple(bounds.max.to_array()),
                "size": triple(bounds.size().to_array()),
            })
        })
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}
