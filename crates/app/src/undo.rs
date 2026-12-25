//! The unified undo/redo system (a snapshot / memento stack + an `impl App`
//! block).
//!
//! Every *document edit* the user makes — Outliner selection, mesh hide/unhide,
//! material parameters, texture slot bindings, and the scene texture pool — is
//! captured as a single [`EditSnapshot`]. The [`UndoStack`] keeps a baseline plus
//! an undo/redo history of those snapshots; `Ctrl+Z` / `Ctrl+Y` (or
//! `Ctrl+Shift+Z`) restore one. *View* state (camera, grid/shading/AA/AO/
//! tonemap/environment, UV/Tex viewports) is deliberately **not** captured.
//!
//! Why snapshots, not a command pattern: `app` is the single coordinator that
//! owns/touches all of this state (invariant 2), and the heavy parts already have
//! cheap monotonic change-detection (the renderer's `material_revision`, and an
//! app-side `texture_revision`). A snapshot design is what makes the system
//! **extensible** — a new undoable field is one line in [`EditSnapshot`], one line
//! in [`App::capture_edit_state`], and one line in [`App::restore_edit_state`];
//! no per-action inverse-command code. Whether a value is undoable at all is
//! decided, and tested, in `state_rules`. The material table and texture pool are the
//! only large parts and are **structurally shared** across snapshots via `Arc`,
//! re-cloned only when their revision says they actually changed, so a
//! selection-only edit costs almost nothing.
//!
//! Recording is driven once per frame by [`App::observe_edit_state`] (top of
//! `render`, so it sees what the UI committed on the frame before): it builds the
//! live snapshot and lets the stack diff it against the baseline. A
//! change to a cheap field (selection/solo/hidden) or a revision bump (materials /
//! pool) is caught automatically — that is the extensibility win. The lone special
//! case is a continuous drag (a material slider / color-picker), coalesced into a
//! single undo step via the `dragging` flag so a drag isn't 30 entries.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use review_optimize::OptStack;
use review_render::{DecodedImage, MaterialState, Selection};

use crate::App;

mod carry;

pub(crate) use carry::FileMaterials;

/// Cap on each of the undo / redo stacks, so a long editing session can't grow
/// them unbounded. Older entries fall off the bottom once the cap is reached.
const UNDO_LIMIT: usize = 128;

/// The memory the undo steps may keep beside the state on screen: about six 4K
/// textures with their mips. A texture taken out of the pool stays in every step
/// from before, or Undo could not bring it back, so a count of steps bounds
/// nothing.
const UNDO_BYTES: usize = 512 << 20;

/// The app-side texture pool captured in a snapshot: the ordered pool membership
/// plus the decoded-image cache. Images are shared by `Arc`, so cloning this for a
/// snapshot bumps refcounts rather than copying pixels.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct TexturePool {
    pub pool: Vec<PathBuf>,
    pub cache: HashMap<PathBuf, Arc<DecodedImage>>,
}

/// One captured point of all undoable document state. Cheap fields are stored by
/// value; the heavy material table + texture pool are stored behind `Arc` and
/// shared across snapshots that didn't change them (gated by the revision tags).
#[derive(Debug, Clone)]
pub(crate) struct EditSnapshot {
    selection: Selection,
    /// The Outliner's bone multi-selection, in click order. Part of the document
    /// state because it drives what the skeleton overlay highlights and what the
    /// skin-weight heat map paints — undoing a selection should restore all of it,
    /// not just the primary node.
    selected_bones: Vec<usize>,
    /// The mesh/group multi-selection, in click order — the twin of
    /// `selected_bones` for everything that is not a bone, and document state
    /// for the same reason: undoing a selection should restore all of it, not
    /// just the primary node the scalar names.
    selected_nodes: Vec<usize>,
    solo: bool,
    hidden_meshes: HashSet<usize>,
    /// The renderer's editable material table (scalar params + texture slot
    /// bindings). `material_revision` is the change tag — equal revisions mean
    /// equal tables, so the `Arc` is shared instead of re-cloned.
    materials: Arc<Vec<MaterialState>>,
    material_revision: u64,
    /// The scene texture pool + decode cache, tagged by `texture_revision`.
    textures: Arc<TexturePool>,
    texture_revision: u64,
    /// The Opt workspace's operation stack, tagged by `opt_revision`. Document
    /// state like the rest: the operations, their parameters, the per-object
    /// overrides and the export settings all undo together. The *results* of
    /// running it are not captured — they are derived, and restoring the stack
    /// reprocesses them.
    opt_stack: Arc<OptStack>,
    opt_revision: u64,
    /// The audit profile, tagged by `audit_profile_revision`: its switches,
    /// severities and limits undo like the Opt stack does. The report is not
    /// captured — it is derived, and restoring the profile re-runs the audit.
    audit_profile: Arc<review_audit::AuditProfile>,
    audit_profile_revision: u64,
}

impl EditSnapshot {
    /// The empty baseline used before any model is loaded.
    fn empty() -> Self {
        Self {
            selection: Selection::None,
            selected_bones: Vec::new(),
            selected_nodes: Vec::new(),
            solo: false,
            hidden_meshes: HashSet::new(),
            materials: Arc::new(Vec::new()),
            material_revision: 0,
            textures: Arc::new(TexturePool::default()),
            texture_revision: 0,
            opt_stack: Arc::new(OptStack::default()),
            opt_revision: 0,
            audit_profile: Arc::new(review_audit::AuditProfile::default()),
            audit_profile_revision: 0,
        }
    }

    /// Whether two snapshots represent different document state. The cheap fields
    /// compare by value; the heavy parts compare by their monotonic revision tag
    /// (any mutation bumps it), so this never deep-compares the material table or
    /// the texture cache.
    fn differs(&self, other: &EditSnapshot) -> bool {
        // Named without a `..`, so a new field does not compile until it is
        // compared here, or tagged by a revision that is.
        let Self {
            selection,
            selected_bones,
            selected_nodes,
            solo,
            hidden_meshes,
            materials: _,
            material_revision,
            textures: _,
            texture_revision,
            opt_stack: _,
            opt_revision,
            audit_profile: _,
            audit_profile_revision,
        } = other;
        self.selection != *selection
            || self.selected_bones != *selected_bones
            || self.selected_nodes != *selected_nodes
            || self.solo != *solo
            || self.hidden_meshes != *hidden_meshes
            || self.material_revision != *material_revision
            || self.texture_revision != *texture_revision
            || self.opt_revision != *opt_revision
            || self.audit_profile_revision != *audit_profile_revision
    }
}

/// The undo/redo history: a committed `baseline` plus two stacks of snapshots, and
/// an open-drag transaction used to coalesce a continuous edit into one step.
#[derive(Debug)]
pub(crate) struct UndoStack {
    undo: Vec<EditSnapshot>,
    redo: Vec<EditSnapshot>,
    /// The last committed state. The next observation diffs against this.
    baseline: EditSnapshot,
    /// The pre-drag baseline while a continuous drag is in progress: captured once
    /// at drag start, committed as a single entry when the drag ends.
    drag_open: Option<EditSnapshot>,
    /// How much memory the undo steps may keep ([`UNDO_BYTES`]).
    budget: usize,
}

impl UndoStack {
    pub(crate) fn new() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            baseline: EditSnapshot::empty(),
            drag_open: None,
            budget: UNDO_BYTES,
        }
    }

    /// Drop all history and adopt a fresh baseline (another model opened, or none):
    /// the stored snapshots reference the previous model's indices / materials.
    fn reset(&mut self, baseline: EditSnapshot) {
        self.undo.clear();
        self.redo.clear();
        self.drag_open = None;
        self.baseline = baseline;
    }

    fn baseline(&self) -> &EditSnapshot {
        &self.baseline
    }

    fn set_baseline(&mut self, baseline: EditSnapshot) {
        self.baseline = baseline;
    }

    /// Fold this frame's live snapshot into the history. `dragging` is true while a
    /// material slider / color-picker is being actively dragged, which collapses
    /// the whole drag into one undo step.
    fn observe(&mut self, live: EditSnapshot, dragging: bool) {
        if dragging {
            // Open the transaction once (capturing the pre-drag baseline) and hold
            // off recording; the live edits still apply, we just don't push a step
            // per intermediate value. Keep the baseline current so the post-drag
            // diff is pre-drag vs final.
            if self.drag_open.is_none() {
                self.drag_open = Some(self.baseline.clone());
            }
            self.baseline = live;
            return;
        }
        // A drag that just ended is a single step, from the state before it, if it
        // changed anything net; any other edit is one from the last state. Either
        // way the redo branch is gone.
        let before_drag = self.drag_open.take();
        if before_drag
            .as_ref()
            .unwrap_or(&self.baseline)
            .differs(&live)
        {
            let before = before_drag.unwrap_or_else(|| self.baseline.clone());
            self.push_undo_entry(before);
            self.redo.clear();
            self.baseline = live;
            self.trim();
        } else {
            self.baseline = live;
        }
    }

    /// Let the oldest steps go until the rest keep within the budget. The newest
    /// stays whatever it holds, so the last edit can always be undone.
    ///
    /// Only a new edit comes here. Undo and redo move between states that were on
    /// screen, and a step gone from under a redo would be one that never comes
    /// back.
    fn trim(&mut self) {
        while self.undo.len() > 1 && self.held_bytes() > self.budget {
            self.undo.remove(0);
        }
    }

    /// The memory the undo steps keep beside the state on screen: each decoded
    /// texture and each material table once, however many steps share it.
    fn held_bytes(&self) -> usize {
        let mut tables = HashSet::from([Arc::as_ptr(&self.baseline.materials)]);
        let mut images: HashSet<*const DecodedImage> = bound_images(&self.baseline.materials)
            .chain(self.baseline.textures.cache.values())
            .map(Arc::as_ptr)
            .collect();
        let mut bytes = 0;
        for step in &self.undo {
            let bound = if tables.insert(Arc::as_ptr(&step.materials)) {
                bytes += size_of_val(step.materials.as_slice());
                step.materials.as_slice()
            } else {
                &[]
            };
            for image in bound_images(bound).chain(step.textures.cache.values()) {
                if images.insert(Arc::as_ptr(image)) {
                    bytes += image.byte_size();
                }
            }
        }
        bytes
    }

    /// Pop the most recent undo step, banking `current` for redo. Returns the
    /// snapshot the caller should restore, or `None` when nothing can be undone.
    fn pop_undo(&mut self, current: EditSnapshot) -> Option<EditSnapshot> {
        let target = self.undo.pop()?;
        self.push_redo_entry(current);
        Some(target)
    }

    /// Pop the most recent redo step, banking `current` back onto undo.
    fn pop_redo(&mut self, current: EditSnapshot) -> Option<EditSnapshot> {
        let target = self.redo.pop()?;
        self.push_undo_entry(current);
        Some(target)
    }

    fn push_undo_entry(&mut self, snapshot: EditSnapshot) {
        if self.undo.len() >= UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.undo.push(snapshot);
    }

    fn push_redo_entry(&mut self, snapshot: EditSnapshot) {
        if self.redo.len() >= UNDO_LIMIT {
            self.redo.remove(0);
        }
        self.redo.push(snapshot);
    }
}

/// The decoded texture in every filled slot of `table`.
fn bound_images(table: &[MaterialState]) -> impl Iterator<Item = &Arc<DecodedImage>> {
    let slots = table.iter().flat_map(|state| state.textures.iter());
    slots.flatten().map(|binding| &binding.image)
}

impl App {
    /// Build the live snapshot of all undoable state, reusing the baseline's `Arc`s
    /// for the heavy parts whose revision tag hasn't moved (the cheap path: a
    /// selection edit shares the same material / texture `Arc`s as before).
    fn capture_edit_state(&self) -> EditSnapshot {
        let prev = self.undo.baseline();

        let material_revision = self
            .renderer
            .as_ref()
            .map_or(0, |renderer| renderer.material_revision());
        let materials = if prev.material_revision == material_revision {
            Arc::clone(&prev.materials)
        } else {
            let states = self
                .renderer
                .as_ref()
                .map_or_else(Vec::new, |renderer| renderer.material_states().to_vec());
            Arc::new(states)
        };

        let textures = if prev.texture_revision == self.textures.revision {
            Arc::clone(&prev.textures)
        } else {
            Arc::new(TexturePool {
                pool: self.textures.pool.clone(),
                cache: self.textures.cache.clone(),
            })
        };

        EditSnapshot {
            selection: self.ui.selection,
            selected_bones: self.ui.selected_bones.clone(),
            selected_nodes: self.ui.selected_nodes.clone(),
            solo: self.ui.solo,
            hidden_meshes: self.ui.hidden_meshes.clone(),
            materials,
            material_revision,
            textures,
            texture_revision: self.textures.revision,
            // The stack already lives behind an `Arc` in the UI, so capturing it
            // is a refcount bump; the revision tag is what `differs` compares.
            opt_stack: Arc::clone(&self.ui.opt.stack),
            opt_revision: self.ui.opt.stack_revision,
            audit_profile: Arc::clone(&self.ui.aud.profile),
            audit_profile_revision: self.ui.aud.profile_revision,
        }
    }

    /// Restore all undoable state from a snapshot (the undo/redo target). Replaces
    /// the renderer's whole material table (re-uploaded on the next frame when its
    /// revision bumps), the texture pool + decode cache, and the UI's selection /
    /// solo / hidden set, then re-registers disk watches and refreshes the UI
    /// mirrors. The decoded images live in the snapshot by `Arc`, so a texture
    /// removed from the pool since is rebound correctly.
    fn restore_edit_state(&mut self, snapshot: &EditSnapshot) {
        // Named without a `..`, so a new field does not compile until it is put
        // back here. A revision is not: it says that something changed, and this
        // changes it again.
        let EditSnapshot {
            selection,
            selected_bones,
            selected_nodes,
            solo,
            hidden_meshes,
            materials,
            material_revision: _,
            textures,
            texture_revision: _,
            opt_stack,
            opt_revision: _,
            audit_profile,
            audit_profile_revision: _,
        } = snapshot;
        self.ui.selection = *selection;
        self.ui.selected_bones.clone_from(selected_bones);
        self.ui.selected_nodes.clone_from(selected_nodes);
        // The anchor is interaction state, not document state: a restored set has
        // no meaningful "last clicked row", so the next Shift-click starts fresh.
        self.ui.row_anchor = None;
        self.ui.solo = *solo;
        self.ui.hidden_meshes.clone_from(hidden_meshes);
        // Any restored selection should frame the part first on the next `F`.
        self.frame_showing_selection = false;

        if let Some(renderer) = self.renderer.as_mut() {
            renderer.restore_materials((**materials).clone());
        }

        self.textures.pool.clone_from(&textures.pool);
        self.textures.cache.clone_from(&textures.cache);
        // The pool/cache changed wholesale; bump so the next capture rebuilds the
        // textures `Arc` for the baseline rather than reusing a stale one.
        self.textures.revision = self.textures.revision.wrapping_add(1);
        // Re-watch each restored path's directory (idempotent per directory; stale
        // extra watches on no-longer-pooled dirs are harmless — a reload event for
        // an unbound path is a no-op).
        let pooled: Vec<PathBuf> = self.textures.pool.clone();
        for path in &pooled {
            self.watch_texture(path);
        }

        // Restoring either bumps its revision, which `sync_audit` and `sync_opt`
        // see on the next frame and turn into a run — so undoing an operation puts
        // the matching mesh back in the viewport without a separate mechanism.
        // Skipped when nothing about them changed, so an unrelated undo (a
        // material tweak, say) runs nothing again for no reason.
        if !Arc::ptr_eq(&self.ui.aud.profile, audit_profile) {
            self.ui.aud.set_profile(Arc::clone(audit_profile));
        }
        if !Arc::ptr_eq(&self.ui.opt.stack, opt_stack) {
            self.ui.opt.set_stack(Arc::clone(opt_stack));
        }

        self.refresh_materials();
        self.refresh_texture_pool();
        self.redraw.requested = true;
    }

    /// Drop all undo/redo history and rebaseline to the current state. Called after
    /// another model has replaced the one on screen and cleared selection /
    /// materials / the texture pool, so the stored snapshots (old model's indices)
    /// can't be restored. The same model opened again keeps its history
    /// ([`Self::carry_review`]).
    pub(crate) fn reset_undo_history(&mut self) {
        self.frame_showing_selection = false;
        self.drag_in_progress = false;
        let baseline = self.capture_edit_state();
        self.undo.reset(baseline);
    }

    /// Take the state on screen as the one the next edit is compared with, once
    /// something other than an edit has changed it (the last step of an undo).
    /// Without it the next observation would record that change as an edit.
    pub(crate) fn rebaseline(&mut self) {
        let baseline = self.capture_edit_state();
        self.undo.set_baseline(baseline);
    }

    /// Record any edit committed since the last frame into the undo history. Run
    /// once per frame at the top of `render`, before this frame's egui pass: an
    /// Outliner click / material edit lands during the egui run, so it's observed
    /// (and recorded) on the following frame.
    pub(crate) fn observe_edit_state(&mut self) {
        let live = self.capture_edit_state();
        // Reset the `F`-frame toggle whenever the selection itself changes, so a
        // fresh selection frames the part first (was piggybacked on the old
        // selection-only recorder).
        if live.selection != self.undo.baseline().selection {
            self.frame_showing_selection = false;
        }
        let dragging = self.drag_in_progress;
        self.undo.observe(live, dragging);
    }

    /// Commit any edit not yet folded into the history before an undo/redo. The
    /// per-frame observer runs at the top of `render`, so an edit (or a just-ended
    /// drag) made since the last frame isn't recorded yet; flushing here makes
    /// `Ctrl+Z`/`Ctrl+Y` correct regardless of render timing. The user released the
    /// pointer to press the chord, so any open drag has genuinely ended.
    fn flush_pending_edit(&mut self) {
        self.drag_in_progress = false;
        self.observe_edit_state();
    }

    /// Undo the most recent edit (`Ctrl+Z`).
    pub(crate) fn undo(&mut self) {
        self.flush_pending_edit();
        let current = self.capture_edit_state();
        if let Some(target) = self.undo.pop_undo(current) {
            self.show_step(&target);
        }
    }

    /// Redo the most recently undone edit (`Ctrl+Y` / `Ctrl+Shift+Z`).
    pub(crate) fn redo(&mut self) {
        self.flush_pending_edit();
        let current = self.capture_edit_state();
        if let Some(target) = self.undo.pop_redo(current) {
            self.show_step(&target);
        }
    }

    /// Put `step`, where an undo or a redo arrived, on screen.
    ///
    /// Something selected again takes the Inspector and the viewport's highlight,
    /// as the click that first selected it did: from the audit finding looked at
    /// since, or from an Opt operation. A step about something else leaves those
    /// where they are.
    fn show_step(&mut self, step: &EditSnapshot) {
        let ui = &self.ui;
        let selects = step.selection != ui.selection
            || step.selected_nodes != ui.selected_nodes
            || step.selected_bones != ui.selected_bones;
        self.restore_edit_state(step);
        if selects && self.ui.has_selection() {
            self.ui.release_stack_selection();
        }
        self.rebaseline();
    }
}

#[cfg(test)]
mod tests {
    use review_audit::RuleId;
    use review_ui::{AuditFocus, HoverTarget, SelectMode, apply_pick};

    use super::*;
    use crate::test_scene::{Paint, Part, TestScene, part, viewer};

    /// Build a snapshot carrying just the fields the stack diffs on, so the pure
    /// stack logic can be exercised without a renderer / GPU.
    fn snap(selection: Selection, material_revision: u64, texture_revision: u64) -> EditSnapshot {
        EditSnapshot {
            selection,
            selected_bones: Vec::new(),
            selected_nodes: Vec::new(),
            solo: false,
            hidden_meshes: HashSet::new(),
            materials: Arc::new(Vec::new()),
            material_revision,
            textures: Arc::new(TexturePool::default()),
            texture_revision,
            opt_stack: Arc::new(OptStack::default()),
            opt_revision: 0,
            audit_profile: Arc::new(review_audit::AuditProfile::default()),
            audit_profile_revision: 0,
        }
    }

    /// A snapshot differing from [`snap`]'s baseline only in its Opt stack tag.
    fn opt_snap(opt_revision: u64) -> EditSnapshot {
        EditSnapshot {
            opt_revision,
            ..snap(Selection::None, 0, 0)
        }
    }

    #[test]
    fn an_opt_stack_edit_is_a_recordable_change() {
        assert!(
            opt_snap(1).differs(&opt_snap(0)),
            "a stack edit must be undoable"
        );
        assert!(!opt_snap(3).differs(&opt_snap(3)));
    }

    #[test]
    fn discrete_edits_each_record_one_step() {
        let mut stack = UndoStack::new();
        stack.reset(snap(Selection::None, 0, 0));

        // Two distinct selection changes → two undo entries.
        stack.observe(snap(Selection::Node(1), 0, 0), false);
        stack.observe(snap(Selection::Node(2), 0, 0), false);
        assert_eq!(stack.undo.len(), 2);
        assert!(stack.redo.is_empty());

        // An unchanged observation records nothing.
        stack.observe(snap(Selection::Node(2), 0, 0), false);
        assert_eq!(stack.undo.len(), 2);
    }

    #[test]
    fn undo_then_redo_round_trips_and_new_edit_clears_redo() {
        let mut stack = UndoStack::new();
        stack.reset(snap(Selection::None, 0, 0));
        stack.observe(snap(Selection::Node(1), 0, 0), false);
        stack.observe(snap(Selection::Material(3), 0, 0), false);

        // Undo restores the prior target and banks the current for redo.
        let target = stack.pop_undo(snap(Selection::Material(3), 0, 0)).unwrap();
        assert_eq!(target.selection, Selection::Node(1));
        assert_eq!(stack.redo.len(), 1);
        stack.set_baseline(target);

        // Redo returns to where we were.
        let target = stack.pop_redo(snap(Selection::Node(1), 0, 0)).unwrap();
        assert_eq!(target.selection, Selection::Material(3));
        stack.set_baseline(target);

        // A fresh edit after an undo clears the redo branch.
        let _ = stack.pop_undo(snap(Selection::Material(3), 0, 0));
        stack.set_baseline(snap(Selection::Node(1), 0, 0));
        assert!(!stack.redo.is_empty());
        stack.observe(snap(Selection::Node(9), 0, 0), false);
        assert!(stack.redo.is_empty());
    }

    #[test]
    fn a_continuous_drag_collapses_to_one_step() {
        let mut stack = UndoStack::new();
        stack.reset(snap(Selection::None, 0, 0));

        // A material slider drag bumps the revision every frame while `dragging`.
        stack.observe(snap(Selection::None, 1, 0), true);
        stack.observe(snap(Selection::None, 2, 0), true);
        stack.observe(snap(Selection::None, 3, 0), true);
        // No steps recorded mid-drag.
        assert!(stack.undo.is_empty());

        // Releasing the drag commits exactly one step (pre-drag → final).
        stack.observe(snap(Selection::None, 3, 0), false);
        assert_eq!(stack.undo.len(), 1);
        assert_eq!(stack.undo[0].material_revision, 0);
    }

    /// Replacing the model clears the Opt stack's per-object overrides, which is
    /// a stack edit. The rebaseline has to come after it: taken before, the
    /// next frame records the clear as a step, and Ctrl+Z puts the outgoing
    /// model's node-index overrides onto the new one.
    #[test]
    fn a_new_model_leaves_nothing_to_undo() {
        let mut app = crate::App::default();
        app.observe_edit_state();
        let before = app.ui.opt.stack_revision;
        app.reset_to_start_state();
        assert_ne!(
            app.ui.opt.stack_revision, before,
            "the reset is expected to touch the stack, or this test proves nothing"
        );
        app.observe_edit_state();
        assert!(app.undo.undo.is_empty(), "a load is not an edit");
        let revision = app.ui.opt.stack_revision;
        app.undo();
        assert_eq!(
            app.ui.opt.stack_revision, revision,
            "Ctrl+Z restores nothing"
        );
    }

    /// The audit profile restored at launch is where the session starts. With
    /// the baseline taken before it, Ctrl+Z on the start screen put the default
    /// profile back — and the settled-profile save then wrote it over the saved
    /// one. `main` rebaselines after the restore, as this does.
    #[test]
    fn a_restored_profile_cannot_be_undone() {
        let mut app = crate::App::default();
        let restored = review_audit::AuditProfile::builtin(review_audit::Engine::Unreal);
        app.ui.aud.set_profile(Arc::new(restored.clone()));
        app.reset_undo_history();
        app.undo();
        assert_eq!(*app.ui.aud.profile, restored);
        assert!(app.undo.undo.is_empty() && app.undo.redo.is_empty());
    }

    /// A state with one texture in it, of `bytes`, tagged `revision`.
    fn showing(bytes: usize, revision: u64) -> EditSnapshot {
        let image = DecodedImage {
            width: 1,
            height: 1,
            rgba: vec![0; bytes],
            rgba_linear: None,
            source_channels: 4,
            source_bit_depth: 8,
            source_format: "test",
            mips: Default::default(),
        };
        let path = PathBuf::from("texture.png");
        EditSnapshot {
            textures: Arc::new(TexturePool {
                pool: vec![path.clone()],
                cache: HashMap::from([(path, Arc::new(image))]),
            }),
            ..snap(Selection::None, 0, revision)
        }
    }

    /// Every texture replaced by hand stays in the steps before, so an afternoon
    /// of trying them out would keep them all. The oldest steps go first, and the
    /// last edit can be undone whatever it takes.
    #[test]
    fn the_oldest_steps_go_when_they_hold_too_much() {
        let mut stack = UndoStack::new();
        stack.budget = 250;
        stack.reset(showing(100, 0));
        stack.observe(showing(100, 1), false);
        stack.observe(showing(100, 2), false);
        assert_eq!((stack.undo.len(), stack.held_bytes()), (2, 200));

        stack.observe(showing(100, 3), false);
        assert_eq!((stack.undo.len(), stack.held_bytes()), (2, 200));
        assert_eq!(stack.undo[0].texture_revision, 1, "the oldest went");

        stack.observe(showing(1000, 4), false);
        stack.observe(showing(1, 5), false);
        assert_eq!((stack.undo.len(), stack.held_bytes()), (1, 1000));
    }

    /// What is on screen is in memory anyway, and what several steps share is
    /// there once. A material edit costs the table it changed.
    #[test]
    fn the_history_holds_only_what_it_keeps_alive() {
        let mut stack = UndoStack::new();
        let start = EditSnapshot {
            materials: Arc::new(vec![MaterialState::default(); 3]),
            ..showing(100, 0)
        };
        stack.reset(start.clone());
        for node in 1..4 {
            let selected = EditSnapshot {
                selection: Selection::Node(node),
                ..start.clone()
            };
            stack.observe(selected, false);
        }
        assert_eq!((stack.undo.len(), stack.held_bytes()), (3, 0));

        let edited = EditSnapshot {
            materials: Arc::new(vec![MaterialState::default(); 3]),
            material_revision: 1,
            ..start
        };
        stack.observe(edited, false);
        assert_eq!(stack.held_bytes(), 3 * size_of::<MaterialState>());
    }

    /// A part Undo selects again takes over from the finding looked at since, as a
    /// click on it does. A step about something else leaves the Inspector to
    /// whatever has it: the finding, or a texture picked over the selected part.
    #[test]
    fn a_part_selected_again_takes_over_from_a_finding() {
        let scene = TestScene::new("undo_finding");
        let wood = [Paint("Wood", [0.5; 3], None)];
        scene.export(&[Part("Body", None, "Wood")], &wood);
        let mut app = viewer();
        scene.open_in(&mut app);
        let body = part(&app, "Body");
        let finding = Some(AuditFocus::Rule(RuleId::NonManifoldEdges));

        apply_pick(
            &mut app.ui,
            Some(HoverTarget::Node(body)),
            SelectMode::default(),
        );
        app.observe_edit_state();
        app.ui.select_audit_focus(finding);
        app.observe_edit_state();
        app.undo();
        assert_eq!(app.ui.selection, Selection::Node(body));
        assert_eq!(app.ui.aud.focus, None);

        let hide_and_undo = |app: &mut App| {
            app.observe_edit_state();
            app.ui.hidden_meshes.insert(body);
            app.observe_edit_state();
            app.undo();
            assert!(app.ui.hidden_meshes.is_empty(), "the step was undone");
        };
        app.ui.texture_view.inspected = true;
        hide_and_undo(&mut app);
        assert!(app.ui.texture_view.inspected);

        app.ui.select_audit_focus(finding);
        hide_and_undo(&mut app);
        assert_eq!(app.ui.aud.focus, finding);
    }

    #[test]
    fn a_drag_that_nets_no_change_records_nothing() {
        let mut stack = UndoStack::new();
        stack.reset(snap(Selection::None, 5, 0));
        // Pointer held but the value never moved (same revision throughout).
        stack.observe(snap(Selection::None, 5, 0), true);
        stack.observe(snap(Selection::None, 5, 0), false);
        assert!(stack.undo.is_empty());
    }
}
