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
//! settings, asking the cache - which is cheap. The second loads and audits what
//! is left, a few models at a time (`review_batch::run`).
//!
//! The audit itself gives no verdict (the viewer's findings are information);
//! `--fail-on` is where a run gets one. A model with findings at that severity
//! or worse is checked - its entry is `done` - but the run exits 1, so a tool
//! that stops on a failed step stops on it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use asset_rules::Context;
use asset_rules::cache::{Cache, CacheKey};
use asset_rules::git::Repo;
use asset_rules::results::{FileResult, Finding, MatchedEntry, Results};
use asset_rules::rules::{FileMatch, Matcher, Mode, NoProperties, RulesRepo, SkippedBy};
use review_audit::profile::{Engine, envelope};
use review_audit::report::{ReportSource, to_value};
use review_audit::{AuditInput, AuditProfile, RuleId, RunOptions, Severity};
use review_batch::report::{Status, now_unix};
use review_batch::run::{Job, Run, Stopped, Turn, model_size};
use review_batch::{Common, console, load};
use review_labels::audit::{
    explain_audit_error, finding_line, profile_name, severity, summary_lines,
};
use review_localization::{Key, tr};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::args::ModelCommand;
use crate::args::options::{Options, nothing, options, output, value, word, word_or};
use crate::args::values::path;
use crate::generator;
use crate::keys::cli as k;
use crate::results::{self, ResultsOut, audit_severity, profile_entry, tool, unreadable};
use crate::staged::{self, StagedModel};

/// How much of a model's progress its load is; the audit is the rest.
const LOADED: f32 = 0.7;

options! {
    pub(crate) struct CheckOptions(k::HELP_OPTIONS) {
        profile: Option<ProfileChoice> =
            "--profile",
            word_or(
                &[
                    ("unity", ProfileChoice::Builtin(Engine::Unity)),
                    ("unreal", ProfileChoice::Builtin(Engine::Unreal)),
                    ("generic", ProfileChoice::Builtin(Engine::Generic)),
                ],
                k::HELP_VALUE_FILE,
                // A file that happens to be called `unity` is reached as `./unity`.
                |name, given| path(name, given).map(ProfileChoice::File),
            ),
            k::HELP_OPTION_PROFILE;
        /// Asset Check's `rules.json`, which picks each model's profile and mode from
        /// its name, its folder and the branch.
        rules: Option<PathBuf> =
            "--rules", value(k::HELP_VALUE_RULES, path), k::HELP_OPTION_RULES;
        fail_on: Option<FailOn> =
            "--fail-on",
            word(&[
                ("error", FailOn::At(Severity::Error)),
                ("warning", FailOn::At(Severity::Warning)),
                ("info", FailOn::At(Severity::Info)),
                ("never", FailOn::Never),
            ]),
            k::HELP_OPTION_FAIL_ON;
        /// Asset Check's results file.
        results: Option<PathBuf> =
            "--results", output(k::HELP_VALUE_FILE), k::HELP_OPTION_RESULTS;
        /// The models staged in the current folder's repository, instead of models
        /// named on the line.
        staged: bool = "--staged", nothing(), k::HELP_OPTION_STAGED;
    }
}

/// `--profile`: the one profile every model is checked against.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ProfileChoice {
    Builtin(Engine),
    File(PathBuf),
}

/// `--fail-on`: the least severe finding that fails the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FailOn {
    At(Severity),
    Never,
}

#[derive(Debug, Default)]
pub(crate) struct Check(CheckOptions);

impl Check {
    fn fail_on(&self) -> FailOn {
        // Asset Check's convention (AC10): a run fails on a warning, which is also
        // where its results open the window for the artist.
        let default = match self.0.rules {
            Some(_) => Severity::Warning,
            None => Severity::Error,
        };
        self.0.fail_on.unwrap_or(FailOn::At(default))
    }
}

impl ModelCommand for Check {
    const WORD: &'static str = "check";
    const SUMMARY: Key = k::HELP_COMMAND_AUDIT;
    const USAGE: &'static [Key] = &[k::HELP_USAGE_AUDIT];
    const FAILED: fn(String, String) -> String =
        |file, problem| k::AuditFailed { file, problem }.text();

    fn groups(&mut self) -> Vec<&mut dyn Options> {
        vec![&mut self.0]
    }

    fn names_models(&self) -> bool {
        self.0.staged
    }

    fn check(&self, models: bool) -> Result<(), String> {
        if self.0.staged && models {
            return Err(tr(k::USAGE_STAGED_AND_MODELS).into_owned());
        }
        // Each model's profile comes from the rules, so a second source of one is a
        // contradiction, not a default to override.
        if self.0.rules.is_some() && self.0.profile.is_some() {
            return Err(tr(k::USAGE_RULES_AND_PROFILE).into_owned());
        }
        Ok(())
    }

    /// The run worked when nothing reached `--fail-on` either, and is refused when
    /// Asset Check's rules can't be used.
    fn run(&self, common: &Common, run: &mut Run) -> Result<bool, String> {
        let mut results = ResultsOut::start(self.0.results.clone());
        let reached = self.work(common, run, &mut results);
        // Both are written, whatever the other did.
        let written = results.finish();
        Ok(written && !reached)
    }
}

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
    /// blobs.
    Staged(StagedModel),
}

impl Subject {
    /// The size it counts as in the run. A staged model's working file stands in
    /// for what is staged of it, which is the same but for a partly staged one.
    fn size(&self, staged: Option<&(Repo, Cache)>) -> u64 {
        match (&self.source, staged) {
            (Source::Staged(model), Some((repo, _))) => {
                model_size(&repo.root().join(&model.file.path))
            }
            (Source::Staged(model), None) => model_size(Path::new(&model.file.path)),
            (Source::File(path), _) => model_size(path),
        }
    }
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
struct Sorting<'a> {
    judging: Judging<'a>,
    /// The repository the current folder is in, and its branch.
    ctx: Context,
    /// The repository a `--staged` run reads, and its cache.
    staged: Option<(Repo, Cache)>,
}

impl Check {
    /// Check every model; whether any finding, a model's or the run's, reached
    /// `--fail-on`.
    fn work(&self, common: &Common, run: &mut Run, results: &mut ResultsOut) -> bool {
        let fail_on = self.fail_on();
        run.total(
            "fail_on",
            json!(match fail_on {
                FailOn::At(severity) => Some(severity),
                FailOn::Never => None,
            }),
        );
        // Asking git costs two processes, so only a run that names models by their
        // repository path, or records the branch, asks.
        let options = &self.0;
        let ctx = if options.rules.is_some() || options.results.is_some() || options.staged {
            crate::rules::context()
        } else {
            Context::default()
        };
        let loaded = match &options.rules {
            Some(path) => {
                run.total("profile", Value::Null);
                run.total("rules", json!(path.display().to_string()));
                match load_rules(path, ctx.branch.clone(), run, results) {
                    Some(rules) => Some((path, rules)),
                    None => return false,
                }
            }
            None => None,
        };
        let (judging, opening, too_old) = match &loaded {
            None => {
                let generic = ProfileChoice::Builtin(Engine::Generic);
                let choice = options.profile.as_ref().unwrap_or(&generic);
                let id = match choice {
                    ProfileChoice::Builtin(engine) => engine.as_str().to_owned(),
                    ProfileChoice::File(path) => path.display().to_string(),
                };
                run.total("profile", json!(id));
                let (profile, digest) = match resolve_profile(choice) {
                    Ok(resolved) => resolved,
                    Err(problem) => {
                        run.stop(problem);
                        return false;
                    }
                };
                results.begin_bare(digest, ctx.branch.clone());
                let opening = Opening::Profile(profile_name(&profile));
                let profile = Arc::new(profile);
                (Judging::Profile { profile }, opening, None)
            }
            Some((path, rules)) => {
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
        };

        let mut sorting = Sorting {
            judging,
            ctx,
            staged: None,
        };
        let subjects: Vec<Subject> = if options.staged {
            let staged = match staged::gather() {
                Ok(staged) => staged,
                Err(problem) => {
                    run.stop(problem);
                    return false;
                }
            };
            run.expect(staged.models.len());
            let subjects = staged
                .models
                .into_iter()
                .map(|model| Subject {
                    label: model.file.path.clone(),
                    source: Source::Staged(model),
                })
                .collect();
            // The rules' context is the staged repository's.
            sorting.ctx = staged.repo.context().unwrap_or(sorting.ctx);
            let cache = Cache::open(&staged.repo);
            // Entries nobody has used for a month. Nothing depends on this.
            let _ = cache.prune();
            sorting.staged = Some((staged.repo, cache));
            subjects
        } else {
            run.models(common)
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
        } else if options.staged {
            console::say(&tr(k::STAGED_NONE));
        }
        // A finding about the run - this tool older than the rules ask - fails it
        // at --fail-on as any model's finding would, models or none. It is the
        // results' to record; the report counts models.
        let run_reached = too_old.as_ref().is_some_and(|finding| {
            say_finding(finding);
            reaches(fail_on, audit_severity(finding.severity))
        });

        let jobs: Vec<Job<(Subject, Verdict)>> = subjects
            .into_iter()
            .map(|subject| {
                let verdict = verdict(&mut sorting, &subject);
                Job {
                    label: subject.label.clone(),
                    size: match verdict {
                        Verdict::Check { .. } => subject.size(sorting.staged.as_ref()),
                        Verdict::Cached(_) | Verdict::LeftOut(_) => 0,
                    },
                    with: (subject, verdict),
                }
            })
            .collect();
        let checking = Checking {
            fail_on,
            staged: sorting.staged.as_ref(),
            rules_mode: matches!(sorting.judging, Judging::Rules { .. }),
        };
        // Failing checks per severity, and the models with one at --fail-on or worse.
        let mut found = [0u32; 3];
        let mut flagged = 0usize;
        run.each(
            &jobs,
            |(subject, verdict), turn| checking.model(subject, verdict, turn),
            |(_, verdict), checked| match (checked, verdict) {
                (Ok(file), _) => {
                    let counts = counts(&file.findings);
                    for (found, count) in found.iter_mut().zip(counts) {
                        *found += count;
                    }
                    flagged += usize::from(flags(fail_on, counts));
                    results.file(file);
                }
                (Err(Stopped::Failed(problem)), Verdict::Check { entry, .. }) => {
                    results.file(unreadable(entry.clone(), problem.clone()));
                }
                _ => {}
            },
        );

        if count > 0 {
            console::say(
                &k::AuditDone {
                    done: run.count(Status::Done) as f64,
                    failed: run.count(Status::Failed) as f64,
                }
                .text(),
            );
        }
        if let FailOn::At(least) = fail_on
            && flagged > 0
        {
            console::warn(
                &k::AuditFlagged {
                    count: flagged as f64,
                    severity: tr(severity(least)).into_owned(),
                }
                .text(),
            );
        }
        run.total("flagged", json!(flagged));
        run.total("errors", json!(found[Severity::Error.index()]));
        run.total("warnings", json!(found[Severity::Warning.index()]));
        run.total("infos", json!(found[Severity::Info.index()]));
        flagged > 0 || run_reached
    }
}

/// Loads Asset Check's rules at `path`, refusing them, saying why, when they
/// can't be read or have an error. Rules too new to read can still say what to
/// update, in the results.
fn load_rules(
    path: &Path,
    branch: Option<String>,
    run: &mut Run,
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
            run.refuse(problem);
            if let Some(finding) = error.too_old(&tool()) {
                say_finding(&finding);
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
    run.refuse(k::rules_refused(path.display().to_string()));
    for error in &errors {
        console::warn(&format!("  {error}"));
    }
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

/// Failing checks per severity, `[Info, Warning, Error]`.
fn counts(findings: &[Finding]) -> [u32; 3] {
    let mut counts = [0; 3];
    for finding in findings {
        counts[audit_severity(finding.severity).index()] += 1;
    }
    counts
}

/// The worst severity `counts` has any of.
fn worst(counts: [u32; 3]) -> Option<Severity> {
    let any = |severity: &Severity| counts[severity.index()] > 0;
    Severity::ALL.into_iter().filter(any).max()
}

/// Whether a model with these findings fails a run that fails on `fail_on`.
fn flags(fail_on: FailOn, counts: [u32; 3]) -> bool {
    worst(counts).is_some_and(|worst| reaches(fail_on, worst))
}

/// A finding about the run, said in two lines: its severity and what, then how.
fn say_finding(finding: &Finding) {
    console::warn(
        &k::AuditFinding {
            severity: tr(severity(audit_severity(finding.severity))).into_owned(),
            text: finding.what.clone(),
        }
        .text(),
    );
    console::warn(&finding.how);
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
    /// Check it against this profile; `entry` is its results entry so far: path,
    /// type, profile and stage.
    Check {
        profile: Arc<AuditProfile>,
        entry: FileResult,
        /// Where a `--staged` run caches it.
        key: Option<CacheKey>,
    },
    /// The cache has its results already.
    Cached(FileResult),
    /// Not this tool's to check (another checker's, or no category's): why.
    LeftOut(String),
}

/// What every model is checked with.
struct Checking<'a> {
    fail_on: FailOn,
    /// The repository a `--staged` run reads, and its cache.
    staged: Option<&'a (Repo, Cache)>,
    /// Checked against Asset Check's rules, so each model says the type it got.
    rules_mode: bool,
}

impl Checking<'_> {
    /// Check one model: its results entry, complete.
    fn model(
        &self,
        subject: &Subject,
        verdict: &Verdict,
        turn: &Turn<'_>,
    ) -> Result<FileResult, Stopped> {
        let file = match verdict {
            Verdict::LeftOut(reason) => return Err(Stopped::Skipped(reason.clone())),
            Verdict::Cached(file) => {
                self.describe(file, turn);
                turn.say(tr(k::AUDIT_CACHED).into_owned());
                turn.set("cached", json!(true));
                // The lines a fresh check prints, from what the cache kept.
                for finding in &file.findings {
                    turn.say(cached_line(finding));
                }
                file.clone()
            }
            Verdict::Check {
                profile,
                entry,
                key,
            } => {
                self.describe(entry, turn);
                self.audit(subject, profile, entry, key.as_ref(), turn)?
            }
        };
        let counts = counts(&file.findings);
        turn.set("flagged", json!(flags(self.fail_on, counts)));
        turn.set("worst", json!(worst(counts)));
        turn.set("errors", json!(counts[Severity::Error.index()]));
        turn.set("warnings", json!(counts[Severity::Warning.index()]));
        turn.set("infos", json!(counts[Severity::Info.index()]));
        Ok(file)
    }

    /// Say the type the rules gave a model and why, or that it gets its
    /// category's defaults, and the later types it also meets; and record them
    /// in its report entry.
    fn describe(&self, file: &FileResult, turn: &Turn<'_>) {
        if !self.rules_mode {
            return;
        }
        let why: Vec<String> = file.matched.iter().map(MatchedEntry::describe).collect();
        turn.set("category", json!(file.category));
        turn.set("type", json!(file.kind));
        turn.set("matched", json!(why));
        turn.set("also_matches", json!(file.also_matches));
        turn.set("mode", json!(file.mode));
        let Some(mode) = file.mode else {
            return;
        };
        turn.say(match &file.kind {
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
            turn.say(tr(k::AUDIT_ENFORCED).into_owned());
        }
        if !file.also_matches.is_empty() {
            turn.say(k::audit_also_meets(file.also_matches.join(", ")));
        }
    }

    /// Load and audit one model: its results entry with what was found.
    fn audit(
        &self,
        subject: &Subject,
        profile: &AuditProfile,
        entry: &FileResult,
        key: Option<&CacheKey>,
        turn: &Turn<'_>,
    ) -> Result<FileResult, Stopped> {
        // The content: the file, or what is staged of it. A temporary copy is
        // removed when `_copy` goes, after the load.
        let (path, _copy) = match (&subject.source, self.staged) {
            (Source::File(path), _) => (path.clone(), None),
            (Source::Staged(model), Some((repo, _))) => {
                let content = model.content(repo)?;
                (content.path().to_path_buf(), Some(content))
            }
            (Source::Staged(_), None) => {
                unreachable!("a staged model comes with its repository")
            }
        };
        let loaded = load::load(&path, &|fraction| turn.progress(fraction * LOADED))?;
        for warning in &loaded.warnings {
            turn.warn(warning.clone());
        }

        let input = AuditInput {
            model: &loaded.model,
            extras: loaded.extras.as_ref(),
        };
        let options = RunOptions {
            cancel: None,
            threads: turn.threads,
        };
        let audit = review_audit::run(input, profile, None, options)
            .map_err(|error| explain_audit_error(&error))?;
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
        )
        .map_err(|error| explain_audit_error(&error))?;

        for line in summary_lines(&audit) {
            turn.say(line);
        }
        let mut file = entry.clone();
        file.findings = results::findings(&audit, &loaded.model, profile);
        if let (Some(key), Some((_, cache))) = (key, self.staged) {
            // A cache that cannot be written costs the next run time, not this
            // one its answer.
            let _ = cache.put(key, &file);
        }
        turn.set("passed", json!(audit.summary.passed));
        turn.set("not_evaluated", json!(audit.summary.not_evaluated));
        turn.set("audit", document);
        Ok(file)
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

/// Work out what `subject` is checked against: its profile, or why it is not
/// checked - and, in a `--staged` run, whether the cache already has it.
fn verdict(sorting: &mut Sorting<'_>, subject: &Subject) -> Verdict {
    let path = results_path(&sorting.ctx, subject);
    let (rules, matcher, profiles) = match &mut sorting.judging {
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
        Source::Staged(model) => sorting.ctx.asset(Path::new(&model.file.path)),
        Source::File(file) => sorting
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

    let key = match (&subject.source, &sorting.staged) {
        (Source::Staged(model), Some((_, cache))) => {
            let key = model
                .blobs()
                .map(|blobs| CacheKey::new(&model.file.path, &blobs, rules.digest(), &tool()));
            if let Some(cached) = key.as_ref().and_then(|key| cache.get(key)) {
                return Verdict::Cached(cached);
            }
            key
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
        Source::Staged(model) => model.file.path.clone(),
        Source::File(path) => {
            let absolute = std::path::absolute(path).unwrap_or_else(|_| path.clone());
            ctx.repo_path(&absolute)
                .unwrap_or_else(|| subject.label.replace('\\', "/"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::{OverModels, read_line};

    fn check(line: &str) -> Check {
        let read = read_line::<OverModels<Check>>(line);
        read.unwrap_or_else(|problem| panic!("{line}: {problem}"))
            .own
    }

    #[test]
    fn a_profile_that_is_not_a_builtin_is_a_file() {
        for (given, profile) in [
            ("UNREAL", ProfileChoice::Builtin(Engine::Unreal)),
            ("team.json", ProfileChoice::File(PathBuf::from("team.json"))),
            ("./unity", ProfileChoice::File(PathBuf::from("./unity"))),
        ] {
            let read = check(&format!("a.fbx --profile {given}"));
            assert_eq!(read.0.profile, Some(profile));
        }
    }

    #[test]
    fn a_warning_fails_a_run_against_rules_and_an_error_any_other() {
        let at = |line: &str| check(line).fail_on();
        assert_eq!(at("a.fbx"), FailOn::At(Severity::Error));
        assert_eq!(at("--staged --rules r.json"), FailOn::At(Severity::Warning));
        // An explicit --fail-on still wins.
        assert_eq!(
            at("a.fbx --rules r.json --fail-on error"),
            FailOn::At(Severity::Error)
        );
        assert_eq!(at("a.fbx --fail-on never"), FailOn::Never);
    }
}
