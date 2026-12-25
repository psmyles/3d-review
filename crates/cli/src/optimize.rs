//! `review3d-cli optimize`: the Opt workspace's operation stack over every model,
//! written out as FBX.
//!
//! The stack is a preset saved from the viewer, with `--lods`, `--reduce` and
//! the export options laid over it - or, with no preset, only those. Each model
//! then goes through exactly what the viewer's Export does: the preset's
//! per-object settings rebound to this model's objects by name, the run, and
//! `export`. What it writes, and where, is settled before the model is even
//! loaded, so a model whose files are already there costs nothing to skip and a
//! batch can never write one model over another - or over a model it is
//! reading, but for a model replacing itself under `--replace-models`.

use std::path::{Path, PathBuf};

use review_audit::report::figure;
use review_batch::console::{self, Bar};
use review_batch::inputs::{self, Model};
use review_batch::outputs::Claims;
use review_batch::report::{Entry, Report, Status};
use review_batch::stack::{for_model, level_count, load_preset, set_lods, set_reduce};
use review_batch::{Common, load};
use review_labels::opt::{
    explain_export_note, explain_opt_error, explain_opt_warning, rebind_notes,
};
use review_localization::tr;
use review_model::ENGINE_VERTEX_BYTES;
use review_optimize::{
    Aim, ExportFileType, LodLevel, OpKind, OptProgress, OptStack, OptStage, ProcessInput,
    ProcessedResult, Shortfall, SimplifySettings, export, export::planned_files,
    process_with_progress,
};
use serde_json::{Value, json};

use crate::args::{CommandName, OptimizeArgs};
use crate::generator;
use crate::keys::cli as k;

/// How a model's share of the progress bar divides between its steps.
const LOADED: f32 = 0.2;
const PROCESSED: f32 = 0.9;

pub(crate) fn run(common: &Common, args: &OptimizeArgs) -> bool {
    let bar = Bar::new(common.progress_bar);
    let mut report = Report::start(
        common.report.clone(),
        generator(),
        CommandName::Optimize.word(),
    );
    work(common, args, &bar, &mut report);
    bar.clear();
    let ok = !report.has_problem() && report.failed() == 0;
    report.finish(ok) && ok
}

/// One model's work: the model, and the stack and options it runs under — the
/// command line's, or its `--jobs` line's on top of them.
struct Job {
    model: Model,
    stack: OptStack,
    args: Option<OptimizeArgs>,
}

fn work(common: &Common, args: &OptimizeArgs, bar: &Bar, report: &mut Report) {
    // A job list is read whole first: a line that cannot be followed stops the
    // run before any model is read, as a preset that cannot be read does.
    let listed = match &args.jobs {
        Some(path) => match read_jobs(path, args) {
            Ok(listed) => listed,
            Err(problem) => {
                console::warn(&problem);
                report.problem(problem);
                return;
            }
        },
        None => Vec::new(),
    };
    let named = !common.inputs.is_empty() || common.files_from.is_some();
    let mut jobs: Vec<Job> = Vec::new();
    if named || listed.is_empty() {
        let stack = match build_stack(args) {
            Ok(stack) => stack,
            Err(problem) => {
                console::warn(&problem);
                report.problem(problem);
                return;
            }
        };
        jobs.extend(inputs::gather(common, report).into_iter().map(|model| Job {
            model,
            stack: stack.clone(),
            args: None,
        }));
    }
    let expected = jobs.len() + report.failed() + listed.len();
    for (path, job_args) in listed {
        let made = inputs::single(&path)
            .and_then(|model| model.ok_or_else(|| tr(k::JOBS_ONE_MODEL).into_owned()))
            .and_then(|model| build_stack(&job_args).map(|stack| (model, stack)));
        match made {
            Ok((model, stack)) => jobs.push(Job {
                model,
                stack,
                args: Some(job_args),
            }),
            Err(problem) => {
                let label = path.display().to_string();
                console::warn(
                    &k::OptimizeFailed {
                        file: label.clone(),
                        problem: problem.clone(),
                    }
                    .text(),
                );
                report.add(Status::Failed, Entry::new(&label), Some(problem));
            }
        }
    }
    report.expect(expected);
    if jobs.is_empty() {
        return;
    }

    let count = jobs.len();
    console::say(
        &k::OptimizeStart {
            count: count as f64,
            out: args.out.display().to_string(),
        }
        .text(),
    );
    let mut batch = Batch {
        args,
        claims: Claims::new(
            jobs.iter().map(|job| &job.model),
            args.if_exists,
            args.replace_models,
        ),
    };
    let (mut done, mut skipped) = (0usize, 0usize);
    let mut outputs: Vec<String> = Vec::new();
    for (index, job) in jobs.iter().enumerate() {
        let model = &job.model;
        console::heading(&format!("[{}/{count}] {}", index + 1, model.label()));
        let progress = |fraction: f32| bar.set((index as f32 + fraction) / count as f32);
        let (status, entry, problem, written) = batch.optimize(job, &progress);
        match status {
            Status::Done => done += 1,
            Status::Skipped => skipped += 1,
            Status::Failed => {}
        }
        if let Some(problem) = &problem {
            match status {
                Status::Skipped => console::say(&format!("  {problem}")),
                _ => console::warn(&format!(
                    "  {}",
                    k::OptimizeFailed {
                        file: model.label(),
                        problem: problem.clone()
                    }
                    .text()
                )),
            }
        }
        outputs.extend(written);
        report.add(status, entry, problem);
    }
    let failed = report.failed() as f64;
    console::say(
        &k::OptimizeDone {
            done: done as f64,
            skipped: skipped as f64,
            failed,
        }
        .text(),
    );
    report.total("written", json!(outputs.len()));
    report.total("outputs", json!(outputs));
}

/// Where `model`'s file goes under `args`' `--out` and `--suffix`, keeping its
/// place below the argument that named it, with `file_type`'s extension.
fn destination(model: &Model, args: &OptimizeArgs, file_type: ExportFileType) -> PathBuf {
    let stem = model
        .relative
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = format!("{stem}{}.{}", args.suffix, file_type.extension());
    args.out.join(model.relative.with_file_name(name))
}

/// A `--jobs` list: each line a model and its own options (see
/// [`crate::args::job_line`]). Blank lines and lines starting with `#` are skipped.
/// The first line that cannot be followed is the problem, named by its number.
fn read_jobs(path: &Path, args: &OptimizeArgs) -> Result<Vec<(PathBuf, OptimizeArgs)>, String> {
    let bytes = std::fs::read(path).map_err(|error| {
        k::JobsUnreadable {
            file: path.display().to_string(),
            reason: error.to_string(),
        }
        .text()
    })?;
    let mut jobs = Vec::new();
    for (number, line) in inputs::decode(&bytes).lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let job = crate::args::job_line(line, args).map_err(|problem| {
            k::JobsBadLine {
                file: path.display().to_string(),
                line: (number + 1) as f64,
                problem,
            }
            .text()
        })?;
        jobs.push(job);
    }
    Ok(jobs)
}

/// A share as the percentage a person reads (`0.05` as `5%`), at the precision it
/// was given: widened to `f64` an `f32` would print `5.000000074505806%`.
fn percent(share: Option<f32>) -> String {
    share.map_or_else(String::new, |share| format!("{}%", share * 100.0))
}

/// The stack every model runs: the preset, if any, with the command line's
/// options laid over it.
fn build_stack(args: &OptimizeArgs) -> Result<OptStack, String> {
    let mut stack = match &args.preset {
        Some(path) => {
            let (stack, notes) = load_preset(path)?;
            for note in notes {
                console::warn(&note);
            }
            stack
        }
        None => OptStack::default(),
    };
    if let Some(lods) = &args.lods {
        set_lods(&mut stack, lods);
    }
    if let Some(target) = args.reduce {
        set_reduce(&mut stack, target);
    }
    // `--target-error`, `--simplifier`, `--simplify-flags`: the Reduce's and the
    // chain's own settings. A per-object override keeps its own, as it does in the
    // Inspector: it is a deliberate exception to them.
    for op in &mut stack.ops {
        let (simplify, targets): (&mut SimplifySettings, Vec<&mut LodLevel>) = match &mut op.kind {
            OpKind::Reduce(params) => (&mut params.simplify, vec![&mut params.target]),
            OpKind::SimplifyLod(params) => {
                (&mut params.simplify, params.levels.iter_mut().collect())
            }
            _ => continue,
        };
        if let Some(algorithm) = args.simplifier {
            simplify.algorithm = algorithm;
        }
        if let Some(flags) = args.simplify_flags {
            simplify.flags = flags;
        }
        if let Some(limit) = args.max_volume_change {
            simplify.limits.max_volume_change = limit;
        }
        if let Some(limit) = args.max_distance {
            simplify.limits.max_distance = limit;
        }
        if let Some(limit) = args.target_error {
            for target in targets {
                target.target_error = limit;
            }
        }
    }
    if let Some(packaging) = args.packaging {
        stack.export.packaging = packaging;
    }
    if let Some(hierarchy) = args.hierarchy {
        stack.export.hierarchy = hierarchy;
    }
    if let Some(file_type) = args.file_type {
        stack.export.file_type = file_type;
    }
    if let Some(format) = args.format {
        stack.export.format = format;
    }
    if args.strip_custom_attributes {
        stack.export.strip_custom_attributes = true;
    }
    if let Some(tangents) = args.tangents {
        stack.export.glb_tangents = tangents;
    }
    stack.sanitize();
    if !stack.ops.iter().any(|op| op.enabled) {
        return Err(tr(k::OPTIMIZE_NOTHING_ENABLED).into_owned());
    }
    Ok(stack)
}

/// What a whole run shares between its models.
struct Batch<'a> {
    args: &'a OptimizeArgs,
    claims: Claims,
}

impl Batch<'_> {
    /// Optimize one model: its status, its entry, what went wrong, and the
    /// files it wrote.
    fn optimize(
        &mut self,
        job: &Job,
        progress: &dyn Fn(f32),
    ) -> (Status, Entry, Option<String>, Vec<String>) {
        let model = &job.model;
        let job_args = job.args.as_ref().unwrap_or(self.args);
        let mut entry = Entry::new(&model.label());
        let destination = destination(model, job_args, job.stack.export.file_type);
        let planned = planned_files(0..level_count(&job.stack), &destination, &job.stack.export);
        if let Err((status, problem)) = self.claims.claim(model, &planned) {
            return (status, entry, Some(problem), Vec::new());
        }

        let loaded = match load::load(&model.path, &|fraction| progress(fraction * LOADED)) {
            Ok(loaded) => loaded,
            Err(problem) => return (Status::Failed, entry, Some(problem), Vec::new()),
        };
        for warning in &loaded.warnings {
            warn(&mut entry, warning.clone());
        }

        let (stack, rebind) = for_model(&job.stack, &loaded.model);
        if let Some(rebind) = rebind {
            entry.set(
                "overrides",
                json!({
                    "rebound": rebind.rebound,
                    "by_position": rebind.by_position,
                    "dropped": rebind.dropped,
                }),
            );
            for note in rebind_notes(rebind) {
                warn(&mut entry, note);
            }
        }

        let enabled: Vec<&OpKind> = stack
            .ops
            .iter()
            .filter(|op| op.enabled)
            .map(|op| &op.kind)
            .collect();
        let on_progress = |update: OptProgress<'_>| {
            progress(LOADED + (PROCESSED - LOADED) * run_fraction(&enabled, update));
        };
        let result = process_with_progress(
            ProcessInput {
                model: &loaded.model,
                stack: &stack,
                render_vertex_size: ENGINE_VERTEX_BYTES,
                // Nothing is hidden: there is no Outliner. A bake that should
                // leave an object out is a preset with that object excluded.
                hidden_nodes: &[],
                extras: loaded.extras.as_ref(),
            },
            &on_progress,
        );
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                return (
                    Status::Failed,
                    entry,
                    Some(explain_opt_error(&error)),
                    Vec::new(),
                );
            }
        };
        for warning in &result.warnings {
            warn(&mut entry, explain_opt_warning(warning));
        }
        record_levels(&mut entry, &result);

        // The chain the run made is the one the plan was for; were it ever
        // not, its files are claimed and checked like the planned ones.
        let files = planned_files(
            result.lods.iter().map(|lod| lod.level),
            &destination,
            &stack.export,
        );
        if files != planned
            && let Err((status, problem)) = self.claims.claim(model, &files)
        {
            return (status, entry, Some(problem), Vec::new());
        }

        if let Some(folder) = destination.parent()
            && let Err(error) = std::fs::create_dir_all(folder)
        {
            return (Status::Failed, entry, Some(error.to_string()), Vec::new());
        }
        let exported = export(
            &result.lods,
            &loaded.model,
            loaded.extras.as_ref(),
            &destination,
            &stack.export,
        );
        let exported = match exported {
            Ok(exported) => exported,
            Err(error) => {
                return (
                    Status::Failed,
                    entry,
                    Some(explain_opt_error(&error)),
                    Vec::new(),
                );
            }
        };
        let written: Vec<String> = exported
            .files
            .iter()
            .map(|file| file.display().to_string())
            .collect();
        for file in &written {
            console::say(&format!("  {}", k::optimize_wrote(file.clone())));
        }
        for note in &exported.notes {
            let text = explain_export_note(note);
            console::say(&format!("  {}", k::note(text.clone())));
            entry.notice(text);
        }
        entry.set("outputs", json!(written));
        progress(1.0);
        (Status::Done, entry, None, written)
    }
}

/// Say a warning under the model's name, and keep it in its entry.
fn warn(entry: &mut Entry, text: String) {
    console::warn(&format!("  {}", k::warning(text.clone())));
    entry.notice(text);
}

/// How far through the stack a run is, `0.0..=1.0`, pieced together from the
/// stage it reports and which of the enabled operations it is in.
fn run_fraction(enabled: &[&OpKind], update: OptProgress<'_>) -> f32 {
    let within = update.fraction().unwrap_or(0.0);
    match update.stage {
        OptStage::Preparing => 0.0,
        OptStage::Measuring => 0.05,
        OptStage::Operation => {
            let index = update.op.and_then(|op| {
                enabled
                    .iter()
                    .position(|kind| std::ptr::eq(*kind, op))
                    .or_else(|| enabled.iter().position(|kind| *kind == op))
            });
            let share = 0.85 / enabled.len().max(1) as f32;
            0.1 + share * (index.unwrap_or(0) as f32 + within)
        }
        OptStage::Assembling => 0.95 + 0.05 * within,
    }
}

/// Each level's counts and measured figures, against the source's: what the
/// processed stats card shows, and the lines under the model's name.
fn record_levels(entry: &mut Entry, result: &ProcessedResult) {
    entry.set(
        "source",
        json!({
            "triangles": result.source.triangles,
            "vertices": result.source.vertices,
            "acmr": figure(result.source_metrics.acmr),
            "atvr": figure(result.source_metrics.atvr),
            "overdraw": figure(result.source_metrics.overdraw),
            "overfetch": figure(result.source_metrics.overfetch),
        }),
    );
    let mut levels = Vec::with_capacity(result.lods.len());
    for lod in &result.lods {
        let stats = lod.model.stats;
        let line = k::OptimizeLevel {
            level: f64::from(lod.level as u32),
            triangles: stats.triangle_count as f64,
            vertices: stats.vertex_count as f64,
        }
        .text();
        // A target is a ceiling, so a level that stopped above it says so, and
        // what held it. The limit as the shortest text of its `f32`, as it was
        // given: widened to `f64` it would print `0.009999999776`.
        let line = match lod.metrics.aim {
            Some(Aim {
                target,
                error_limit,
                limits,
                stopped_by: Some(reason),
                ..
            }) => match reason {
                Shortfall::ErrorLimit => k::OptimizeLevelHeldByLimit {
                    line,
                    target: target as f64,
                    limit: error_limit.to_string(),
                }
                .text(),
                Shortfall::Topology => k::OptimizeLevelHeldBySeams {
                    line,
                    target: target as f64,
                }
                .text(),
                Shortfall::VolumeLimit => k::OptimizeLevelHeldByVolume {
                    line,
                    target: target as f64,
                    limit: percent(limits.max_volume_change),
                }
                .text(),
                Shortfall::DistanceLimit => k::OptimizeLevelHeldByDistance {
                    line,
                    target: target as f64,
                    limit: percent(limits.max_distance),
                }
                .text(),
            },
            _ => line,
        };
        console::say(&format!("  {line}"));
        levels.push(json!({
            "level": lod.level,
            "polygons": stats.polygon_count,
            "triangles": stats.triangle_count,
            "vertices": stats.vertex_count,
            "acmr": figure(lod.metrics.acmr),
            "atvr": figure(lod.metrics.atvr),
            "overdraw": figure(lod.metrics.overdraw),
            "overfetch": figure(lod.metrics.overfetch),
            "simplify_error": if lod.metrics.simplified {
                figure(lod.metrics.simplify_error)
            } else {
                Value::Null
            },
            "target_triangles": lod.metrics.aim.map(|aim| aim.target),
            "error_limit": lod.metrics.aim.map(|aim| figure(aim.error_limit)),
            "stopped_by": lod.metrics.aim.and_then(|aim| aim.stopped_by).map(Shortfall::label),
            "volume_change": lod.metrics.quality.and_then(|quality| quality.volume_change).map(figure),
            "distance_mean": lod.metrics.quality.map(|quality| figure(quality.distance_mean)),
            "distance_max": lod.metrics.quality.map(|quality| figure(quality.distance_max)),
            "normal_deviation_mean": lod.metrics.quality.map(|quality| figure(quality.normal_deviation_mean)),
            "normal_deviation_p95": lod.metrics.quality.map(|quality| figure(quality.normal_deviation_p95)),
        }));
    }
    entry.set("levels", json!(levels));
}

#[cfg(test)]
mod tests {
    use review_batch::outputs::IfExists;
    use review_batch::stack::{Lods, Target};
    use review_optimize::{LodParams, ReduceParams, SimplifyAlgorithm, SimplifyFlags, preset};

    use super::*;

    fn args(lods: Option<Lods>, reduce: Option<Target>) -> OptimizeArgs {
        OptimizeArgs {
            out: PathBuf::from("out"),
            preset: None,
            lods,
            reduce,
            target_error: None,
            simplifier: None,
            simplify_flags: None,
            max_volume_change: None,
            max_distance: None,
            jobs: None,
            base: crate::args::JobBase::default(),
            packaging: None,
            hierarchy: None,
            file_type: None,
            format: None,
            strip_custom_attributes: false,
            tangents: None,
            suffix: String::new(),
            if_exists: IfExists::Fail,
            replace_models: false,
        }
    }

    #[test]
    fn glb_and_its_options_reach_the_export_settings() {
        let mut glb = args(Some(Lods::None), Some(Target::Share(0.5)));
        glb.file_type = Some(ExportFileType::Glb);
        glb.strip_custom_attributes = true;
        let stack = build_stack(&glb).expect("a stack");
        assert_eq!(stack.export.file_type, ExportFileType::Glb);
        assert!(stack.export.strip_custom_attributes);
        let model = Model {
            relative: PathBuf::from("props/Rock.GLTF"),
            path: PathBuf::from("in/props/Rock.GLTF"),
        };
        assert_eq!(
            destination(&model, &glb, stack.export.file_type),
            Path::new("out").join("props").join("Rock.glb")
        );
    }

    /// `--target-error`, `--simplifier` and `--simplify-flags` set the Reduce's and
    /// the chain's own settings, every level's limit included, and replace the
    /// preset's flags as a set; a per-object override keeps what it had.
    #[test]
    fn the_simplifier_options_reach_the_reduce_and_every_level() {
        let mut stack = OptStack::default();
        let with_lock = SimplifySettings {
            flags: SimplifyFlags {
                lock_border: true,
                ..SimplifyFlags::default()
            },
            ..SimplifySettings::default()
        };
        let reduce = stack.push_op(OpKind::Reduce(ReduceParams {
            simplify: with_lock,
            ..ReduceParams::default()
        }));
        stack.push_op(OpKind::SimplifyLod(LodParams {
            simplify: with_lock,
            ..LodParams::default()
        }));
        stack
            .node_override_mut(0)
            .ops
            .push(review_optimize::OpInstance {
                id: reduce,
                enabled: true,
                kind: OpKind::Reduce(ReduceParams {
                    simplify: with_lock,
                    ..ReduceParams::default()
                }),
            });
        let path = std::env::temp_dir().join(format!(
            "review3d-cli-simplifier-{}.json",
            std::process::id()
        ));
        std::fs::write(&path, preset::to_json(&stack).expect("serializes")).expect("written");
        let mut line = args(None, None);
        line.preset = Some(path.clone());
        line.target_error = Some(1.0);
        line.simplifier = Some(SimplifyAlgorithm::Sloppy);
        line.simplify_flags = Some(SimplifyFlags {
            regularize: true,
            ..SimplifyFlags::default()
        });
        let built = build_stack(&line).expect("a stack");
        let _ = std::fs::remove_file(path);

        let regularized = SimplifyFlags {
            regularize: true,
            ..SimplifyFlags::default()
        };
        for op in &built.ops {
            let (simplify, limits): (SimplifySettings, Vec<f32>) = match &op.kind {
                OpKind::Reduce(params) => (params.simplify, vec![params.target.target_error]),
                OpKind::SimplifyLod(params) => (
                    params.simplify,
                    params
                        .levels
                        .iter()
                        .map(|level| level.target_error)
                        .collect(),
                ),
                _ => continue,
            };
            assert_eq!(simplify.algorithm, SimplifyAlgorithm::Sloppy);
            assert_eq!(simplify.flags, regularized, "the set replaces the preset's");
            assert!(limits.iter().all(|&limit| limit == 1.0), "{limits:?}");
        }
        let kept = &built.overrides[0].ops[0].kind;
        let OpKind::Reduce(kept) = kept else {
            panic!("the override is still a Reduce");
        };
        assert!(
            kept.simplify.flags.lock_border,
            "the override keeps its own"
        );
    }
}
