//! The Inspector's Opt-workspace bodies: parameters for the operation selected
//! in the stack pane, the export settings, and per-object overrides. One file per
//! family of operations; this one has what they share and what is drawn when none
//! is selected.
//!
//! Every editor follows the same shape — copy the stored parameters out, let the
//! widgets edit the copy, and write back **only if the copy differs**. Writing
//! unconditionally would bump the stack revision every frame and reprocess the
//! mesh continuously, which is both the wrong result and an easy mistake to make
//! invisibly.

mod bakes;
mod cleanup;
mod export;
mod rebuild;
mod simplify;
mod unwrap;

use review_labels::opt::{op_description, op_kind};
use review_model::ModelData;
use review_optimize::OpKind;
use review_render::Selection;

use crate::docs::Page;
use crate::keys;
use crate::opt_state::{OptIntent, StackItem};
use crate::state::UiState;
use crate::theme::{color, size};
use crate::widgets::{panel_footer, tip_body};

/// What the Opt inspector emitted this frame.
#[derive(Debug, Clone, Default)]
pub(crate) struct OptInspectorOutput {
    pub intent: Option<OptIntent>,
    /// A parameter widget is being actively dragged, so `app` collapses the drag
    /// into one undo step.
    pub edit_active: bool,
}

pub(crate) fn body(
    ui: &mut egui::Ui,
    state: &mut UiState,
    model: &ModelData,
) -> OptInspectorOutput {
    let mut out = OptInspectorOutput::default();

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| match state.opt.selected {
            Some(StackItem::Op(id)) => operation_body(ui, state, id, model),
            Some(StackItem::ExportSettings) => out.intent = export::body(ui, state),
            None => node_body(ui, state, model),
        });

    // A slider handle being dragged keeps egui's pointer captured; the 3D
    // viewport is not an egui widget, so orbiting the camera never sets this.
    out.edit_active = ui.ctx().egui_is_using_pointer();
    out
}

/// Parameters for the selected operation.
fn operation_body(ui: &mut egui::Ui, state: &mut UiState, id: u64, model: &ModelData) {
    let Some(op) = state.opt.stack.op(id) else {
        ui.weak(keys::ui_opt::OPERATION_GONE);
        return;
    };
    let kind = op.kind.clone();
    let page = operation_page(&kind);

    ui.heading(egui::RichText::from(op_kind(&kind)));
    ui.add_space(size::PANEL_ROW_GAP);
    ui.label(egui::RichText::from(op_description(&kind)).color(color::TEXT_MUTED));
    ui.add_space(size::PANEL_ROW_GAP);
    ui.separator();

    let mut edited = match kind.clone() {
        OpKind::Weld(params) => cleanup::weld(ui, params).map(OpKind::Weld),
        OpKind::PruneComponents { error } => cleanup::prune(ui, error),
        OpKind::Overdraw { threshold } => cleanup::overdraw(ui, threshold),
        OpKind::Reduce(params) => simplify::reduce(ui, params).map(OpKind::Reduce),
        OpKind::Remesh(params) => rebuild::remesh(ui, params).map(OpKind::Remesh),
        OpKind::Shrinkwrap(params) => rebuild::shrinkwrap(ui, params).map(OpKind::Shrinkwrap),
        OpKind::ConvexHull(params) => rebuild::hull(ui, &params).map(OpKind::ConvexHull),
        OpKind::RecalculateNormals(params) => {
            rebuild::normals(ui, params).map(OpKind::RecalculateNormals)
        }
        OpKind::SimplifyLod(params) => simplify::lods(ui, params).map(OpKind::SimplifyLod),
        OpKind::BakeAo(params) => bakes::ao(ui, params).map(OpKind::BakeAo),
        OpKind::BakeWear(params) => bakes::wear(ui, params).map(OpKind::BakeWear),
        OpKind::Unwrap(params) => unwrap::settings(ui, &params, model).map(OpKind::Unwrap),
        // These three have nothing to configure — meshoptimizer exposes no knobs
        // for them, and inventing some would be worse than an honest note.
        OpKind::FilterTriangles | OpKind::VertexCache | OpKind::VertexFetch => {
            ui.add_space(size::PANEL_ROW_GAP);
            ui.weak(keys::ui_opt::NO_SETTINGS);
            None
        }
    };

    if let Some(page) = page {
        ui.separator();
        if panel_footer(ui, page).clicked() {
            edited = Some(starting_settings(&kind)).filter(|start| *start != kind);
        }
    }

    if let Some(kind) = edited {
        state.opt.edit_stack(|stack| {
            if let Some(op) = stack.op_mut(id) {
                op.kind = kind;
            }
        });
    }
}

/// The manual page on an operation's settings, or `None` for one that has none.
fn operation_page(kind: &OpKind) -> Option<Page> {
    Some(match kind {
        OpKind::Weld(_) | OpKind::PruneComponents { .. } | OpKind::Overdraw { .. } => {
            Page::OptOperations
        }
        OpKind::Reduce(_) | OpKind::SimplifyLod(_) => Page::OptSimplify,
        OpKind::Remesh(_) => Page::OptRemesh,
        OpKind::Shrinkwrap(_) => Page::OptShrinkwrap,
        OpKind::ConvexHull(_) => Page::OptHull,
        OpKind::RecalculateNormals(_) => Page::OptNormals,
        OpKind::BakeAo(_) => Page::OptAo,
        OpKind::BakeWear(_) => Page::OptWear,
        OpKind::Unwrap(_) => Page::OptUnwrap,
        OpKind::FilterTriangles | OpKind::VertexCache | OpKind::VertexFetch => return None,
    })
}

/// `kind` as **Add operation** would add it.
fn starting_settings(kind: &OpKind) -> OpKind {
    OpKind::ALL
        .into_iter()
        .map(|make| make())
        .find(|start| std::mem::discriminant(start) == std::mem::discriminant(kind))
        .expect("every operation can be added")
}

/// With no stack row selected, the Inspector offers the selected object's
/// per-object overrides — the other half of what Opt does with a selection.
fn node_body(ui: &mut egui::Ui, state: &mut UiState, model: &ModelData) {
    let Selection::Node(index) = state.selection else {
        ui.weak(keys::ui_opt::SELECT_SOMETHING);
        return;
    };

    let name = model
        .nodes
        .get(index)
        .map(|node| node.name.clone())
        .unwrap_or_else(|| keys::ui_opt::unnamed_node(index as f64));
    ui.heading(name);
    ui.add_space(size::PANEL_ROW_GAP);
    ui.label(egui::RichText::from(keys::ui_opt::OBJECT_OVERRIDES).color(color::TEXT_MUTED));
    ui.add_space(size::PANEL_ROW_GAP);
    ui.separator();
    ui.add_space(size::PANEL_ROW_GAP);

    let mut exclude = state
        .opt
        .stack
        .node_override(index)
        .is_some_and(|entry| entry.exclude);
    if ui
        .checkbox(&mut exclude, keys::ui_opt::EXCLUDE)
        .on_hover_ui(|ui| tip_body(ui, keys::ui_opt::EXCLUDE, keys::ui_opt::EXCLUDE_DESCRIPTION))
        .changed()
    {
        state.opt.edit_stack(|stack| {
            stack.node_override_mut(index).exclude = exclude;
            stack.prune_overrides();
        });
    }
}
