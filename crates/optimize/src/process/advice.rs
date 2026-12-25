//! What the order of a stack is worth saying: the orders that work and are
//! rarely what was meant. Each gives a correct mesh, so this is advice rather
//! than a reorder.

use crate::Warnings;
use crate::notice::OptWarning;
use crate::stack::{OpInstance, OpKind, OptStack, RemeshTopology};

/// Report what the order of `stack`'s enabled operations is worth saying.
pub(super) fn on_order(stack: &OptStack, warnings: &mut Warnings) {
    let ops: Vec<&OpInstance> = stack.ops.iter().filter(|op| op.enabled).collect();
    let last_simplify = ops.iter().rposition(|op| op.kind.simplifies());

    let simplified_later = &ops[..last_simplify.unwrap_or(0)];
    for op in simplified_later {
        if let Some(advice) = baked_too_early(&op.kind) {
            warnings.push(advice);
        }
    }

    // A simplifier clears the polygon carry, which for a remeshed piece means
    // throwing away the quads that were the point of running it.
    let last_remesh = ops
        .iter()
        .rposition(|op| matches!(op.kind, OpKind::Remesh(_)));
    if let (Some(remesh), Some(simplify)) = (last_remesh, last_simplify)
        && remesh < simplify
        && makes_quads(stack, ops[remesh])
    {
        warnings.push(OptWarning::QuadsLostToSimplify);
    }

    // A wrap replaces the object outright, so everything above it was work on
    // geometry that no longer exists. Worth saying once: the pairing the two
    // operations exist for is Shrinkwrap *then* Remesh, and the other order is
    // the mistake that looks most like it should work.
    let first_shrinkwrap = ops
        .iter()
        .position(|op| matches!(op.kind, OpKind::Shrinkwrap(_)));
    if let Some(shrinkwrap) = first_shrinkwrap
        && ops[..shrinkwrap].iter().any(|op| op.kind.alters_geometry())
    {
        warnings.push(OptWarning::ShrinkwrapBelowShapeChange);
    }
}

/// Whether `remesh` makes quads of any object: all of them, or one whose own
/// settings ask for it.
fn makes_quads(stack: &OptStack, remesh: &OpInstance) -> bool {
    let quads = |op: &OpInstance| matches!(&op.kind, OpKind::Remesh(params) if params.topology == RemeshTopology::Quads);
    let overrides = stack.overrides.iter().flat_map(|entry| &entry.ops);
    quads(remesh) || overrides.filter(|op| op.id == remesh.id).any(quads)
}

/// What a bake with a simplifier somewhere below it is told. The points that
/// survive keep their colors, so nothing is wrong with the result, but the
/// colors describe the mesh as it was before it was simplified.
fn baked_too_early(kind: &OpKind) -> Option<OptWarning> {
    match kind {
        OpKind::BakeAo(_) => Some(OptWarning::BakeBeforeSimplify),
        OpKind::BakeWear(_) => Some(OptWarning::WearBeforeSimplify),
        OpKind::Weld(_)
        | OpKind::FilterTriangles
        | OpKind::PruneComponents { .. }
        | OpKind::Reduce(_)
        | OpKind::Remesh(_)
        | OpKind::Shrinkwrap(_)
        | OpKind::ConvexHull(_)
        | OpKind::RecalculateNormals(_)
        | OpKind::SimplifyLod(_)
        | OpKind::Unwrap(_)
        | OpKind::VertexCache
        | OpKind::Overdraw { .. }
        | OpKind::VertexFetch => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stack::{BakeAoParams, BakeWearParams, LodParams, ReduceParams, RemeshParams};

    /// What `ops`' order is told, top to bottom, all of them switched on.
    fn advice(ops: &[OpKind]) -> Vec<OptWarning> {
        let mut stack = OptStack::default();
        for op in ops {
            stack.push_op(op.clone());
        }
        advice_of(&stack)
    }

    fn advice_of(stack: &OptStack) -> Vec<OptWarning> {
        let mut warnings = Warnings::default();
        on_order(stack, &mut warnings);
        warnings.into_vec()
    }

    /// Either bake is told to move below either simplifier, and neither once it
    /// has, or while one of the two is switched off.
    #[test]
    fn a_bake_above_a_simplifier_is_told_to_move() {
        let bakes = [
            (
                OpKind::BakeAo(BakeAoParams::default()),
                OptWarning::BakeBeforeSimplify,
            ),
            (
                OpKind::BakeWear(BakeWearParams::default()),
                OptWarning::WearBeforeSimplify,
            ),
        ];
        let simplifiers = [
            OpKind::Reduce(ReduceParams::default()),
            OpKind::SimplifyLod(LodParams::default()),
        ];
        for (bake, told) in &bakes {
            for simplifier in &simplifiers {
                assert_eq!(
                    advice(&[bake.clone(), simplifier.clone()]),
                    std::slice::from_ref(told),
                    "{} above {}",
                    bake.label(),
                    simplifier.label()
                );
                assert_eq!(advice(&[simplifier.clone(), bake.clone()]), []);

                for switched_off in 0..2 {
                    let mut stack = OptStack::default();
                    stack.push_op(bake.clone());
                    stack.push_op(simplifier.clone());
                    stack.ops[switched_off].enabled = false;
                    assert_eq!(advice_of(&stack), []);
                }
            }
        }
    }
    /// Quads are said to be lost only where there were quads to lose: a Remesh to
    /// triangles loses nothing to a simplifier below it.
    #[test]
    fn quads_are_lost_only_where_there_were_quads() {
        let remesh = |topology| {
            OpKind::Remesh(RemeshParams {
                topology,
                ..RemeshParams::default()
            })
        };
        let (triangles, quads) = (
            remesh(RemeshTopology::Triangles),
            remesh(RemeshTopology::Quads),
        );
        let reduce = OpKind::Reduce(ReduceParams::default());
        let lost = [OptWarning::QuadsLostToSimplify];
        assert_eq!(advice(&[quads.clone(), reduce.clone()]), lost);
        assert_eq!(advice(&[triangles.clone(), reduce.clone()]), []);
        assert_eq!(advice(&[reduce.clone(), quads.clone()]), []);

        // One object made of quads by its own settings.
        let mut stack = OptStack::default();
        let id = stack.push_op(triangles);
        stack.push_op(reduce);
        stack.node_override_mut(5).ops.push(OpInstance {
            id,
            enabled: true,
            kind: quads,
        });
        assert_eq!(advice_of(&stack), lost);
    }
}
