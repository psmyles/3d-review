//! `review3d-cli optimize`: the Opt workspace's operation stack over every model,
//! written out as FBX.
//!
//! The stack is a preset saved from the viewer, with `--lods`, `--reduce` and
//! the export options laid over it - or, with no preset, only those. Each model
//! then goes through exactly what the viewer's Export does: the preset's
//! per-object settings rebound to this model's objects by name, the run, and
//! `export`. What each writes, and where, is settled for every model before the
//! first is loaded, so one whose files are already there costs nothing to skip and
//! a batch can never write one model over another - or over a model it is
//! reading, but for a model replacing itself under `--replace-models`.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use review_audit::report::figure;
use review_batch::inputs::{self, Model};
use review_batch::outputs::Claims;
use review_batch::report::Status;
use review_batch::run::{self, Exit, Job, Run, Stopped, Turn, file_size};
use review_batch::stack::{for_model, level_count, load_preset, process, set_lods, set_reduce};
use review_batch::{Common, console, load};
use review_labels::opt::{
    explain_export_note, explain_opt_error, explain_opt_warning, rebind_notes,
};
use review_localization::tr;
use review_optimize::{
    Aim, ExportFileType, LodLevel, OpKind, OptStack, ProcessedResult, Shortfall, SimplifySettings,
    export, export::planned_files,
};
use serde_json::{Value, json};

use crate::args::{CommandName, OptimizeArgs};
use crate::generator;
use crate::keys::cli as k;

/// How a model's share of the progress bar divides between its steps.
const LOADED: f32 = 0.2;
const PROCESSED: f32 = 0.9;

pub(crate) fn run(common: &Common, args: &OptimizeArgs) -> Exit {
    let command = run::Command {
        word: CommandName::Optimize.word(),
        failed: |file, problem| k::OptimizeFailed { file, problem }.text(),
    };
    let mut run = Run::start(common, generator(), command);
    if let Err(problem) = work(common, args, &mut run) {
        run.stop(problem);
    }
    run.finish(true)
}

/// One model's work, settled before any model is read.
struct Asked {
    model: Model,
    /// What it runs, the export settings included: the command line's, or its
    /// `--jobs` line's on top of them.
    stack: OptStack,
    /// The file it is exported as, whose name each level's comes from.
    destination: PathBuf,
    /// The files it will write, or why it may not write them.
    planned: Result<Vec<PathBuf>, Stopped>,
}

/// Work on every model, or say why none can be.
fn work(common: &Common, args: &OptimizeArgs, run: &mut Run) -> Result<(), String> {
    // A job list is read whole first: a line that cannot be followed stops the
    // run before any model is read, as a preset that cannot be read does.
    let listed = match &args.jobs {
        Some(path) => read_jobs(path, args)?,
        None => Vec::new(),
    };
    let named = !common.inputs.is_empty() || common.files_from.is_some();
    let mut models: Vec<(Model, OptStack, PathBuf)> = Vec::new();
    if named || listed.is_empty() {
        let stack = build_stack(args)?;
        for model in run.models(common) {
            let destination = destination(&model, args, stack.export.file_type);
            models.push((model, stack.clone(), destination));
        }
    }
    run.expect(models.len() + run.count(Status::Failed) + listed.len());
    for (path, own) in listed {
        let made = inputs::single(&path)
            .and_then(|model| model.ok_or_else(|| tr(k::JOBS_ONE_MODEL).into_owned()))
            .and_then(|model| build_stack(&own).map(|stack| (model, stack)));
        match made {
            Ok((model, stack)) => {
                let destination = destination(&model, &own, stack.export.file_type);
                models.push((model, stack, destination));
            }
            Err(problem) => run.unusable(&path.display().to_string(), problem),
        }
    }
    if models.is_empty() {
        return Ok(());
    }

    let mut claims = Claims::new(
        models.iter().map(|(model, ..)| model),
        args.if_exists,
        args.replace_models,
    );
    let jobs: Vec<Job<Asked>> = models
        .into_iter()
        .map(|(model, stack, destination)| {
            let files = planned_files(0..level_count(&stack), &destination, &stack.export);
            let planned = claims.claim(&model, &files).map(|()| files);
            Job {
                label: model.label(),
                size: planned.as_ref().map_or(0, |_| file_size(&model.path)),
                with: Asked {
                    model,
                    stack,
                    destination,
                    planned,
                },
            }
        })
        .collect();

    console::say(
        &k::OptimizeStart {
            count: jobs.len() as f64,
            out: args.out.display().to_string(),
        }
        .text(),
    );
    let claims = Mutex::new(claims);
    let mut outputs: Vec<String> = Vec::new();
    run.each(
        &jobs,
        |asked, turn| optimize(asked, &claims, turn),
        |_, written| outputs.extend(written.unwrap_or_default()),
    );
    console::say(
        &k::OptimizeDone {
            done: run.count(Status::Done) as f64,
            skipped: run.count(Status::Skipped) as f64,
            failed: run.count(Status::Failed) as f64,
        }
        .text(),
    );
    run.total("written", json!(outputs.len()));
    run.total("outputs", json!(outputs));
    Ok(())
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

/// Optimize one model: the files it wrote.
fn optimize(
    asked: &Asked,
    claims: &Mutex<Claims>,
    turn: &Turn<'_>,
) -> Result<Vec<String>, Stopped> {
    let planned = asked.planned.as_ref().map_err(Clone::clone)?;
    let loaded = load::load(&asked.model.path, &|fraction| {
        turn.progress(fraction * LOADED);
    })?;
    for warning in &loaded.warnings {
        turn.warn(warning.clone());
    }

    let (stack, rebind) = for_model(&asked.stack, &loaded.model);
    if let Some(rebind) = rebind {
        turn.set(
            "overrides",
            json!({
                "rebound": rebind.rebound,
                "by_position": rebind.by_position,
                "dropped": rebind.dropped,
            }),
        );
        for note in rebind_notes(rebind) {
            turn.warn(note);
        }
    }

    let result = process(&loaded, &stack, &|fraction| {
        turn.progress(LOADED + (PROCESSED - LOADED) * fraction);
    })?;
    for warning in &result.warnings {
        turn.warn(explain_opt_warning(warning));
    }
    record_levels(turn, &result);

    // The chain the run made is the one the plan was for; were it ever not, its
    // files are claimed and checked like the planned ones.
    let destination = &asked.destination;
    let files = planned_files(
        result.lods.iter().map(|lod| lod.level),
        destination,
        &stack.export,
    );
    if files != *planned {
        let mut claims = claims.lock().unwrap_or_else(PoisonError::into_inner);
        claims.claim(&asked.model, &files)?;
    }

    if let Some(folder) = destination.parent() {
        std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    }
    let exported = export(
        &result.lods,
        &loaded.model,
        loaded.extras.as_ref(),
        destination,
        &stack.export,
    )
    .map_err(|error| explain_opt_error(&error))?;
    let written: Vec<String> = exported
        .files
        .iter()
        .map(|file| file.display().to_string())
        .collect();
    for file in &written {
        turn.say(k::optimize_wrote(file.clone()));
    }
    for note in &exported.notes {
        turn.note(explain_export_note(note));
    }
    turn.set("outputs", json!(written));
    Ok(written)
}

/// Each level's counts and measured figures, against the source's: what the
/// processed stats card shows, and the lines under the model's name.
fn record_levels(turn: &Turn<'_>, result: &ProcessedResult) {
    turn.set(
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
        turn.say(line);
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
    turn.set("levels", json!(levels));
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
