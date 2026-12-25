//! The settings of an operation in the Opt list, as the Inspector shows them.

use review_localization::catalog;
use review_optimize::{ExportFileType, OpKind, ShrinkwrapMethod, UvLayout};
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

/// The settings' names among what the last pass had to cut short. A dropdown may
/// cut what is picked in it, since its list shows the whole of it.
fn cut_off_names(harness: &Harness) -> Vec<&String> {
    let names: Vec<_> = catalog::MESSAGES
        .iter()
        .filter(|message| message.file == "ui-opt" && message.vars.is_empty())
        .map(|message| review_localization::tr(review_localization::Key::new(message.id, None)))
        .collect();
    harness
        .cut_off
        .iter()
        .filter(|text| names.iter().any(|name| name == *text))
        .collect()
}

/// The names share one column, which cuts a longer one short: "Keep existing wh..."
/// leaves the reader to guess.
#[test]
fn every_settings_name_is_shown_whole() {
    let mut kinds: Vec<OpKind> = OpKind::ALL.into_iter().map(|make| make()).collect();
    // The rows a different choice in the same settings brings up.
    kinds.extend(kinds.clone().into_iter().filter_map(|mut kind| {
        match &mut kind {
            OpKind::Unwrap(params) => {
                params.layout = UvLayout::Tiled;
                params.align_to_reference = true;
            }
            OpKind::Shrinkwrap(params) => params.set_method(ShrinkwrapMethod::Voxel),
            _ => return None,
        }
        Some(kind)
    }));
    for kind in kinds {
        let mut harness = selected(kind.clone());
        if harness.painted("Quality limits") {
            harness.click_text("Quality limits");
            for _ in 0..30 {
                harness.pass(Vec::new());
            }
            assert!(harness.painted("Limit distance"), "the limits are open");
        }
        assert_eq!(cut_off_names(&harness), Vec::<&String>::new(), "{kind:?}");
    }

    for file_type in ExportFileType::ALL {
        let mut harness = selected(OpKind::VertexCache);
        harness
            .state
            .opt
            .edit_stack(|stack| stack.export.file_type = file_type);
        harness.state.opt.selected = Some(StackItem::ExportSettings);
        for _ in 0..3 {
            harness.pass(Vec::new());
        }
        assert!(harness.painted("Export settings"));
        assert_eq!(cut_off_names(&harness), Vec::<&String>::new());
    }
}
