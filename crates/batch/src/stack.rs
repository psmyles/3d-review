//! The operation stack a run gives its models: a preset, matched to each model's
//! objects, the triangle targets a command line lays over it, and the run itself.

use std::borrow::Cow;
use std::cell::RefCell;
use std::io::ErrorKind;
use std::path::Path;

use review_labels::opt::{explain_opt_error, explain_opt_warning, repair_notes};
use review_model::{ENGINE_VERTEX_BYTES, ModelData};
use review_optimize::{
    LodLevel, LodParams, OpKind, OptProgress, OptStack, OptStage, ProcessInput, ProcessedResult,
    RebindReport, ReduceParams, TargetMode, preset, process_with_progress,
};

use serde::{Deserialize, Serialize};

use crate::keys::batch as k;
use crate::load::Loaded;
use crate::notices::opt_warnings;
use crate::starters::{self, STARTERS};

/// The preset saved at `path`, or the one of that name that comes with the tool
/// ([`starters`]), and what reading it had to leave out, in words: only a preset
/// edited by hand breaks the stack's rules, and a run says so rather than do
/// something other than what the file reads as.
pub fn load_preset(path: &Path) -> Result<(OptStack, Vec<String>), String> {
    let unreadable = |reason: String| {
        k::PresetUnreadable {
            file: path.display().to_string(),
            reason,
        }
        .text()
    };
    let json = match starters::named(path) {
        Some(starter) => Cow::Borrowed(starter.json),
        None => std::fs::read_to_string(path)
            .map(Cow::Owned)
            .map_err(|error| {
                // A bare word is a name rather than a file somebody saved.
                let a_name = path.extension().is_none() && path.components().count() == 1;
                let names = STARTERS.iter().map(|starter| starter.name);
                unreadable(match a_name && error.kind() == ErrorKind::NotFound {
                    true => k::no_such_starter(names.collect::<Vec<_>>().join(", ")),
                    false => error.to_string(),
                })
            })?,
    };
    let (stack, repairs) = preset::from_json_with_repairs(&json)
        .map_err(|error| unreadable(explain_opt_error(&error)))?;
    let notes = repair_notes(repairs).into_iter().map(|note| {
        let file = path.display().to_string();
        k::PresetNote { file, note }.text()
    });
    Ok((stack, notes.collect()))
}

/// `stack` as it applies to `model`, and what became of its per-object settings:
/// they name objects of the model the preset was saved from, and are matched to
/// this one's by name, as Load preset does. `None` for a stack that has none.
pub fn for_model(stack: &OptStack, model: &ModelData) -> (OptStack, Option<RebindReport>) {
    let mut stack = stack.clone();
    if stack.overrides.is_empty() {
        return (stack, None);
    }
    let rebind = stack.rebind_to_model(&model.nodes);
    (stack, Some(rebind))
}

/// One triangle target, as `--lods` and `--reduce` take it: a share of the
/// triangles (`0.5`, `50%`) or a number of them (`1500t`), which is how a game
/// states a budget. Either is measured against the mesh the operation starts from.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Target {
    Share(f32),
    Triangles(u32),
}

/// `--lods`: the chain to make, or none at all.
#[derive(Debug, Clone, PartialEq)]
pub enum Lods {
    None,
    Levels(Vec<Target>),
}

/// Aim `level` at `target`: a share or a count, the other of the two kept as
/// it was, as the Inspector keeps both.
fn aim(level: &mut LodLevel, target: Target) {
    match target {
        Target::Share(ratio) => {
            level.target_mode = TargetMode::Ratio;
            level.target_ratio = ratio;
        }
        Target::Triangles(count) => {
            level.target_mode = TargetMode::Triangles;
            level.target_triangles = count;
        }
    }
}

/// `--lods`: the stack's LOD chain becomes these levels, or is switched off. A
/// level the preset already has keeps its error limit; a new one gets the one
/// before it, which is what the Inspector's "add level" does.
pub fn set_lods(stack: &mut OptStack, lods: &Lods) {
    let targets = match lods {
        Lods::None => {
            for op in &mut stack.ops {
                if matches!(op.kind, OpKind::SimplifyLod(_)) {
                    op.enabled = false;
                }
            }
            return;
        }
        Lods::Levels(targets) => targets,
    };
    let chain = |existing: &[LodLevel]| {
        let mut levels: Vec<LodLevel> = Vec::with_capacity(targets.len());
        for (index, &target) in targets.iter().enumerate() {
            let target_error = existing.get(index).map_or_else(
                || {
                    levels
                        .last()
                        .map_or(LodLevel::default().target_error, |previous| {
                            previous.target_error
                        })
                },
                |level| level.target_error,
            );
            let mut level = LodLevel {
                target_error,
                ..LodLevel::default()
            };
            aim(&mut level, target);
            levels.push(level);
        }
        levels
    };
    if let Some(op) = stack
        .ops
        .iter_mut()
        .find(|op| matches!(op.kind, OpKind::SimplifyLod(_)))
    {
        op.enabled = true;
        if let OpKind::SimplifyLod(params) = &mut op.kind {
            params.levels = chain(&params.levels);
        }
        return;
    }
    let defaults = LodParams::default();
    let params = LodParams {
        levels: chain(&defaults.levels),
        ..defaults
    };
    insert(stack, OpKind::SimplifyLod(params), false);
}

/// `--reduce`: the stack's Reduce takes this target, or one is added.
pub fn set_reduce(stack: &mut OptStack, target: Target) {
    if let Some(op) = stack
        .ops
        .iter_mut()
        .find(|op| matches!(op.kind, OpKind::Reduce(_)))
    {
        op.enabled = true;
        if let OpKind::Reduce(params) = &mut op.kind {
            aim(&mut params.target, target);
        }
        return;
    }
    let mut params = ReduceParams::default();
    aim(&mut params.target, target);
    insert(stack, OpKind::Reduce(params), true);
}

/// Add an operation the command line asked for where it does what it says: in
/// front of the reorders (vertex cache, overdraw, fetch), which only pay off
/// when nothing changes the triangles after them - and, for a Reduce, in front
/// of the LOD chain too, so every level is made from the reduced model.
fn insert(stack: &mut OptStack, kind: OpKind, before_lods: bool) {
    stack.push_op(kind);
    let added = stack.ops.len() - 1;
    let target = stack.ops[..added].iter().position(|op| {
        matches!(
            op.kind,
            OpKind::VertexCache | OpKind::Overdraw { .. } | OpKind::VertexFetch
        ) || (before_lods && matches!(op.kind, OpKind::SimplifyLod(_)))
    });
    if let Some(target) = target {
        stack.reorder(added, target as isize - added as isize);
    }
}

/// How many levels a run of `stack` produces: level 0, plus the LOD chain's.
pub fn level_count(stack: &OptStack) -> usize {
    stack
        .lod_params()
        .map_or(1, |params| 1 + params.levels.len())
}

/// Run `stack` over a model as the Opt workspace does, or say why it could not. The
/// stack is the model's own already ([`for_model`]).
///
/// `progress` hears how far through it is (`0.0..=1.0`), and `warn` each of the run's
/// warnings once, in words: one about work that is about to start comes before it,
/// while the run can still be stopped, and the rest when it is done.
pub fn process(
    loaded: &Loaded,
    stack: &OptStack,
    progress: &dyn Fn(f32),
    warn: &dyn Fn(String),
) -> Result<ProcessedResult, String> {
    let enabled: Vec<&OpKind> = stack
        .ops
        .iter()
        .filter(|op| op.enabled)
        .map(|op| &op.kind)
        .collect();
    let said = RefCell::new(Vec::new());
    let result = process_with_progress(
        ProcessInput {
            model: &loaded.model,
            stack,
            render_vertex_size: ENGINE_VERTEX_BYTES,
            // Nothing is hidden: there is no Outliner. A bake that should leave an
            // object out is a preset with that object excluded.
            hidden_nodes: &[],
            extras: loaded.extras.as_ref(),
        },
        &|update| {
            if let Some(warning) = update.warning {
                warn(explain_opt_warning(warning));
                said.borrow_mut().push(warning.clone());
            }
            progress(run_fraction(&enabled, update));
        },
    )
    .map_err(|error| explain_opt_error(&error))?;
    let said = said.into_inner();
    let rest = result
        .warnings
        .iter()
        .filter(|&warning| !said.contains(warning));
    for text in opt_warnings(&rest.cloned().collect::<Vec<_>>()) {
        warn(text);
    }
    Ok(result)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(stack: &OptStack) -> Vec<&'static str> {
        stack.ops.iter().map(|op| op.kind.label()).collect()
    }

    fn shares(shares: &[f32]) -> Lods {
        Lods::Levels(shares.iter().copied().map(Target::Share).collect())
    }

    #[test]
    fn lods_alone_make_a_chain_with_one_error_limit() {
        let mut stack = OptStack::default();
        set_lods(&mut stack, &shares(&[0.5, 0.25, 0.1, 0.05]));
        let params = stack.lod_params().expect("a LOD op");
        let levels: Vec<(f32, f32)> = params
            .levels
            .iter()
            .map(|level| (level.target_ratio, level.target_error))
            .collect();
        // The first three keep the defaults' limits; the fourth takes the third's.
        assert_eq!(
            levels,
            [(0.5, 0.01), (0.25, 0.01), (0.1, 0.01), (0.05, 0.01)]
        );
        assert_eq!(level_count(&stack), 5);
    }

    #[test]
    fn no_lods_switches_the_presets_chain_off() {
        let mut stack = OptStack::default();
        stack.push_op(OpKind::SimplifyLod(LodParams::default()));
        stack.push_op(OpKind::VertexCache);
        set_lods(&mut stack, &Lods::None);
        assert!(stack.lod_params().is_none());
        assert_eq!(level_count(&stack), 1);
        assert!(stack.ops[1].enabled, "only the chain goes off");
    }

    #[test]
    fn an_added_reduce_goes_before_the_chain_and_an_added_chain_before_the_reorders() {
        let mut stack = OptStack::default();
        stack.push_op(OpKind::SimplifyLod(LodParams::default()));
        stack.push_op(OpKind::VertexCache);
        set_reduce(&mut stack, Target::Share(0.5));
        assert_eq!(
            kinds(&stack)[0],
            OpKind::Reduce(ReduceParams::default()).label()
        );

        let mut stack = OptStack::default();
        stack.push_op(OpKind::VertexCache);
        set_lods(&mut stack, &shares(&[0.5]));
        assert_eq!(
            kinds(&stack),
            [
                OpKind::SimplifyLod(LodParams::default()).label(),
                OpKind::VertexCache.label()
            ]
        );
    }

    /// Counts land in the same levels shares do, with the error limits the chain
    /// would have given shares, and a Reduce takes one too; a level keeps the share
    /// it had, so switching it back in the Inspector gives back what it was.
    #[test]
    fn counts_aim_the_chain_and_the_reduce() {
        let mut stack = OptStack::default();
        let lods = Lods::Levels(vec![Target::Triangles(750), Target::Share(0.25)]);
        set_lods(&mut stack, &lods);
        set_reduce(&mut stack, Target::Triangles(1500));
        let params = stack.lod_params().expect("a LOD op");
        assert_eq!(params.levels[0].target_mode, TargetMode::Triangles);
        assert_eq!(params.levels[0].target_triangles, 750);
        assert_eq!(
            params.levels[0].target_ratio, 0.5,
            "the default share is kept"
        );
        assert_eq!(params.levels[1].target_mode, TargetMode::Ratio);
        assert_eq!(params.levels[1].target_ratio, 0.25);
        let reduce = stack
            .ops
            .iter()
            .find_map(|op| match &op.kind {
                OpKind::Reduce(params) => Some(params),
                _ => None,
            })
            .expect("a Reduce");
        assert_eq!(reduce.target.target_mode, TargetMode::Triangles);
        assert_eq!(reduce.target.target_triangles, 1500);
    }
}
