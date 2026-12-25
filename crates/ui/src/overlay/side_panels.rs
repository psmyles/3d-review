//! The Outliner and the Inspector, docked at the window's edges, and which of the
//! workspaces' own bodies each of them holds.

use review_model::ModelData;
use review_render::Selection;

use crate::aud_state::AuditIntent;
use crate::opt_state::OptIntent;
use crate::panels;
use crate::state::{UiState, WorkspaceMode};
use crate::theme::size;

/// The result of laying out the dockable side panels: the Inspector's emitted
/// intents (material edit / texture import / assign / clear / remove) plus the
/// live widths of the open panels, used to inset the floating viewport chrome
/// (gizmo / stats) so it doesn't land over a panel.
pub(super) struct SidePanelLayout {
    pub(super) inspector: panels::inspector::InspectorOutput,
    /// The Opt workspace's own emissions: the preset / export intents raised by
    /// the stack pane or the Opt inspector, and its drag-coalescing hint.
    pub(super) opt: OptEmission,
    /// The Aud workspace's emissions: the profile / report intents and its
    /// drag-coalescing hint.
    pub(super) aud: AudEmission,
    pub(super) left_inset: f32,
    pub(super) right_inset: f32,
}

/// What the Aud panels raised this frame.
#[derive(Debug, Clone, Default)]
pub(super) struct AudEmission {
    pub(super) intent: Option<AuditIntent>,
    pub(super) edit_active: bool,
}

/// What the Opt panels raised this frame.
#[derive(Debug, Clone, Default)]
pub(super) struct OptEmission {
    pub(super) intent: Option<OptIntent>,
    pub(super) edit_active: bool,
}

/// Draw the dockable Outliner (left) and Inspector (right) side panels and return
/// the Inspector's material edit plus the panels' live widths. Both are native
/// `egui::Panel`s — resizable by dragging their inner edge, with egui owning
/// the width across frames — and both are gated on the one
/// [`UiState::side_panels_open`] flag, so the pair opens and closes together. The
/// Outliner mutates [`UiState::selection`] directly; the Inspector returns an
/// intent for `app` to apply (invariant 2).
pub(super) fn draw_side_panels(
    root: &mut egui::Ui,
    state: &mut UiState,
    model: &ModelData,
) -> SidePanelLayout {
    // Measure the selection's influence once per frame, before either panel reads
    // it (the Inspector shows it; the scan is far too heavy to repeat per repaint).
    state.sync_bone_influence(model);
    // Keep the current texture in range before the Textures tab and the
    // Inspector read it: a removed texture may have shrunk the pool.
    if state.texture_view.selected >= state.texture_pool.len() {
        state.texture_view.selected = 0;
    }

    let opt_mode = state.mode == WorkspaceMode::Opt;
    let aud_mode = state.mode == WorkspaceMode::Aud;
    let mut opt = OptEmission::default();
    let mut aud = AudEmission::default();

    let mut left_inset = 0.0;
    if state.side_panels_open {
        let response = egui::Panel::left("outliner_panel")
            .resizable(true)
            .default_size(size::SIDE_PANEL_DEFAULT_WIDTH)
            .size_range(size::SIDE_PANEL_MIN_WIDTH..=size::OUTLINER_MAX_WIDTH)
            .show(root, |ui| {
                // In Opt the left panel is split horizontally: the operation
                // stack takes a resizable band at the bottom and the scene tree
                // keeps the rest. A nested `Panel` is egui's own primitive for
                // this, so egui owns the divider drag and the split height across
                // frames exactly as it owns the side panel's width.
                //
                // Both nested panels are already inside the side panel's frame,
                // whose fill and margin they would otherwise repeat: a default
                // `CentralPanel` adds 8pt on every side, which pushed the
                // Outliner's tabs down and in, in this workspace alone. So the
                // tree's panel draws no frame of its own, and the stack keeps only
                // its vertical margin — every workspace's Outliner, and both
                // halves of this one, share the side panel's single inset.
                if opt_mode {
                    let mut stack_frame = egui::Frame::side_top_panel(ui.style());
                    stack_frame.inner_margin.left = 0;
                    stack_frame.inner_margin.right = 0;
                    let stack = egui::Panel::bottom("opt_stack_pane")
                        .frame(stack_frame)
                        .resizable(true)
                        .default_size(size::OPT_STACK_DEFAULT_HEIGHT)
                        .size_range(size::OPT_STACK_MIN_HEIGHT..=size::OPT_STACK_MAX_HEIGHT)
                        .show(ui, |ui| panels::opt_stack::body(ui, state));
                    if stack.inner.is_some() {
                        opt.intent = stack.inner;
                    }
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ui, |ui| panels::outliner::body(ui, state, model));
                } else {
                    aud.intent = panels::outliner::body(ui, state, model);
                }
            });
        left_inset = response.response.rect.width();
    }

    let mut right_inset = 0.0;
    let mut inspector = panels::inspector::InspectorOutput::default();
    if state.side_panels_open {
        let response = egui::Panel::right("inspector_panel")
            .resizable(true)
            .default_size(size::SIDE_PANEL_DEFAULT_WIDTH)
            .size_range(size::SIDE_PANEL_MIN_WIDTH..=size::OUTLINER_MAX_WIDTH)
            .show(root, |ui| {
                pinned_to_panel_width(ui, |ui| {
                    // Opt retargets the Inspector at whatever the stack pane has
                    // selected — an operation's parameters, the export settings,
                    // or the selected object's overrides. A material selection
                    // still reaches the material editor, since Opt keeps the full
                    // 3D chrome and materials remain inspectable.
                    if opt_mode && !matches!(state.selection, Selection::Material(_)) {
                        let out = panels::opt_inspector::body(ui, state, model);
                        opt.intent = opt.intent.take().or(out.intent);
                        opt.edit_active |= out.edit_active;
                        panels::inspector::InspectorOutput::default()
                    } else if aud_mode && panels::aud_inspector::wants_inspector(state) {
                        // Aud retargets the Inspector at the focused finding or
                        // the profile; a part selected in the Scene tab or the
                        // viewport still gets the ordinary part view.
                        let out = panels::aud_inspector::body(ui, state, model);
                        aud.intent = aud.intent.take().or(out.intent);
                        aud.edit_active |= out.edit_active;
                        panels::inspector::InspectorOutput::default()
                    } else {
                        panels::inspector::body(ui, state, model)
                    }
                })
            });
        right_inset = response.response.rect.width();
        inspector = response.inner;
    }

    SidePanelLayout {
        inspector,
        opt,
        aud,
        left_inset,
        right_inset,
    }
}

/// Lay a side panel's body out at exactly the width the panel already has, so
/// what the body happens to be showing never decides how wide the panel is.
///
/// egui's `Panel` takes its frame from the body's measured size and stores it as
/// the panel's width for the next frame. A body narrower than the panel shrank it
/// (a one-line "nothing selected" left the Inspector 262pt wide in 3D and 196pt in
/// Tex, against 300pt in Opt), and one wider grew it (Opt's export settings, 329pt)
/// — so the Inspector changed width with every workspace and selection. Here the
/// whole rect is claimed up front and the body goes into a child `Ui` over it,
/// whose size is never reported back, the way the widgets' value box bounds a
/// number: the panel is only ever as wide as the user dragged it. Anything that
/// still overflows is cut off at the panel's edge, which egui already clips it to.
fn pinned_to_panel_width<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let rect = ui.available_rect_before_wrap();
    ui.allocate_space(rect.size());
    let mut body = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    add(&mut body)
}

#[cfg(test)]
mod tests {
    use review_render::OrbitCamera;

    use super::*;
    use crate::draw_overlay;
    use crate::opt_state::StackItem;

    /// Where the first Outliner tab lands with `mode` up, after the overlay has
    /// settled (egui sizes panels from the previous pass).
    fn first_tab_rect(mode: WorkspaceMode) -> egui::Rect {
        let ctx = egui::Context::default();
        crate::theme::init_style(&ctx);
        let model = review_model::demo_cube_model();
        let mut state = UiState {
            mode,
            ..UiState::default()
        };
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1600.0, 900.0),
            )),
            ..Default::default()
        };
        for _ in 0..3 {
            let mut output = ctx.run_ui(input(), |ui| {
                draw_overlay(ui, &mut state, OrbitCamera::default(), &model, None, None);
            });
            output.textures_delta.clear();
        }
        let id = egui::Id::new(panels::outliner::TAB_STRIP_ID).with(("tab", 0_usize));
        ctx.read_response(id)
            .unwrap_or_else(|| panic!("{mode:?}: no Outliner tab was laid out"))
            .rect
    }

    /// The Inspector's width once the overlay has settled with `setup` applied.
    fn inspector_width(setup: impl FnOnce(&mut UiState)) -> f32 {
        let ctx = egui::Context::default();
        crate::theme::init_style(&ctx);
        let model = review_model::demo_cube_model();
        let mut state = UiState::default();
        setup(&mut state);
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1600.0, 900.0),
            )),
            ..Default::default()
        };
        // Panels size from the previous pass, and a grid learns its columns a
        // pass late too, so a few passes let any growth show.
        for _ in 0..4 {
            let mut output = ctx.run_ui(input(), |ui| {
                draw_overlay(ui, &mut state, OrbitCamera::default(), &model, None, None);
            });
            output.textures_delta.clear();
        }
        egui::containers::panel::PanelState::load(&ctx, egui::Id::new("inspector_panel"))
            .expect("the Inspector was laid out")
            .size()
            .x
    }

    /// The Inspector is one width in every workspace, whatever it is showing.
    ///
    /// egui's `Panel` stores its body's measured width as its own, so a body that
    /// did not fill the panel shrank it (262pt in 3D, 196pt in Tex) and one that
    /// overflowed grew it (Opt's export settings, 329pt) — against 300pt in Opt
    /// and Aud, which fill it.
    #[test]
    fn the_inspector_is_one_width_in_every_workspace() {
        let expected = size::SIDE_PANEL_DEFAULT_WIDTH;
        let check = |what: &str, width: f32| {
            assert!(
                (width - expected).abs() < 0.5,
                "{what}: the Inspector is {width}pt wide, not {expected}pt"
            );
        };
        for mode in WorkspaceMode::ALL {
            check(
                &format!("{mode:?}"),
                inspector_width(|state| state.mode = mode),
            );
        }
        check(
            "a selected part",
            inspector_width(|state| state.selection = Selection::Node(0)),
        );
        check(
            "the Aud profile",
            inspector_width(|state| {
                state.mode = WorkspaceMode::Aud;
                state.aud.profile_open = true;
            }),
        );
        check(
            "the Opt export settings",
            inspector_width(|state| {
                state.mode = WorkspaceMode::Opt;
                state.opt.selected = Some(StackItem::ExportSettings);
            }),
        );
        for make in review_optimize::OpKind::ALL {
            check(
                make().label(),
                inspector_width(|state| {
                    state.mode = WorkspaceMode::Opt;
                    let id = state.opt.edit_stack_with(|stack| stack.push_op(make()));
                    state.opt.selected = Some(StackItem::Op(id));
                }),
            );
        }
    }

    /// The Outliner's tab strip sits at the same place in every workspace.
    ///
    /// Opt nests the tree in a `CentralPanel` under its operation stack, and a
    /// default one repeats the side panel's frame — 8pt more on every side, so the
    /// tabs alone in that workspace sat lower and narrower than everywhere else.
    #[test]
    fn the_outliner_tabs_sit_at_one_place_in_every_workspace() {
        let reference = first_tab_rect(WorkspaceMode::ThreeD);
        for mode in [
            WorkspaceMode::Uv,
            WorkspaceMode::Texture,
            WorkspaceMode::Opt,
        ] {
            let rect = first_tab_rect(mode);
            assert_eq!(
                rect.min, reference.min,
                "{mode:?}: the tab strip starts at {:?}, not where 3D's does ({:?})",
                rect.min, reference.min
            );
            assert_eq!(
                rect.height(),
                reference.height(),
                "{mode:?}: tab height differs"
            );
        }
    }
}
