//! `review3d-cli check`: every model checked against its profile, the way the
//! Aud workspace checks the model it has open.
//!
//! The same engine, the same source-property capture and the same report: each
//! model's entry carries the document the viewer's Save report writes
//! (`3d-review.audit-report`), so a pipeline reads one schema whichever wrote
//! it. The profile is a built-in or a file, and never the viewer's last-used
//! one - a run is what its command line says, on any machine.
//!
//! Or, with `--rules`, Asset Check's (rules format 3, Lookout's
//! `docs/FORMAT.md`): each model's category comes from its extension, then its
//! type from its name and folder, and so its settings and mode, through
//! `asset-rules`, so every checker sorts a file the same way. Rules with an
//! error are refused, and nothing is checked (exit status 2). `--results` writes
//! what it found in Asset Check's results format, version 2, what / why / how
//! included. `--staged` checks the models staged in the current folder's
//! repository, as staged; there, each result is cached against the staged
//! content, its path, the rules and this tool's version, so checking an
//! unchanged commit again is all but instant.
//!
//! A run is two passes. The first, on this thread and in order, works out what
//! each model is checked against - matching it, working out its type's
//! settings, asking the cache - which is cheap. The second loads and audits what is left, a few
//! models at a time: loading a model is one thread's work, so a commit of
//! twenty models is checked in a fraction of the time it takes one after
//! another. Each model's lines are held until it is done and said in the
//! models' order, so the output, the report and the results are the same
//! whichever model finishes first.
//!
//! The audit itself gives no verdict (the viewer's findings are information);
//! `--fail-on` is where a run gets one. A model with findings at that severity
//! or worse is checked - its entry is `done` - but the run exits 1, so a tool
//! that stops on a failed step stops on it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

use asset_rules::Context;
use asset_rules::cache::{Cache, CacheKey};
use asset_rules::git::{Repo, StagedFile};
use asset_rules::results::{FileResult, Finding, MatchedEntry, Results};
use asset_rules::rules::{FileMatch, Matcher, Mode, NoProperties, RulesRepo, SkippedBy};
use review_audit::profile::{Engine, envelope};
use review_audit::report::{ReportSource, to_value};
use review_audit::{AuditInput, AuditProfile, RuleId, RunOptions, Severity};
use review_batch::Common;
use review_batch::console::{self, Bar};
use review_batch::report::{Entry, Report, Status, now_unix};
use review_batch::{inputs, load};
use review_labels::audit::{
    explain_audit_error, finding_line, profile_name, severity, summary_lines,
};
use review_localization::tr;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::args::{AuditArgs, CommandName, FailOn, Judge, ProfileChoice};
use crate::generator;
use crate::keys::cli as k;
use crate::results::{self, ResultsOut, audit_severity, profile_entry, tool, unreadable};
use crate::staged;

/// The most models loaded and audited at once. Each holds a whole model in
/// memory, and past four the audits' own threads have the cores anyway.
const MAX_MODELS_AT_ONCE: usize = 4;

/// The run's exit code: 0 when everything worked and nothing reached
/// `--fail-on`, 2 when Asset Check's rules can't be used, 1 otherwise.
pub(crate) fn run(common: &Common, args: &AuditArgs) -> u8 {
    let bar = Bar::new(common.progress_bar);
    let mut report = Report::start(
        common.report.clone(),
        generator(),
        CommandName::Audit.word(),
    );
    let mut results = ResultsOut::start(args.results.clone());
    let worked = work(common, args, &bar, &mut report, &mut results);
    bar.clear();
    let reached = worked.unwrap_or(false);
    let ok = worked.is_ok() && !report.has_problem() && report.failed() == 0 && !reached;
    // Both are written, whatever the other did.
    let results_written = results.finish();
    let report_written = report.finish(ok && results_written);
    match worked {
        Err(RulesRefused) => 2,
        Ok(_) => u8::from(!(report_written && results_written && ok)),
    }
}

/// Asset Check's rules couldn't be used: they couldn't be read, or they have an
/// error. Nothing was checked.
#[derive(Clone, Copy)]
struct RulesRefused;

/// One model to check: where its content is, and how lines and results name
/// it.
struct Subject {
    /// The path as reached, or the repository path of a staged model.
    label: String,
    source: Source,
}

enum Source {
    File(PathBuf),
    /// Staged in the run's repository: read through it, and cached by its
    /// blob.
    Staged(StagedFile),
}

/// What each model is judged against.
enum Judging<'a> {
    Profile {
        profile: Arc<AuditProfile>,
    },
    Rules {
        rules: &'a RulesRepo,
        matcher: Matcher<'a>,
        /// Each type's profile, worked out once: by category and type (`None`:
        /// no type, the category's defaults).
        profiles: HashMap<(String, Option<String>), Arc<AuditProfile>>,
    },
}

/// What working out each model's rules needs.
struct Run<'a> {
    judging: Judging<'a>,
    /// The repository the current folder is in, and its branch.
    ctx: Context,
    /// The repository a `--staged` run reads, and its cache.
    staged: Option<(Repo, Cache)>,
}

/// What the run has found so far, over every model.
struct Tally {
    fail_on: FailOn,
    /// Failing checks per severity, `[Info, Warning, Error]`.
    found: [u32; 3],
    done: usize,
    /// Models with a finding at `--fail-on` or worse.
    flagged: usize,
}

/// Check every model; whether any finding, a model's or the run's, reached
/// `--fail-on`, or that the rules couldn't be used.
fn work(
    common: &Common,
    args: &AuditArgs,
    bar: &Bar,
    report: &mut Report,
    results: &mut ResultsOut,
) -> Result<bool, RulesRefused> {
    report.total(
        "fail_on",
        json!(match args.fail_on {
            FailOn::At(severity) => Some(severity),
            FailOn::Never => None,
        }),
    );
    // Asking git costs two processes, so only a run that names models by their
    // repository path, or records the branch, asks.
    let ctx = if matches!(args.judge, Judge::Rules(_)) || args.results.is_some() || args.staged {
        crate::rules::context()
    } else {
        Context::default()
    };
    let loaded = match &args.judge {
        Judge::Rules(path) => {
            report.total("profile", Value::Null);
            report.total("rules", json!(path.display().to_string()));
            match load_rules(path, ctx.branch.clone(), report, results) {
                Some(rules) => Some(rules),
                None => return Err(RulesRefused),
            }
        }
        Judge::Profile(_) => None,
    };
    let (judging, opening, too_old) = match (&args.judge, &loaded) {
        (Judge::Profile(choice), _) => {
            let id = match choice {
                ProfileChoice::Builtin(engine) => engine.as_str().to_owned(),
                ProfileChoice::File(path) => path.display().to_string(),
            };
            report.total("profile", json!(id));
            let (profile, digest) = match resolve_profile(choice) {
                Ok(resolved) => resolved,
                Err(problem) => {
                    console::warn(&problem);
                    report.problem(problem);
                    return Ok(false);
                }
            };
            results.begin_bare(digest, ctx.branch.clone());
            let opening = Opening::Profile(profile_name(&profile));
            let profile = Arc::new(profile);
            (Judging::Profile { profile }, opening, None)
        }
        (Judge::Rules(path), Some(rules)) => {
            let commit = Repo::discover(rules.dir())
                .and_then(|repo| repo.head())
                .ok()
                .flatten();
            let mut header = Results::new(tool(), rules, commit, ctx.branch.clone());
            let too_old = rules.too_old(&tool());
            header.findings.extend(too_old.clone());
            results.begin(header);
            let judging = Judging::Rules {
                rules,
                matcher: rules.matcher(),
                profiles: HashMap::new(),
            };
            (judging, Opening::Rules(path.display().to_string()), too_old)
        }
        (Judge::Rules(_), None) => unreachable!("rules that didn't load returned above"),
    };

    let mut run = Run {
        judging,
        ctx,
        staged: None,
    };
    let subjects: Vec<Subject> = if args.staged {
        let staged = match staged::gather() {
            Ok(staged) => staged,
            Err(problem) => {
                console::warn(&problem);
                report.problem(problem);
                return Ok(false);
            }
        };
        report.expect(staged.models.len());
        let subjects = staged
            .models
            .into_iter()
            .map(|file| Subject {
                label: file.path.clone(),
                source: Source::Staged(file),
            })
            .collect();
        // The rules' context is the staged repository's.
        run.ctx = staged.repo.context().unwrap_or(run.ctx);
        let cache = Cache::open(&staged.repo);
        // Entries nobody has used for a month. Nothing depends on this.
        let _ = cache.prune();
        run.staged = Some((staged.repo, cache));
        subjects
    } else {
        inputs::gather(common, report)
            .into_iter()
            .map(|model| Subject {
                label: model.label(),
                source: Source::File(model.path),
            })
            .collect()
    };

    let count = subjects.len();
    if count > 0 {
        console::say(&match opening {
            Opening::Profile(name) => k::AuditStart {
                count: count as f64,
                profile: name,
            }
            .text(),
            Opening::Rules(file) => k::AuditStartRules {
                count: count as f64,
                file,
            }
            .text(),
        });
    } else if args.staged {
        console::say(&tr(k::STAGED_NONE));
    }
    // A finding about the run - this tool older than the rules ask - fails it
    // at --fail-on as any model's finding would, models or none. It is the
    // results' to record; the report counts models.
    let run_reached = too_old.as_ref().is_some_and(|finding| {
        say_finding("", finding);
        reaches(args.fail_on, audit_severity(finding.severity))
    });

    // The first pass: what each model is checked against.
    let rules_mode = matches!(run.judging, Judging::Rules { .. });
    let mut outcomes: Vec<Option<Outcome>> = Vec::with_capacity(count);
    let mut jobs = Vec::new();
    for (index, subject) in subjects.iter().enumerate() {
        match verdict(&mut run, subject) {
            Verdict::Check {
                profile,
                entry,
                key,
            } => {
                outcomes.push(None);
                jobs.push(Job {
                    index,
                    profile,
                    file: entry,
                    key,
                });
            }
            decided => outcomes.push(Some(Outcome::decided(decided, subject, rules_mode))),
        }
    }

    // The second: load and audit the rest, saying each model in order as soon
    // as it and every model before it is done.
    let mut tally = Tally {
        fail_on: args.fail_on,
        found: [0; 3],
        done: 0,
        flagged: 0,
    };
    let cores = std::thread::available_parallelism().map_or(1, |cores| cores.get());
    let workers = jobs.len().min(MAX_MODELS_AT_ONCE).min((cores / 4).max(1));
    // Two cores left free, as the viewer leaves them, shared by the models
    // being audited at once.
    let threads = (cores.saturating_sub(2) / workers.max(1)).max(1);
    let staged = run.staged.as_ref();
    let mut said = 0;
    let mut finished = outcomes.iter().filter(|outcome| outcome.is_some()).count();
    let mut say_ready = |outcomes: &mut [Option<Outcome>]| {
        while let Some(outcome) = outcomes.get_mut(said).and_then(Option::take) {
            let subject = &subjects[said];
            console::heading(&format!("[{}/{count}] {}", said + 1, subject.label));
            outcome.record(&mut tally, report, results);
            said += 1;
        }
    };
    say_ready(&mut outcomes);
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        let (sender, receiver) = mpsc::channel();
        for _ in 0..workers {
            let sender = sender.clone();
            let (jobs, subjects, next) = (&jobs, &subjects, &next);
            scope.spawn(move || {
                while let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let subject = &subjects[job.index];
                    let outcome = check(job, subject, staged, threads, rules_mode);
                    if sender.send((job.index, outcome)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(sender);
        bar.set(finished as f32 / count.max(1) as f32);
        for (index, outcome) in receiver {
            outcomes[index] = Some(outcome);
            finished += 1;
            bar.set(finished as f32 / count as f32);
            say_ready(&mut outcomes);
        }
    });

    if count > 0 {
        console::say(
            &k::AuditDone {
                done: tally.done as f64,
                failed: report.failed() as f64,
            }
            .text(),
        );
    }
    if let FailOn::At(least) = args.fail_on
        && tally.flagged > 0
    {
        console::warn(
            &k::AuditFlagged {
                count: tally.flagged as f64,
                severity: tr(severity(least)).into_owned(),
            }
            .text(),
        );
    }
    report.total("flagged", json!(tally.flagged));
    report.total("errors", json!(tally.found[Severity::Error.index()]));
    report.total("warnings", json!(tally.found[Severity::Warning.index()]));
    report.total("infos", json!(tally.found[Severity::Info.index()]));
    Ok(tally.flagged > 0 || run_reached)
}

/// Loads Asset Check's rules at `path`, refusing them, saying why, when they
/// can't be read or have an error. Rules too new to read can still say what to
/// update, in the results.
fn load_rules(
    path: &Path,
    branch: Option<String>,
    report: &mut Report,
    results: &mut ResultsOut,
) -> Option<RulesRepo> {
    let rules = match RulesRepo::load(path) {
        Ok(rules) => rules,
        Err(error) => {
            let problem = k::RulesUnreadable {
                file: path.display().to_string(),
                reason: error.error.to_string(),
            }
            .text();
            console::warn(&problem);
            report.problem(problem);
            if let Some(finding) = error.too_old(&tool()) {
                say_finding("", &finding);
                let digest = std::fs::read(path)
                    .map(|bytes| sha256(&bytes))
                    .unwrap_or_default();
                results.begin_bare(digest, branch);
                results.run_finding(finding);
            }
            return None;
        }
    };
    let errors = rules.errors(&[review_audit::rule::catalog()]);
    if errors.is_empty() {
        return Some(rules);
    }
    let problem = k::rules_refused(path.display().to_string());
    console::warn(&problem);
    for error in &errors {
        console::warn(&format!("  {error}"));
    }
    report.problem(problem);
    None
}

/// What the run's first line names: the profile, or the rules file.
enum Opening {
    Profile(String),
    Rules(String),
}

/// Whether a finding at `severity` fails a run that fails on `fail_on`.
fn reaches(fail_on: FailOn, severity: Severity) -> bool {
    match fail_on {
        FailOn::At(least) => severity >= least,
        FailOn::Never => false,
    }
}

/// A finding said in a line or two: its severity and what, then how.
fn say_finding(indent: &str, finding: &Finding) {
    for line in finding_lines(indent, finding) {
        line.say();
    }
}

fn finding_lines(indent: &str, finding: &Finding) -> [Line; 2] {
    let line = k::AuditFinding {
        severity: tr(severity(audit_severity(finding.severity))).into_owned(),
        text: finding.what.clone(),
    }
    .text();
    [
        Line::Warn(format!("{indent}{line}")),
        Line::Warn(format!("{indent}{}", finding.how)),
    ]
}

/// The profile `--profile` names, and the digest results record it by: the
/// file's, or a built-in's saved form.
fn resolve_profile(choice: &ProfileChoice) -> Result<(AuditProfile, String), String> {
    match choice {
        ProfileChoice::Builtin(engine) => {
            let profile = AuditProfile::builtin(*engine);
            let saved = envelope::to_json(&profile).unwrap_or_default();
            Ok((profile, sha256(saved.as_bytes())))
        }
        ProfileChoice::File(path) => {
            let unreadable = |reason: String| {
                k::AuditProfileUnreadable {
                    file: path.display().to_string(),
                    reason,
                }
                .text()
            };
            let bytes = std::fs::read(path).map_err(|error| unreadable(error.to_string()))?;
            let json = String::from_utf8_lossy(&bytes);
            let profile = envelope::from_json(&json)
                .map_err(|error| unreadable(explain_audit_error(&error)))?;
            warn_passed_over(path, &json);
            Ok((profile, sha256(&bytes)))
        }
    }
}

/// `sha256:<hex>`, as `asset-rules` writes a digest.
fn sha256(bytes: &[u8]) -> String {
    let hex: String = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("sha256:{hex}")
}

/// What one model is checked against, once its rules are worked out.
enum Verdict {
    /// Check it against this profile; `entry` is its results entry so far.
    Check {
        profile: Arc<AuditProfile>,
        entry: FileResult,
        /// Where a `--staged` run caches it.
        key: Option<CacheKey>,
    },
    /// Already decided: the cache has it.
    Decided { entry: FileResult, cached: bool },
    /// Not this tool's to check (another checker's, or no category's): why.
    LeftOut(String),
}

/// A model the second pass loads and audits.
struct Job {
    /// Its place among the run's models.
    index: usize,
    profile: Arc<AuditProfile>,
    /// Its results entry so far: path, type, profile and stage.
    file: FileResult,
    key: Option<CacheKey>,
}

/// One line held back until its model's turn to be said.
enum Line {
    /// A result, on standard output.
    Say(String),
    /// A problem, on standard error.
    Warn(String),
}

impl Line {
    fn say(&self) {
        match self {
            Line::Say(text) => console::say(text),
            Line::Warn(text) => console::warn(text),
        }
    }
}

/// What one model came to: what to say about it, and what to record.
struct Outcome {
    lines: Vec<Line>,
    /// Its report entry, everything but the counts the run's tally adds.
    entry: Entry,
    end: End,
}

enum End {
    /// Checked, or decided without a check; its results entry is complete.
    Done(FileResult),
    /// It could not be checked: its results entry so far, and why.
    Failed(FileResult, String),
    /// Not this tool's to check: why.
    LeftOut(String),
}

impl Outcome {
    fn new(label: &str) -> Self {
        Self {
            lines: Vec::new(),
            entry: Entry::new(label),
            end: End::LeftOut(String::new()),
        }
    }

    fn say(&mut self, text: String) {
        self.lines.push(Line::Say(format!("  {text}")));
    }

    /// The outcome of a model the first pass already decided.
    fn decided(verdict: Verdict, subject: &Subject, rules_mode: bool) -> Self {
        let mut outcome = Outcome::new(&subject.label);
        match verdict {
            Verdict::LeftOut(reason) => {
                outcome.say(reason.clone());
                outcome.end = End::LeftOut(reason);
            }
            Verdict::Decided {
                entry: file,
                cached,
            } => {
                if rules_mode {
                    outcome.describe(&file);
                }
                if cached {
                    outcome.say(tr(k::AUDIT_CACHED).into_owned());
                    outcome.entry.set("cached", json!(true));
                    // The lines a fresh check prints, from what the cache kept.
                    for finding in &file.findings {
                        outcome.say(cached_line(finding));
                    }
                } else {
                    for finding in &file.findings {
                        outcome.lines.extend(finding_lines("  ", finding));
                    }
                }
                outcome.end = End::Done(file);
            }
            Verdict::Check { .. } => unreachable!("a model to check is the second pass's"),
        }
        outcome
    }

    /// It could not be checked: say so, and end there.
    fn fail(&mut self, subject: &Subject, file: FileResult, problem: String) {
        self.lines.push(Line::Warn(format!(
            "  {}",
            k::AuditFailed {
                file: subject.label.clone(),
                problem: problem.clone()
            }
            .text()
        )));
        self.end = End::Failed(file, problem);
    }

    /// Say the type the rules gave a model and why, or that it gets its
    /// category's defaults, and the later types it also meets; and record them
    /// in its report entry.
    fn describe(&mut self, file: &FileResult) {
        let why: Vec<String> = file.matched.iter().map(MatchedEntry::describe).collect();
        self.entry.set("category", json!(file.category));
        self.entry.set("type", json!(file.kind));
        self.entry.set("matched", json!(why));
        self.entry.set("also_matches", json!(file.also_matches));
        self.entry.set("mode", json!(file.mode));
        let Some(mode) = file.mode else {
            return;
        };
        self.say(match &file.kind {
            Some(kind) => k::AuditCheckedAs {
                kind: kind.clone(),
                why: why.join("; "),
            }
            .text(),
            None => {
                let id = file.category.as_deref().unwrap_or_default();
                let name = review_audit::rule::catalog()
                    .category(id)
                    .map_or_else(|| id.to_owned(), |category| category.name.clone());
                k::audit_checked_defaults(name)
            }
        });
        if mode == Mode::Enforce {
            self.say(tr(k::AUDIT_ENFORCED).into_owned());
        }
        if !file.also_matches.is_empty() {
            self.say(k::audit_also_meets(file.also_matches.join(", ")));
        }
    }

    /// Say it, and record it in the tally, the report and the results.
    fn record(self, tally: &mut Tally, report: &mut Report, results: &mut ResultsOut) {
        for line in &self.lines {
            line.say();
        }
        let mut entry = self.entry;
        match self.end {
            End::Done(file) => {
                tally.add(&mut entry, &file.findings);
                report.add(Status::Done, entry, None);
                results.file(file);
            }
            End::Failed(file, problem) => {
                results.file(unreadable(file, problem.clone()));
                report.add(Status::Failed, entry, Some(problem));
            }
            End::LeftOut(reason) => report.add(Status::Skipped, entry, Some(reason)),
        }
    }
}

/// A cached finding as [`summary_lines`] would have listed it.
fn cached_line(finding: &Finding) -> String {
    let level = audit_severity(finding.severity);
    match RuleId::from_wire(&finding.rule) {
        Some(rule) => {
            let found = finding
                .measured
                .as_ref()
                .and_then(|measured| measured.get("total"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            finding_line(rule, level, found)
        }
        None => k::AuditFinding {
            severity: tr(severity(level)).into_owned(),
            text: finding.title.clone(),
        }
        .text(),
    }
}

impl Tally {
    /// Count a checked model's findings into its report entry and the run's
    /// totals, and flag it if any reaches `--fail-on`.
    fn add(&mut self, entry: &mut Entry, findings: &[Finding]) {
        let mut counts = [0u32; 3];
        let mut worst: Option<Severity> = None;
        for finding in findings {
            let level = audit_severity(finding.severity);
            counts[level.index()] += 1;
            worst = worst.max(Some(level));
        }
        for level in Severity::ALL {
            self.found[level.index()] += counts[level.index()];
        }
        let reached = worst.is_some_and(|worst| reaches(self.fail_on, worst));
        self.flagged += usize::from(reached);
        self.done += 1;
        entry.set("flagged", json!(reached));
        entry.set("worst", json!(worst));
        entry.set("errors", json!(counts[Severity::Error.index()]));
        entry.set("warnings", json!(counts[Severity::Warning.index()]));
        entry.set("infos", json!(counts[Severity::Info.index()]));
    }
}

/// Load and audit one model: the second pass's work, on a worker thread.
/// `threads` is this audit's share of the cores.
fn check(
    job: &Job,
    subject: &Subject,
    staged: Option<&(Repo, Cache)>,
    threads: usize,
    rules_mode: bool,
) -> Outcome {
    let mut outcome = Outcome::new(&subject.label);
    if rules_mode {
        outcome.describe(&job.file);
    }
    let failed = |mut outcome: Outcome, problem: String| {
        outcome.fail(subject, job.file.clone(), problem);
        outcome
    };

    // The content: the file, or what is staged of it. A temporary copy is
    // removed when `_copy` goes, after the load.
    let content = match (&subject.source, staged) {
        (Source::File(path), _) => Ok((path.clone(), None)),
        (Source::Staged(file), Some((repo, _))) => repo
            .content(file)
            .map(|checked| (checked.path().to_path_buf(), Some(checked)))
            .map_err(|error| k::staged_unreadable(error.to_string())),
        (Source::Staged(_), None) => unreachable!("a staged model comes with its repository"),
    };
    let (path, _copy) = match content {
        Ok(content) => content,
        Err(problem) => return failed(outcome, problem),
    };
    let loaded = match load::load(&path, &|_| {}) {
        Ok(loaded) => loaded,
        Err(problem) => return failed(outcome, problem),
    };
    for warning in &loaded.warnings {
        outcome
            .lines
            .push(Line::Warn(format!("  {}", k::warning(warning.clone()))));
        outcome.entry.notice(warning.clone());
    }

    let profile = &job.profile;
    let audit = review_audit::run(
        AuditInput {
            model: &loaded.model,
            extras: loaded.extras.as_ref(),
        },
        profile,
        None,
        RunOptions {
            cancel: None,
            threads,
        },
    );
    let audit = match audit {
        Ok(audit) => audit,
        Err(error) => return failed(outcome, explain_audit_error(&error)),
    };
    let document = to_value(
        &audit,
        &loaded.model,
        loaded.extras.as_ref(),
        profile,
        &ReportSource {
            file: subject.label.clone(),
            generator: generator(),
            created_unix: now_unix(),
        },
    );
    let document = match document {
        Ok(document) => document,
        Err(error) => return failed(outcome, explain_audit_error(&error)),
    };

    for line in summary_lines(&audit) {
        outcome.say(line);
    }
    let mut file = job.file.clone();
    file.findings = results::findings(&audit, &loaded.model, profile);
    if let (Some(key), Some((_, cache))) = (&job.key, staged) {
        // A cache that cannot be written costs the next run time, not this
        // one its answer.
        let _ = cache.put(key, &file);
    }
    outcome.entry.set("passed", json!(audit.summary.passed));
    outcome
        .entry
        .set("not_evaluated", json!(audit.summary.not_evaluated));
    outcome.entry.set("audit", document);
    outcome.end = End::Done(file);
    outcome
}

/// Work out what `subject` is checked against: its profile, or why it is not
/// checked - and, in a `--staged` run, whether the cache already has it.
fn verdict(run: &mut Run<'_>, subject: &Subject) -> Verdict {
    let path = results_path(&run.ctx, subject);
    let (rules, matcher, profiles) = match &mut run.judging {
        Judging::Profile { profile } => {
            return Verdict::Check {
                profile: profile.clone(),
                entry: profile_entry(path),
                key: None,
            };
        }
        Judging::Rules {
            rules,
            matcher,
            profiles,
        } => (*rules, &*matcher, profiles),
    };
    // A staged model is matched by its repository path; one on the line by
    // where it is, which the context makes repository-relative.
    let asset = match &subject.source {
        Source::Staged(file) => run.ctx.asset(Path::new(&file.path)),
        Source::File(file) => run
            .ctx
            .asset(&std::path::absolute(file).unwrap_or_else(|_| file.clone())),
    };
    let matched = match matcher.match_file(&asset, &mut NoProperties) {
        FileMatch::NoCategory => return Verdict::LeftOut(tr(k::AUDIT_IGNORED).into_owned()),
        FileMatch::Skipped {
            by: SkippedBy::Check,
            ..
        } => return Verdict::LeftOut(tr(k::AUDIT_NOT_IN_CHECK).into_owned()),
        FileMatch::Skipped { by, .. } => {
            return Verdict::LeftOut(k::audit_skipped_labelled(by.describe(&rules.project)));
        }
        FileMatch::Checked(matched) => matched,
    };
    let category = matched.category;
    if category.checker != crate::args::PROGRAM {
        return Verdict::LeftOut(
            k::AuditOtherTool {
                category: category.category.clone(),
                checker: category.checker.clone(),
            }
            .text(),
        );
    }
    let entry = FileResult::checked(path, &matched);
    let kind = matched.kind.map(|kind| kind.name.clone());
    let profile = profiles
        .entry((category.category.clone(), kind.clone()))
        .or_insert_with(|| {
            let name = kind.unwrap_or_else(|| category.category.clone());
            let base = Engine::from_set(category.set.as_deref());
            Arc::new(AuditProfile::from_settings(name, base, &matched.settings()))
        })
        .clone();

    let key = match (&subject.source, &run.staged) {
        (Source::Staged(file), Some((_, cache))) => {
            let key = CacheKey::new(&file.path, &file.blob, rules.digest(), &tool());
            if let Some(cached) = cache.get(&key) {
                return Verdict::Decided {
                    entry: cached,
                    cached: true,
                };
            }
            Some(key)
        }
        _ => None,
    };
    Verdict::Check {
        profile,
        entry,
        key,
    }
}

/// Says what an audit profile sets that this tool can't use - a rule it
/// doesn't have, a value of the wrong kind or out of range - which it passed
/// over for the defaults.
fn warn_passed_over(path: &Path, json: &str) {
    let problems = envelope::problems(json);
    if problems.is_empty() {
        return;
    }
    console::warn(&k::audit_passed_over(path.display().to_string()));
    for problem in problems {
        console::warn(&format!("  {problem}"));
    }
}

/// How results name a model: by its repository path, with `/` separators, or
/// - outside the repository - by the path it was reached by.
fn results_path(ctx: &Context, subject: &Subject) -> String {
    match &subject.source {
        Source::Staged(file) => file.path.clone(),
        Source::File(path) => {
            let absolute = std::path::absolute(path).unwrap_or_else(|_| path.clone());
            ctx.repo_path(&absolute)
                .unwrap_or_else(|| subject.label.replace('\\', "/"))
        }
    }
}
