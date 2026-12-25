//! `review3d-cli optimize`: the Opt workspace's operation stack over every model,
//! written out as its Export writes it.
//!
//! The stack is a preset saved from the viewer, with `--lods`, `--reduce` and
//! the export options laid over it - or, with no preset, only those. Each model
//! then goes through exactly what the viewer's Export does: the preset's
//! per-object settings rebound to this model's objects by name, the run, and
//! `export`. What each writes, and where, is settled for every model before the
//! first is loaded, so one whose files are already there costs nothing to skip and
//! a batch can never write one model over another - or over a model it is
//! reading, but for a model replacing itself under `--replace-models`.

use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use review_audit::report::figure;
use review_batch::inputs::{self, Model, is_gltf};
use review_batch::notices::export_notes;
use review_batch::outputs::{Claims, IfExists};
use review_batch::report::Status;
use review_batch::run::{Job, Run, Stopped, Turn, model_size};
use review_batch::stack::{
    Lods, Target, for_model, level_count, load_preset, process, set_lods, set_reduce,
};
use review_batch::starters::STARTERS;
use review_batch::{Common, console, load};
use review_labels::opt::{explain_opt_error, rebind_notes};
use review_localization::{Key, tr};
use review_optimize::{
    Aim, ExportFileType, FbxFormat, GlbTangents, HierarchyMode, LodLevel, LodPackaging, OpKind,
    OptStack, ProcessedResult, Shortfall, SimplifyAlgorithm, SimplifyFlags, SimplifySettings,
    export, export::planned_files,
};
use serde_json::{Value, json};

use crate::args::ModelCommand;
use crate::args::help::Table;
use crate::args::options::{
    Line, Options, does_nothing, either, nothing, options, value, word, word_or,
};
use crate::args::values::{
    NONE, distance_limit, error_limit, levels, path, plain, simplify_flags, target, volume_limit,
};
use crate::jobs;
use crate::keys::cli as k;

/// How a model's share of the progress bar divides between its steps.
const LOADED: f32 = 0.2;
const PROCESSED: f32 = 0.9;

options! {
    /// How one model is optimized and where it goes. A line of a `--jobs` list sets
    /// these for its own model.
    pub(crate) struct EachModel(k::HELP_GROUP_EACH_MODEL) {
        /// Empty when the line has none, which it must have.
        out: PathBuf = "--out", value(k::HELP_VALUE_FOLDER, path), k::HELP_OPTION_OUT;
        preset: Option<PathBuf> =
            // A file that happens to be called `mobile` is reached as `./mobile`.
            "--preset", value(k::HELP_VALUE_PRESET, path), k::HELP_OPTION_PRESET;
        lods: Option<Lods> =
            "--lods",
            word_or(&[(NONE, Lods::None)], k::HELP_VALUE_TARGETS, levels),
            k::HELP_OPTION_LODS;
        reduce: Option<Target> =
            "--reduce", value(k::HELP_VALUE_TARGET, target), k::HELP_OPTION_REDUCE;
        /// The error limit of the Reduce and of every LOD level.
        target_error: Option<f32> =
            "--target-error", value(k::HELP_VALUE_LIMIT, error_limit), k::HELP_OPTION_TARGET_ERROR;
        /// The algorithm the Reduce and the chain use.
        simplifier: Option<SimplifyAlgorithm> =
            "--simplifier",
            word(&[
                ("preserve-attributes", SimplifyAlgorithm::WithAttributes),
                ("standard", SimplifyAlgorithm::Standard),
                ("sloppy", SimplifyAlgorithm::Sloppy),
            ]),
            k::HELP_OPTION_SIMPLIFIER;
        /// The whole set of simplifier flags, in place of the preset's.
        simplify_flags: Option<SimplifyFlags> =
            "--simplify-flags",
            value(k::HELP_VALUE_FLAGS, simplify_flags),
            k::HELP_OPTION_SIMPLIFY_FLAGS;
        /// The limit, or `Some(None)` to switch the preset's off.
        max_volume_change: Option<Option<f32>> =
            "--max-volume-change",
            word_or(&[(NONE, None)], k::HELP_VALUE_SHARE, volume_limit),
            k::HELP_OPTION_MAX_VOLUME_CHANGE;
        /// The same, for how far the surface may move.
        max_distance: Option<Option<f32>> =
            "--max-distance",
            word_or(&[(NONE, None)], k::HELP_VALUE_SHARE, distance_limit),
            k::HELP_OPTION_MAX_DISTANCE;
        packaging: Option<LodPackaging> =
            "--packaging",
            word(&[
                ("single-file", LodPackaging::SingleFileSuffixed),
                ("file-per-lod", LodPackaging::FilePerLod),
            ]),
            k::HELP_OPTION_PACKAGING;
        hierarchy: Option<HierarchyMode> =
            "--hierarchy",
            word(&[("rebuild", HierarchyMode::Rebuild), ("flat", HierarchyMode::FlatBaked)]),
            k::HELP_OPTION_HIERARCHY;
        format: Option<Format> =
            "--format",
            word(&[
                ("binary", Format::Fbx(FbxFormat::Binary)),
                ("ascii", Format::Fbx(FbxFormat::Ascii)),
                ("glb", Format::Glb),
            ]),
            k::HELP_OPTION_FORMAT;
        /// Leave a glb's `_` attributes out.
        strip_custom_attributes: bool =
            "--strip-custom-attributes", nothing(), k::HELP_OPTION_STRIP_CUSTOM_ATTRIBUTES;
        /// What a glb writes as `TANGENT`.
        tangents: Option<GlbTangents> =
            "--tangents",
            word(&[
                ("source", GlbTangents::AsSource),
                ("mikktspace", GlbTangents::MikkTSpace),
                ("none", GlbTangents::Omit),
            ]),
            k::HELP_OPTION_TANGENTS;
        suffix: String = "--suffix", value(k::HELP_VALUE_TEXT, plain), k::HELP_OPTION_SUFFIX;
    }
}

options! {
    /// What is settled once for the run, whatever its models.
    pub(crate) struct WholeRun(k::HELP_GROUP_WHOLE_RUN) {
        /// A list of models, each with options of its own.
        jobs: Option<PathBuf> = "--jobs", value(k::HELP_VALUE_FILE, path), k::HELP_OPTION_JOBS;
        if_exists: IfExists =
            "--if-exists",
            word(&[
                ("fail", IfExists::Fail),
                ("skip", IfExists::Skip),
                ("replace", IfExists::Replace),
            ]),
            k::HELP_OPTION_IF_EXISTS;
        /// A model's results may be written over the model itself.
        replace_models: bool = "--replace-models", nothing(), k::HELP_OPTION_REPLACE_MODELS;
    }
}

/// `--format`: the kind of file to write, and an FBX's encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Fbx(FbxFormat),
    Glb,
}

#[derive(Debug, Default)]
pub(crate) struct Optimize {
    each: EachModel,
    run: WholeRun,
}

impl EachModel {
    /// Say so when they ask for nothing to be done to the model.
    pub(crate) fn check(&self) -> Result<(), String> {
        let makes_lods = matches!(self.lods, Some(Lods::Levels(_)));
        if self.preset.is_none() && !makes_lods && self.reduce.is_none() {
            return Err(tr(k::USAGE_NOTHING_TO_DO).into_owned());
        }
        Ok(())
    }
}

impl ModelCommand for Optimize {
    const WORD: &'static str = "optimize";
    const SUMMARY: Key = k::HELP_COMMAND_OPTIMIZE;
    const USAGE: &'static [Key] = &[k::HELP_USAGE_OPTIMIZE];
    const FAILED: fn(String, String) -> String =
        |file, problem| k::OptimizeFailed { file, problem }.text();

    fn groups(&mut self) -> Vec<&mut dyn Options> {
        vec![&mut self.each, &mut self.run]
    }

    fn tables() -> Vec<Table> {
        let rows = STARTERS
            .iter()
            .map(|starter| (starter.name.to_owned(), tr(starter.about).into_owned()));
        vec![(k::HELP_GROUP_STARTERS, rows.collect())]
    }

    fn names_models(&self) -> bool {
        self.run.jobs.is_some()
    }

    fn check(&self, _: &Line, models: bool) -> Result<(), String> {
        if self.each.out.as_os_str().is_empty() {
            return Err(tr(k::USAGE_NEEDS_OUT).into_owned());
        }
        // With only a job list, each job's line says what to do with its model.
        if models || self.run.jobs.is_none() {
            self.each.check()?;
        }
        Ok(())
    }

    fn run(&self, common: &Common, run: &mut Run) -> Result<bool, String> {
        self.work(common, run).map(|()| true)
    }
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

impl Optimize {
    /// Work on every model, or say why none can be.
    fn work(&self, common: &Common, run: &mut Run) -> Result<(), String> {
        // A job list is read whole first: a line that cannot be followed stops the
        // run before any model is read, as a preset that cannot be read does.
        let listed = match &self.run.jobs {
            Some(list) => jobs::read(list, &self.each)?,
            None => Vec::new(),
        };
        let mut models: Vec<(Model, OptStack, PathBuf)> = Vec::new();
        // Said once, however many of a list's lines name the same preset.
        let mut said: Vec<String> = Vec::new();
        let mut stack_of = |options: &EachModel| {
            let (stack, notes) = build_stack(options)?;
            for note in notes {
                if !said.contains(&note) {
                    console::warn(&note);
                    said.push(note);
                }
            }
            Ok::<_, String>(stack)
        };
        let mut idle = Idle::default();
        let mut take = |model: Model, options: &EachModel, stack: &OptStack| {
            let stack = stack_for(&model, options, stack);
            idle.see(options, &stack);
            let destination = destination(&model, options, stack.export.file_type);
            models.push((model, stack, destination));
        };
        if !common.inputs.is_empty() || common.files_from.is_some() {
            let stack = stack_of(&self.each)?;
            for model in run.models(common) {
                take(model, &self.each, &stack);
            }
        } else if listed.is_empty() {
            // A job list with no jobs in it: said as a folder with no models is.
            run.models(common);
        }
        for (path, own) in listed {
            let made = inputs::single(&path)
                .and_then(|model| model.ok_or_else(|| tr(k::JOBS_ONE_MODEL).into_owned()))
                .and_then(|model| stack_of(&own).map(|stack| (model, stack)));
            match made {
                Ok((model, stack)) => take(model, &own, &stack),
                Err(problem) => run.unusable(&path.display().to_string(), problem),
            }
        }
        if models.is_empty() {
            return Ok(());
        }
        for problem in idle.said() {
            console::warn(&problem);
        }

        let mut claims = Claims::new(
            models.iter().map(|(model, ..)| model),
            self.run.if_exists,
            self.run.replace_models,
        );
        let jobs: Vec<Job<Asked>> = models
            .into_iter()
            .map(|(model, stack, destination)| {
                let files = planned_files(0..level_count(&stack), &destination, &stack.export);
                let planned = claims.claim(&model, &files).map(|()| files);
                Job {
                    label: model.label(),
                    size: planned.as_ref().map_or(0, |_| model_size(&model.path)),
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
                out: self.each.out.display().to_string(),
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
}

/// The options that were given and have nothing to act on, whichever model it is: what
/// they need is the preset's to have, or a model's, so it takes both to tell.
#[derive(Default)]
struct Idle {
    /// Each option given, what it needs, and whether it did find it for some model.
    given: Vec<(&'static str, String, bool)>,
}

impl Idle {
    /// Take in what `options` gives a model that runs `stack`.
    fn see(&mut self, options: &EachModel, stack: &OptStack) {
        let simplifies = stack
            .ops
            .iter()
            .any(|op| op.enabled && matches!(op.kind, OpKind::Reduce(_) | OpKind::SimplifyLod(_)));
        let chain = level_count(stack) > 1;
        let glb = stack.export.file_type == ExportFileType::Glb;
        let target = either("--reduce", "--lods");
        let needs = [
            (
                "--target-error",
                options.target_error.is_some(),
                simplifies,
                &*target,
            ),
            (
                "--simplifier",
                options.simplifier.is_some(),
                simplifies,
                &target,
            ),
            (
                "--simplify-flags",
                options.simplify_flags.is_some(),
                simplifies,
                &target,
            ),
            (
                "--max-volume-change",
                options.max_volume_change.is_some(),
                simplifies,
                &target,
            ),
            (
                "--max-distance",
                options.max_distance.is_some(),
                simplifies,
                &target,
            ),
            ("--packaging", options.packaging.is_some(), chain, "--lods"),
            (
                "--strip-custom-attributes",
                options.strip_custom_attributes,
                glb,
                "--format glb",
            ),
            (
                "--tangents",
                options.tangents.is_some(),
                glb,
                "--format glb",
            ),
        ];
        for (option, _, used, needed) in needs.into_iter().filter(|(_, given, ..)| *given) {
            match self.given.iter_mut().find(|(name, ..)| *name == option) {
                Some((.., somewhere)) => *somewhere |= used,
                None => self.given.push((option, needed.to_owned(), used)),
            }
        }
    }

    fn said(&self) -> impl Iterator<Item = String> {
        let unused = self.given.iter().filter(|(.., used)| !used);
        unused.map(|(option, needed, _)| does_nothing(option, needed))
    }
}

/// `stack` as `model` is run with it: a glTF is written as glTF whatever a preset
/// saved from another model writes, unless `--format` says what to write.
fn stack_for(model: &Model, options: &EachModel, stack: &OptStack) -> OptStack {
    let mut stack = stack.clone();
    if options.format.is_none() && is_gltf(&model.path) {
        stack.export.file_type = ExportFileType::Glb;
    }
    stack
}

/// Where `model`'s file goes under `options`' `--out` and `--suffix`, keeping its
/// place below the argument that named it, with `file_type`'s extension.
fn destination(model: &Model, options: &EachModel, file_type: ExportFileType) -> PathBuf {
    let stem = model
        .relative
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = format!("{stem}{}.{}", options.suffix, file_type.extension());
    options.out.join(model.relative.with_file_name(name))
}

/// A share as the percentage a person reads (`0.05` as `5%`), at the precision it
/// was given: widened to `f64` an `f32` would print `5.000000074505806%`.
fn percent(share: Option<f32>) -> String {
    share.map_or_else(String::new, |share| format!("{}%", share * 100.0))
}

/// The stack a model runs: the preset, if any, with `options` laid over it. With it
/// comes what there is to say of the preset.
fn build_stack(options: &EachModel) -> Result<(OptStack, Vec<String>), String> {
    let (mut stack, notes) = match &options.preset {
        Some(path) => load_preset(path)?,
        None => (OptStack::default(), Vec::new()),
    };
    if let Some(lods) = &options.lods {
        set_lods(&mut stack, lods);
    }
    if let Some(target) = options.reduce {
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
        if let Some(algorithm) = options.simplifier {
            simplify.algorithm = algorithm;
        }
        if let Some(flags) = options.simplify_flags {
            simplify.flags = flags;
        }
        if let Some(limit) = options.max_volume_change {
            simplify.limits.max_volume_change = limit;
        }
        if let Some(limit) = options.max_distance {
            simplify.limits.max_distance = limit;
        }
        if let Some(limit) = options.target_error {
            for target in targets {
                target.target_error = limit;
            }
        }
    }
    if let Some(packaging) = options.packaging {
        stack.export.packaging = packaging;
    }
    if let Some(hierarchy) = options.hierarchy {
        stack.export.hierarchy = hierarchy;
    }
    match options.format {
        Some(Format::Fbx(encoding)) => {
            stack.export.file_type = ExportFileType::Fbx;
            stack.export.format = encoding;
        }
        Some(Format::Glb) => stack.export.file_type = ExportFileType::Glb,
        None => {}
    }
    if options.strip_custom_attributes {
        stack.export.strip_custom_attributes = true;
    }
    if let Some(tangents) = options.tangents {
        stack.export.glb_tangents = tangents;
    }
    stack.sanitize();
    if !stack.ops.iter().any(|op| op.enabled) {
        return Err(tr(k::OPTIMIZE_NOTHING_ENABLED).into_owned());
    }
    Ok((stack, notes))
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

    let result = process(
        &loaded,
        &stack,
        &|fraction| turn.progress(LOADED + (PROCESSED - LOADED) * fraction),
        &|warning| turn.warn(warning),
    )?;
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
    for note in export_notes(&exported.notes) {
        turn.note(note);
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
    use std::path::Path;

    use review_optimize::{LodParams, ReduceParams, preset};

    use super::*;
    use crate::args::{OverModels, read_line};

    /// The options for one model that `line` gives, beside a model and `--out out`.
    fn each(line: &str) -> EachModel {
        let line = format!("a.fbx --out out {line}");
        let read = read_line::<OverModels<Optimize>>(&line);
        read.unwrap_or_else(|problem| panic!("{line}: {problem}"))
            .own
            .each
    }

    /// Why `line`, beside a model and `--out out`, is refused.
    fn refusal(line: &str) -> String {
        let line = format!("a.fbx --out out {line}");
        read_line::<OverModels<Optimize>>(&line).expect_err(&line)
    }

    #[test]
    fn an_optimize_line_reads_every_option() {
        let read: OverModels<Optimize> = read_line(
            "a.fbx props --out out --preset p.json --lods 50%,0.25 --reduce 0.8 \
             --packaging file-per-lod --hierarchy flat --format ASCII --suffix _low \
             --tangents none --if-exists skip --replace-models",
        )
        .expect("a line");
        assert_eq!(read.inputs, ["a.fbx", "props"].map(PathBuf::from));
        let Optimize { each, run } = read.own;
        assert_eq!(each.out, PathBuf::from("out"));
        assert_eq!(each.preset, Some(PathBuf::from("p.json")));
        assert_eq!(
            each.lods,
            Some(Lods::Levels(vec![Target::Share(0.5), Target::Share(0.25)]))
        );
        assert_eq!(each.reduce, Some(Target::Share(0.8)));
        assert_eq!(each.packaging, Some(LodPackaging::FilePerLod));
        assert_eq!(each.hierarchy, Some(HierarchyMode::FlatBaked));
        assert_eq!(each.format, Some(Format::Fbx(FbxFormat::Ascii)));
        assert_eq!(each.tangents, Some(GlbTangents::Omit));
        assert_eq!(each.suffix, "_low");
        assert_eq!(run.if_exists, IfExists::Skip);
        assert!(run.replace_models);
    }

    /// A count is digits and a `t`, as a budget is written (`1500t`, `1500T`), and
    /// it mixes with shares in one chain; a fraction of a triangle, a zero or a bare
    /// `t` is refused with the count's own message.
    #[test]
    fn triangle_counts_are_read_with_a_t() {
        let each = each("--lods 750t,25%,375T --reduce 1500t");
        assert_eq!(
            each.lods,
            Some(Lods::Levels(vec![
                Target::Triangles(750),
                Target::Share(0.25),
                Target::Triangles(375)
            ]))
        );
        assert_eq!(each.reduce, Some(Target::Triangles(1500)));
        for bad in ["1.5t", "0t", "t", "-3t"] {
            let error = refusal(&format!("--reduce {bad}"));
            assert!(
                error.starts_with("--reduce takes a whole number of triangles between 1 and 100")
                    && error.contains(&format!("not \"{bad}\"")),
                "{bad}: the count's message, its values in their places: {error}"
            );
        }
    }

    /// The simplifier's settings without a preset: the error limit, the algorithm and
    /// the whole set of flags, by the Inspector's names, in any case; `none` is the
    /// empty set, and anything else is refused before a model is read.
    #[test]
    fn the_simplifiers_settings_are_read() {
        let line = "--reduce 400t --target-error 1 --simplifier standard \
                    --simplify-flags regularize,LOCK-BORDER,collapse-across-seams";
        let given = each(line);
        assert_eq!(given.target_error, Some(1.0));
        assert_eq!(given.simplifier, Some(SimplifyAlgorithm::Standard));
        assert_eq!(
            given.simplify_flags,
            Some(SimplifyFlags {
                regularize: true,
                lock_border: true,
                permissive: true,
                ..SimplifyFlags::default()
            })
        );
        let none = each("--reduce 0.5 --simplify-flags none");
        assert_eq!(none.simplify_flags, Some(SimplifyFlags::default()));
        assert!(
            refusal("--reduce 0.5 --simplify-flags regularize,smooth")
                .contains("lock-border|error-absolute"),
            "a wrong flag is answered with the flags there are"
        );
    }

    /// A quality limit is a percentage or a share, and `none` switches a preset's
    /// off; outside its range it is refused with the range.
    #[test]
    fn quality_limits_are_read() {
        let given = each("--reduce 0.5 --max-volume-change 5% --max-distance none");
        assert_eq!(given.max_volume_change, Some(Some(0.05)));
        assert_eq!(given.max_distance, Some(None));
        let error = refusal("--reduce 0.5 --max-volume-change 300%");
        assert!(error.contains("between 0.1% and 100%"), "{error}");
    }

    #[test]
    fn glb_and_its_options_reach_the_export_settings() {
        let glb = each("--reduce 0.5 --format glb --strip-custom-attributes");
        let (stack, _) = build_stack(&glb).expect("a stack");
        assert_eq!(stack.export.file_type, ExportFileType::Glb);
        assert!(stack.export.strip_custom_attributes);
    }

    /// What a model is written as follows from what it was read from, so a folder of
    /// both kinds keeps both; a preset saved with another model open does not turn a
    /// glTF into an FBX, and `--format` decides for every model.
    #[test]
    fn a_gltf_is_written_as_gltf_unless_the_line_says_what_to_write() {
        let written = |model: &str, line: &str, preset: ExportFileType| {
            let options = each(&format!("--reduce 0.5 {line}"));
            let (mut stack, _) = build_stack(&options).expect("a stack");
            if options.format.is_none() {
                stack.export.file_type = preset;
            }
            let model = Model {
                relative: PathBuf::from(model),
                path: Path::new("in").join(model),
                ending: String::new(),
            };
            let stack = stack_for(&model, &options, &stack);
            destination(&model, &options, stack.export.file_type)
        };
        use ExportFileType::{Fbx, Glb};
        let out = |file: &str| Path::new("out").join("props").join(file);
        for (model, line, preset, file) in [
            ("props/Rock.GLTF", "", Fbx, "Rock.glb"),
            ("props/Rock.glb", "", Fbx, "Rock.glb"),
            ("props/Rock.fbx", "", Fbx, "Rock.fbx"),
            ("props/Rock.fbx", "", Glb, "Rock.glb"),
            ("props/Rock.glb", "--format ascii", Fbx, "Rock.fbx"),
            ("props/Rock.FBX", "--format glb", Fbx, "Rock.glb"),
        ] {
            assert_eq!(written(model, line, preset), out(file), "{model} {line}");
        }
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
        let mut line = each(
            "--preset saved.json --target-error 1 --simplifier sloppy --simplify-flags regularize",
        );
        line.preset = Some(path.clone());
        let (built, _) = build_stack(&line).expect("a stack");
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
