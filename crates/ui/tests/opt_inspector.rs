//! The settings of an operation in the Opt list, as the Inspector shows them.

use review_optimize::OpKind;
use review_ui::{StackItem, WorkspaceMode};

mod common;
use common::Harness;

/// `kind` with one of its settings changed, or `None` for one that has none.
fn edited(kind: &OpKind) -> Option<OpKind> {
    let mut kind = kind.clone();
    match &mut kind {
        OpKind::Weld(params) => params.compare_normals ^= true,
        OpKind::PruneComponents { error } => *error *= 2.0,
        OpKind::Overdraw { threshold } => *threshold *= 2.0,
        OpKind::Reduce(params) => params.target.target_ratio *= 0.5,
        OpKind::Remesh(params) => params.sharp_edges ^= true,
        OpKind::Shrinkwrap(params) => params.keep_largest_shell ^= true,
        OpKind::ConvexHull(params) => params.max_vertices /= 2,
        OpKind::RecalculateNormals(params) => params.crease_angle *= 0.5,
        OpKind::SimplifyLod(params) => params.levels.truncate(1),
        OpKind::BakeAo(params) => params.intensity *= 0.5,
        OpKind::BakeWear(params) => params.concave ^= true,
        OpKind::Unwrap(params) => params.rotate ^= true,
        OpKind::FilterTriangles | OpKind::VertexCache | OpKind::VertexFetch => return None,
    }
    Some(kind)
}

/// The Inspector on `kind`, the one operation in the list, in a window tall
/// enough to show all of its settings without scrolling.
fn selected(kind: OpKind) -> Harness {
    let mut harness = Harness::new();
    harness.window.y = 2400.0;
    harness.state.mode = WorkspaceMode::Opt;
    let id = harness
        .state
        .opt
        .edit_stack_with(|stack| stack.push_op(kind));
    harness.state.opt.selected = Some(StackItem::Op(id));
    for _ in 0..3 {
        harness.pass(Vec::new());
    }
    harness
}

/// Whichever operation it is, its settings go back to how **Add operation** makes
/// it. With nothing to put back the button edits nothing, because an edit runs the
/// whole list again.
#[test]
fn an_operation_goes_back_to_its_starting_settings() {
    for make in OpKind::ALL {
        let start = make();
        let Some(changed) = edited(&start) else {
            assert!(!selected(start).painted("Reset all"), "nothing to reset");
            continue;
        };
        assert_ne!(changed, start, "a setting was changed");

        let mut harness = selected(changed);
        harness.click_text("Reset all");
        assert_eq!(harness.state.opt.stack.ops[0].kind, start);

        let revision = harness.state.opt.stack_revision;
        harness.click_text("Reset all");
        assert_eq!(harness.state.opt.stack_revision, revision, "{start:?}");
    }
}
