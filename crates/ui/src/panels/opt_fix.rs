//! What the Opt workspace can do about a finding: which operation, and the
//! button under **How to fix it** that adds it to the list.
//!
//! The finding's own text (`rules-catalog.toml`) names the operation too, since
//! `review3d-cli` and Asset Check print that text where there is no button;
//! `tests/opt_fix.rs` holds the two together.

use review_audit::{AuditProfile, RuleId};
use review_optimize::stack::{HULL_VERTICES_MAX, HULL_VERTICES_MIN};
use review_optimize::{
    HullParams, LodParams, NormalParams, OpKind, ReduceParams, UnwrapParams, WeldParams,
};

use super::opt_stack::add_operation;
use crate::docs::Page;
use crate::keys::ui_audit as k;
use crate::opt_state::StackItem;
use crate::state::{UiState, WorkspaceMode};
use crate::theme::size;
use crate::widgets::{Tip, tip, wide_button};
use review_labels::opt::op_kind;

/// The operation that puts right what `rule` reports, or `None` where nothing in
/// Opt does. An operation that would also throw away work the finding says
/// nothing about - an unwrap for overlapping UVs, a shrinkwrap for a
/// non-manifold edge - is not an answer.
fn operation_for(rule: RuleId, profile: &AuditProfile) -> Option<OpKind> {
    Some(match rule {
        RuleId::DegenerateTriangles => OpKind::FilterTriangles,
        RuleId::DuplicateVertices => OpKind::Weld(WeldParams::default()),
        RuleId::MissingNormals | RuleId::InvertedNormals | RuleId::HardEdges => {
            OpKind::RecalculateNormals(NormalParams::default())
        }
        RuleId::TriangleBudget | RuleId::TriangleReduce => OpKind::Reduce(ReduceParams::default()),
        RuleId::TriangleLod | RuleId::LodBudget => OpKind::SimplifyLod(LodParams::default()),
        RuleId::UvStretch => OpKind::Unwrap(UnwrapParams::default()),
        // The objects and the limit the finding was judged by: with its own
        // starting values the operation could pass over the very mesh it was
        // added for.
        RuleId::ColliderVertices => {
            let config = profile.rule(rule);
            let mut hull = HullParams {
                objects: config.patterns("colliders").to_vec(),
                ..HullParams::default()
            };
            if let Some(max) = config.number("max") {
                hull.max_vertices = (max as u32).clamp(HULL_VERTICES_MIN, HULL_VERTICES_MAX);
            }
            OpKind::ConvexHull(hull)
        }
        _ => return None,
    })
}

/// The button that goes to Opt with that operation added and its settings open.
/// An operation of the kind that is already in the list is shown instead of
/// added a second time.
pub(super) fn button(ui: &mut egui::Ui, state: &mut UiState, rule: RuleId) {
    let Some(kind) = operation_for(rule, &state.aud.profile) else {
        return;
    };
    let name = review_localization::tr(op_kind(&kind)).into_owned();
    let listed = state
        .opt
        .stack
        .ops
        .iter()
        .find(|op| std::mem::discriminant(&op.kind) == std::mem::discriminant(&kind))
        .map(|op| op.id);
    let (label, description) = match listed {
        None => (k::fix_in_opt(name), k::FIX_IN_OPT_DESCRIPTION),
        Some(_) => (k::fix_in_opt_listed(name), k::FIX_IN_OPT_LISTED_DESCRIPTION),
    };
    ui.add_space(size::PANEL_ROW_GAP);
    let response = ui.add(wide_button(label.clone(), ui.available_width()));
    if tip(
        response,
        Tip::new(label)
            .describe(description)
            .page(Page::OptOperations),
    )
    .clicked()
    {
        state.mode = WorkspaceMode::Opt;
        match listed {
            None => add_operation(state, kind),
            Some(id) => state.select_stack_item(StackItem::Op(id)),
        }
    }
}
