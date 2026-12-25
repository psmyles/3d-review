//! Keeping the review when the model's file changes on disk (an `impl App`
//! block).
//!
//! An artist exports the model again while it is open here. What they did to it
//! in the viewer has to still be there afterwards: material edits, textures
//! assigned by hand, hidden parts, the selection, per-object Opt settings, and
//! the undo history of all of it.
//!
//! **What comes from a file is never an undo step; it is written into every
//! step.** Each step, the state on screen included, is written over onto the
//! file as it is now, so it is always a step about the model on screen, and
//! Undo can never bring back something of a version that is gone. That holds for
//! the model opened again ([`App::carry_review`]), for its own textures, which
//! land a moment after it ([`App::set_file_textures`]), and for any texture read
//! again because it was saved ([`App::show_texture_file`]).
//!
//! **An edit is what differs from the file.** A step holds a whole material
//! table, the file's values and the user's side by side. [`FileMaterials`] is
//! the table the file gives on its own: a value equal to it was never edited, so
//! it becomes what the file says now, and any other is the user's, and stays.
//!
//! Parts and materials are found again by name ([`crate::rematch`]). What was
//! done to one that is gone leaves the history with it, and is named on a card
//! ([`App::dropped_edits`]).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use review_model::ModelData;
use review_optimize::OptStack;
use review_render::{DecodedImage, ImportedTexture, MaterialState, Selection, TextureBinding};
use review_ui::NoticeKind;

use super::{EditSnapshot, TexturePool, UndoStack};
use crate::loading::file_label;
use crate::rematch::Rematch;
use crate::{App, keys};

/// What the file on screen says its materials are, before anyone edits them.
#[derive(Debug, Default)]
pub(crate) struct FileMaterials {
    /// The table the model loads with, before its textures are found.
    plain: Vec<MaterialState>,
    /// The same with the file's textures bound. Between a reload and its
    /// textures landing it holds the previous version's in their place, so the
    /// model does not flash untextured each time it is saved.
    textured: Vec<MaterialState>,
    /// The pool paths of the textures in [`Self::textured`].
    textures: Vec<PathBuf>,
}

/// A decoded texture, under its pool path.
type NamedImage = (PathBuf, Arc<DecodedImage>);

impl UndoStack {
    /// Every step of the history, the current state among them, and the one a
    /// drag in progress started from.
    fn steps_mut(&mut self) -> impl Iterator<Item = &mut EditSnapshot> {
        self.undo
            .iter_mut()
            .chain(&mut self.redo)
            .chain(&mut self.drag_open)
            .chain(std::iter::once(&mut self.baseline))
    }

    /// Every texture some step holds, the current state's among them.
    pub(crate) fn texture_paths(&self) -> HashSet<&PathBuf> {
        let steps = self.undo.iter().chain(&self.redo).chain(&self.drag_open);
        steps
            .chain(std::iter::once(&self.baseline))
            .flat_map(|step| step.textures.cache.keys())
            .collect()
    }

    /// Have every step that holds the texture at `path` hold it as `image`, the
    /// file's pixels as they are now.
    fn show_texture(&mut self, path: &Path, image: &Arc<DecodedImage>) {
        let images = [(path.to_path_buf(), Arc::clone(image))];
        let tables = self.steps_mut().map(|step| &mut step.materials);
        rewrite_shared(tables.filter(|table| shows(table, path)), |table| {
            let mut table = table.clone();
            show_images(&mut table, &images);
            table
        });
        let pools = self.steps_mut().map(|step| &mut step.textures);
        rewrite_shared(pools.filter(|pool| pool.cache.contains_key(path)), |pool| {
            let mut pool = pool.clone();
            pool.cache.extend(images.iter().cloned());
            pool
        });
    }

    /// The renderer's table went from the revision `was` to `now` without an
    /// edit. A step that had the old one has the new one, and any other goes on
    /// differing: an edit made since the last frame is still recorded.
    fn retag_materials(&mut self, was: u64, now: u64) {
        for step in self.steps_mut() {
            if step.material_revision == was {
                step.material_revision = now;
            }
        }
    }

    /// Write every step over onto the next version of the model: its parts and
    /// materials are where `moved` says, and its file gives the table `now` where
    /// this version's gave `was`.
    fn carry_to_model(&mut self, moved: &Rematch, was: &[MaterialState], now: &[MaterialState]) {
        for step in self.steps_mut() {
            step.move_parts(moved);
        }
        rewrite_shared(self.steps_mut().map(|step| &mut step.materials), |table| {
            carry_table(table, was, now, |material| moved.material(material))
        });
        rewrite_shared(self.steps_mut().map(|step| &mut step.opt_stack), |stack| {
            carry_overrides(stack, moved)
        });
        self.drop_empty_steps();
    }

    /// Write the file's own textures, `images`, into every step: into the pool,
    /// and into every slot nobody changed from what the file had there.
    fn carry_to_textures(
        &mut self,
        was: &FileMaterials,
        now: &FileMaterials,
        images: &[NamedImage],
    ) {
        rewrite_shared(self.steps_mut().map(|step| &mut step.materials), |table| {
            let mut table = carry_table(table, &was.textured, &now.textured, Some);
            show_images(&mut table, images);
            table
        });
        for step in self.steps_mut() {
            step.textures = Arc::new(carry_pool(
                &step.textures,
                &step.materials,
                &was.textures,
                images,
            ));
        }
        self.drop_empty_steps();
    }

    /// Drop the steps that change nothing any more, because what they changed
    /// has gone with a part or a material: an Undo has to do something.
    fn drop_empty_steps(&mut self) {
        // Both stacks have the step next to the current state on top.
        for stack in [&mut self.undo, &mut self.redo] {
            let mut kept: Vec<EditSnapshot> = Vec::with_capacity(stack.len());
            for step in stack.drain(..).rev() {
                if !step.same_state(kept.last().unwrap_or(&self.baseline)) {
                    kept.push(step);
                }
            }
            kept.reverse();
            *stack = kept;
        }
    }
}

impl EditSnapshot {
    /// Point the selection and the hidden parts at where `moved` says their
    /// parts and materials are now, leaving out the ones that are gone.
    fn move_parts(&mut self, moved: &Rematch) {
        for set in [&mut self.selected_bones, &mut self.selected_nodes] {
            *set = set.iter().filter_map(|&node| moved.node(node)).collect();
        }
        self.hidden_meshes = self
            .hidden_meshes
            .iter()
            .filter_map(|&node| moved.node(node))
            .collect();
        // The last member of a set stands for it (`UiState::selected_nodes`), so
        // with the primary gone the one clicked before it takes its place.
        let last = self.selected_nodes.last().or(self.selected_bones.last());
        self.selection = match self.selection {
            Selection::None => None,
            Selection::Material(material) => moved.material(material).map(Selection::Material),
            Selection::Node(node) => moved.node(node).or(last.copied()).map(Selection::Node),
        }
        .unwrap_or(Selection::None);
        self.solo &= self.selection.is_active();
    }

    /// Whether two steps hold the same state, whatever their revision tags say.
    /// Taken apart field by field, so a field added to the snapshot can't be
    /// forgotten here.
    fn same_state(&self, other: &EditSnapshot) -> bool {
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
        } = self;
        *selection == other.selection
            && *selected_bones == other.selected_bones
            && *selected_nodes == other.selected_nodes
            && *solo == other.solo
            && *hidden_meshes == other.hidden_meshes
            && *materials == other.materials
            && *textures == other.textures
            && *opt_stack == other.opt_stack
            && *audit_profile == other.audit_profile
    }
}

/// Rewrite the shared value in each of `steps`, once per distinct value, so
/// steps that shared one go on sharing it.
fn rewrite_shared<'a, T: 'a>(
    steps: impl Iterator<Item = &'a mut Arc<T>>,
    rewrite: impl Fn(&T) -> T,
) {
    let mut rewritten: Vec<(Arc<T>, Arc<T>)> = Vec::new();
    for shared in steps {
        let known = rewritten
            .iter()
            .find(|(before, _)| Arc::ptr_eq(before, shared))
            .map(|(_, after)| Arc::clone(after));
        let after = known.unwrap_or_else(|| {
            let after = Arc::new(rewrite(shared));
            rewritten.push((Arc::clone(shared), Arc::clone(&after)));
            after
        });
        *shared = after;
    }
}

/// `table`, written over onto a file that gives `now` where it used to give
/// `was`. `moved` says which of the new materials each of the old ones is; a
/// material that is new starts as the file has it.
fn carry_table(
    table: &[MaterialState],
    was: &[MaterialState],
    now: &[MaterialState],
    moved: impl Fn(usize) -> Option<usize>,
) -> Vec<MaterialState> {
    let mut carried = now.to_vec();
    for (index, (state, was)) in table.iter().zip(was).enumerate() {
        if let Some(material) = moved(index).and_then(|index| carried.get_mut(index)) {
            *material = carry_material(state, was, material);
        }
    }
    carried
}

/// `state` with every value nobody changed from what the file gave (`was`)
/// replaced by what it gives now. Taken apart field by field, so a new material
/// property can't be forgotten here.
fn carry_material(
    state: &MaterialState,
    was: &MaterialState,
    now: &MaterialState,
) -> MaterialState {
    fn carry<T: Copy + PartialEq>(value: T, was: T, now: T) -> T {
        if value == was { now } else { value }
    }
    let MaterialState {
        base_color,
        metallic,
        roughness,
        emissive,
        textures,
        alpha_mode,
        alpha_cutoff,
        workflow,
    } = state;
    MaterialState {
        base_color: carry(*base_color, was.base_color, now.base_color),
        metallic: carry(*metallic, was.metallic, now.metallic),
        roughness: carry(*roughness, was.roughness, now.roughness),
        emissive: carry(*emissive, was.emissive, now.emissive),
        textures: std::array::from_fn(|slot| {
            carry_slot(&textures[slot], &was.textures[slot], &now.textures[slot])
        }),
        alpha_mode: carry(*alpha_mode, was.alpha_mode, now.alpha_mode),
        alpha_cutoff: carry(*alpha_cutoff, was.alpha_cutoff, now.alpha_cutoff),
        workflow: carry(*workflow, was.workflow, now.workflow),
    }
}

/// [`carry_material`] for one texture slot, whose texture and channel are two
/// choices: reading the file's own texture through another channel is an edit to
/// the channel alone, and still follows the file to a new texture.
fn carry_slot(
    slot: &Option<TextureBinding>,
    was: &Option<TextureBinding>,
    now: &Option<TextureBinding>,
) -> Option<TextureBinding> {
    match (slot, was) {
        (None, None) => now.clone(),
        (Some(slot), Some(was)) if slot.path == was.path => {
            let mut now = now.clone()?;
            if slot.channel != was.channel {
                now.channel = slot.channel;
            }
            Some(now)
        }
        _ => slot.clone(),
    }
}

/// Whether anything in `state` is the user's rather than the file's.
fn is_edited(state: &MaterialState, file: &MaterialState) -> bool {
    carry_material(state, file, file) != *file
}

/// `stack` with each per-object setting on the part it was made for.
fn carry_overrides(stack: &OptStack, moved: &Rematch) -> OptStack {
    let mut stack = stack.clone();
    stack.overrides.retain_mut(|entry| {
        let node = moved.node(entry.node);
        entry.node = node.unwrap_or(entry.node);
        node.is_some()
    });
    stack
}

/// `pool` once the file's own textures are `images` where they were `was`.
///
/// One the file no longer names goes, unless a slot of `table` still shows it.
/// One it names already stays out of the pool if the user took it out.
fn carry_pool(
    pool: &TexturePool,
    table: &[MaterialState],
    was: &[PathBuf],
    images: &[NamedImage],
) -> TexturePool {
    let named = |path: &Path| images.iter().any(|(name, _)| name == path);
    let mut paths: Vec<PathBuf> = pool
        .pool
        .iter()
        .filter(|path| !was.contains(path) || named(path) || shows(table, path))
        .cloned()
        .collect();
    for (path, _) in images {
        let taken_out = was.contains(path) && !pool.pool.contains(path);
        if !paths.contains(path) && (!taken_out || shows(table, path)) {
            paths.push(path.clone());
        }
    }
    let decoded = |path: &Path| {
        images
            .iter()
            .find(|(name, _)| name == path)
            .map(|(_, image)| image)
            .or_else(|| pool.cache.get(path))
            .cloned()
    };
    let cache = paths
        .iter()
        .filter_map(|path| Some((path.clone(), decoded(path)?)))
        .collect();
    TexturePool { pool: paths, cache }
}

/// Whether any slot of `table` shows the texture at `path`.
fn shows(table: &[MaterialState], path: &Path) -> bool {
    table
        .iter()
        .flat_map(|state| state.textures.iter().flatten())
        .any(|binding| binding.path == path)
}

/// Have every slot that shows one of `images` show it as decoded there: the file
/// was read again, and older pixels of it are kept nowhere.
fn show_images(table: &mut [MaterialState], images: &[NamedImage]) {
    for binding in table
        .iter_mut()
        .flat_map(|state| state.textures.iter_mut().flatten())
    {
        if let Some((_, image)) = images.iter().find(|(path, _)| *path == binding.path) {
            binding.image = Arc::clone(image);
        }
    }
}

impl App {
    /// Seed the renderer's editable materials from `model`, and return the table
    /// that gives.
    fn seed_materials(&mut self, model: &ModelData) -> Vec<MaterialState> {
        let Some(renderer) = self.renderer.as_mut() else {
            return Vec::new();
        };
        renderer.set_model_materials(&model.materials);
        renderer.material_states().to_vec()
    }

    /// Start `model`, which nothing is carried over to, on its file's materials.
    pub(crate) fn start_materials(&mut self, model: &ModelData) {
        let plain = self.seed_materials(model);
        self.file_materials = FileMaterials {
            textured: plain.clone(),
            plain,
            textures: Vec::new(),
        };
        self.refresh_materials();
    }

    /// Write the history over onto `model`, which is what the file of the model
    /// on screen holds now, and name what has nothing to go on to. Returns where
    /// everything is on it.
    ///
    /// Called while the old version is still the model on screen; the new state
    /// is put there by [`Self::restore_newest_state`], once `model` is.
    pub(crate) fn carry_review(&mut self, model: &ModelData) -> Rematch {
        // An edit made since the last frame is one more thing to carry, and only
        // means something while the old version is the one on screen.
        self.flush_pending_edit();
        let moved = Rematch::between(&self.scene_model, model);
        self.report_dropped_edits(&moved);

        let was = std::mem::take(&mut self.file_materials);
        let plain = self.seed_materials(model);
        let textured = carry_table(&was.textured, &was.plain, &plain, |material| {
            moved.material(material)
        });
        self.undo.carry_to_model(&moved, &was.textured, &textured);
        self.file_materials = FileMaterials {
            plain,
            textured,
            textures: was.textures,
        };
        moved
    }

    /// Put `loaded`, the textures the file on screen names - none, when it names
    /// none - into its materials and into every step of the history. Returns how
    /// many slots they filled.
    pub(crate) fn set_file_textures(
        &mut self,
        loaded: &[(ImportedTexture, Arc<DecodedImage>)],
    ) -> usize {
        if loaded.is_empty() && self.file_materials.textures.is_empty() {
            return 0;
        }
        self.flush_pending_edit();
        let was = std::mem::take(&mut self.file_materials);
        let mut textured = was.plain.clone();
        let mut bound = 0;
        // Bound the way any texture is, by the renderer that knows what a map
        // changes beside its slot, onto the table the file starts with.
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.restore_materials(was.plain.clone());
            for (texture, image) in loaded {
                for texture_use in &texture.uses {
                    if let Some(binding) = texture_use.binding(&texture.key, image) {
                        renderer.bind_imported_texture(
                            &binding,
                            texture.key.clone(),
                            Arc::clone(image),
                        );
                        bound += 1;
                    }
                }
            }
            textured = renderer.material_states().to_vec();
        }
        let images: Vec<NamedImage> = loaded
            .iter()
            .map(|(texture, image)| (texture.key.clone(), Arc::clone(image)))
            .collect();
        self.file_materials = FileMaterials {
            plain: was.plain.clone(),
            textured,
            textures: images.iter().map(|(path, _)| path.clone()).collect(),
        };
        self.undo
            .carry_to_textures(&was, &self.file_materials, &images);
        self.restore_newest_state();
        bound
    }

    /// The texture at `path` was read, and `image` is what the file holds now:
    /// everything that holds the file's pixels holds these, on screen and in every
    /// step of the history. Whether a material on screen shows it.
    ///
    /// Not an edit, so no step is recorded and nothing is taken off the redo
    /// branch. An edit of the last moment, or a drag that is still going on, is
    /// recorded as it would have been.
    pub(crate) fn show_texture_file(&mut self, path: &Path, image: &Arc<DecodedImage>) -> bool {
        if let Some(held) = self.textures.cache.get_mut(path) {
            *held = Arc::clone(image);
        }
        let images = [(path.to_path_buf(), Arc::clone(image))];
        show_images(&mut self.file_materials.textured, &images);
        self.undo.show_texture(path, image);
        let Some(renderer) = self.renderer.as_mut() else {
            return false;
        };
        let was = renderer.material_revision();
        let bound = renderer.reload_texture(path, Arc::clone(image));
        self.undo.retag_materials(was, renderer.material_revision());
        if bound {
            self.refresh_materials();
        }
        bound
    }

    /// Put the newest state of the history on screen, after the history was
    /// written over.
    pub(crate) fn restore_newest_state(&mut self) {
        let newest = self.undo.baseline().clone();
        self.restore_edit_state(&newest);
        self.rebaseline();
    }

    /// Everything the user did to a part or a material that `moved` has nowhere
    /// to go for, one line each: what took the most work first.
    fn dropped_edits(&self, moved: &Rematch) -> Vec<String> {
        use keys::app_notifications as k;
        let model = &self.scene_model;
        let live = self.undo.baseline();
        let gone_parts = |mut nodes: Vec<usize>| -> Vec<String> {
            nodes.retain(|&node| moved.node(node).is_none());
            nodes.sort_unstable();
            nodes.dedup();
            nodes
                .into_iter()
                .map(|node| match model.nodes.get(node) {
                    Some(part) if !part.name.is_empty() => part.name.clone(),
                    _ => k::unnamed_node(node as f64),
                })
                .collect()
        };
        let gone_material = |material: usize| -> Option<String> {
            let gone = moved.material(material).is_none();
            let material = model.materials.get(material)?;
            gone.then(|| material.name.clone())
        };

        let mut lines: Vec<String> = Vec::new();
        for (index, (state, file)) in live
            .materials
            .iter()
            .zip(&self.file_materials.textured)
            .enumerate()
        {
            if is_edited(state, file) {
                lines.extend(gone_material(index).map(k::changes_dropped_material));
            }
        }
        let optimized = live.opt_stack.overrides.iter().map(|entry| entry.node);
        lines.extend(
            gone_parts(optimized.collect())
                .into_iter()
                .map(k::changes_dropped_opt),
        );
        lines.extend(
            gone_parts(live.hidden_meshes.iter().copied().collect())
                .into_iter()
                .map(k::changes_dropped_hidden),
        );
        let mut selected = [live.selected_nodes.clone(), live.selected_bones.clone()].concat();
        match live.selection {
            Selection::None => {}
            Selection::Node(node) => selected.push(node),
            Selection::Material(material) => {
                lines.extend(gone_material(material).map(k::changes_dropped_selected));
            }
        }
        lines.extend(
            gone_parts(selected)
                .into_iter()
                .map(k::changes_dropped_selected),
        );
        lines
    }

    fn report_dropped_edits(&mut self, moved: &Rematch) {
        let dropped = self.dropped_edits(moved);
        if dropped.is_empty() {
            return;
        }
        for line in &dropped {
            log::warn!("not carried over to the changed file: {line}");
        }
        let file = self
            .scene_files
            .first()
            .map(|path| file_label(path))
            .unwrap_or_default();
        self.notifications.report(
            NoticeKind::Warning,
            keys::app_notifications::changes_dropped(file),
            dropped,
        );
    }
}

#[cfg(test)]
mod tests {
    use review_optimize::OpKind;
    use review_render::{ChannelSelect, MaterialChange, MaterialEdit, TextureSlot};
    use review_ui::TextureSlotRef;

    use super::*;
    use crate::test_scene::{Paint, Part, TestScene, part, viewer};

    /// One edit, and the frame after it.
    fn edit(app: &mut App, change: impl FnOnce(&mut App)) {
        change(app);
        app.observe_edit_state();
    }

    fn paint(app: &App, name: &str) -> usize {
        let materials = &app.scene_model.materials;
        let found = materials.iter().position(|m| m.name == name);
        found.unwrap_or_else(|| panic!("no material is called {name}"))
    }

    fn state<'a>(app: &'a App, name: &str) -> &'a MaterialState {
        let renderer = app.renderer.as_ref().expect("the test has a renderer");
        &renderer.material_states()[paint(app, name)]
    }

    /// The file name of the texture on `name`'s base color.
    fn worn(app: &App, name: &str) -> Option<String> {
        let binding = state(app, name).textures[TextureSlot::BaseColor.index()].as_ref()?;
        Some(file_label(&binding.path))
    }

    fn set_roughness(app: &mut App, name: &str, roughness: f32) {
        let index = paint(app, name);
        let renderer = app.renderer.as_mut().expect("the test has a renderer");
        renderer.set_material_param(MaterialEdit {
            index,
            change: MaterialChange::Roughness(roughness),
        });
    }

    /// Put a texture the user picked on `name`'s base color, as the Inspector
    /// does once it is decoded.
    fn assign(app: &mut App, name: &str, path: PathBuf) {
        let image = review_render::decode_image(&path).expect("the texture reads");
        app.textures.pool.push(path.clone());
        app.textures.cache.insert(path.clone(), Arc::new(image));
        app.textures.revision += 1;
        let slot = TextureSlotRef {
            material: paint(app, name),
            slot: TextureSlot::BaseColor.index(),
        };
        app.assign_pooled_texture(slot, path);
    }

    fn exclude(app: &mut App, name: &str) {
        let node = part(app, name);
        app.ui
            .opt
            .edit_stack(|stack| stack.node_override_mut(node).exclude = true);
    }

    const WOOD: [f32; 3] = [0.5, 0.25, 0.125];
    const OAK: [f32; 3] = [0.25, 0.5, 0.75];

    /// The whole promise: the artist exports the model again while it is open,
    /// with a part added at the top and the materials in another order, and what
    /// they did here is on the same parts and materials, beside what they
    /// changed in the file.
    #[test]
    fn a_model_exported_again_keeps_what_was_done_to_it() {
        let scene = TestScene::new("carry_all");
        scene.paint_texture("wood.png", [90, 60, 30, 255]);
        let rust = scene.paint_texture("rust.png", [150, 70, 20, 255]);
        let glass = Paint("Glass", [0.0, 0.0, 1.0], None);
        scene.export(
            &[
                Part("Body", None, "Wood"),
                Part("Door", Some("Body"), "Glass"),
                Part("Handle", Some("Door"), "Wood"),
            ],
            &[Paint("Wood", WOOD, Some("wood.png")), glass],
        );
        let mut app = viewer();
        scene.open_in(&mut app);
        assert_eq!(worn(&app, "Wood").as_deref(), Some("wood.png"));
        app.ui
            .opt
            .edit_stack_with(|stack| stack.push_op(OpKind::VertexCache));
        app.reset_undo_history();

        edit(&mut app, |app| set_roughness(app, "Glass", 0.125));
        edit(&mut app, |app| assign(app, "Glass", rust.clone()));
        edit(&mut app, |app| exclude(app, "Handle"));
        edit(&mut app, |app| {
            let door = part(app, "Door");
            app.ui.hidden_meshes.insert(door);
        });
        edit(&mut app, |app| {
            let handle = part(app, "Handle");
            app.ui.selected_nodes = vec![handle];
            app.ui.selection = Selection::Node(handle);
        });
        let steps = app.undo.undo.len();
        assert_eq!(steps, 5);

        let glass = Paint("Glass", [0.0, 1.0, 0.0], None);
        scene.paint_texture("oak.png", [200, 180, 90, 255]);
        scene.export(
            &[
                Part("Antenna", None, "Glass"),
                Part("Body", None, "Wood"),
                Part("Door", Some("Body"), "Glass"),
                Part("Handle", Some("Door"), "Wood"),
            ],
            &[glass, Paint("Wood", OAK, Some("oak.png"))],
        );
        scene.reload_in(&mut app);

        // What the user did, on the parts and materials they did it to.
        assert_eq!(state(&app, "Glass").roughness, 0.125);
        assert_eq!(worn(&app, "Glass").as_deref(), Some("rust.png"));
        assert_eq!(app.ui.hidden_mesh_nodes(), [part(&app, "Door") as u32]);
        assert_eq!(app.ui.selection, Selection::Node(part(&app, "Handle")));
        assert_eq!(app.ui.selected_nodes, [part(&app, "Handle")]);
        let excluded: Vec<usize> = app.ui.opt.stack.overrides.iter().map(|o| o.node).collect();
        assert_eq!(excluded, [part(&app, "Handle")]);
        // What the file says now, where nobody had changed it.
        assert_eq!(state(&app, "Glass").base_color.y, 1.0);
        assert_eq!(worn(&app, "Wood").as_deref(), Some("oak.png"));
        let pooled: Vec<String> = app.textures.pool.iter().map(|p| file_label(p)).collect();
        assert_eq!(pooled, ["rust.png", "oak.png"], "the old one has gone");
        assert_eq!(app.undo.undo.len(), steps, "a reload is not a step");

        // And the way back, edit by edit, all of it about the new version.
        app.undo();
        assert_eq!(app.ui.selection, Selection::None);
        app.undo();
        assert!(app.ui.hidden_meshes.is_empty());
        app.undo();
        assert!(app.ui.opt.stack.overrides.is_empty());
        app.undo();
        assert_eq!(worn(&app, "Glass"), None);
        app.undo();
        assert_eq!(state(&app, "Glass").roughness, 0.5, "as the file has it");
        assert_eq!(state(&app, "Glass").base_color.y, 1.0);
        assert_eq!(worn(&app, "Wood").as_deref(), Some("oak.png"));
        app.undo();
        assert!(app.undo.undo.is_empty());
        for _ in 0..steps {
            app.redo();
        }
        assert_eq!(state(&app, "Glass").roughness, 0.125);
        assert_eq!(app.ui.selection, Selection::Node(part(&app, "Handle")));
    }

    /// A part and a material that are gone take what was done to them along, and
    /// each is named; the steps about them go, so an Undo always does something.
    #[test]
    fn what_is_gone_from_the_file_is_named_and_leaves_no_step() {
        let scene = TestScene::new("carry_gone");
        let wood = || Paint("Wood", WOOD, None);
        scene.export(
            &[
                Part("Body", None, "Wood"),
                Part("Door", Some("Body"), "Glass"),
            ],
            &[wood(), Paint("Glass", [0.0, 0.0, 1.0], None)],
        );
        let mut app = viewer();
        scene.open_in(&mut app);
        edit(&mut app, |app| set_roughness(app, "Wood", 0.25));
        edit(&mut app, |app| set_roughness(app, "Glass", 0.125));
        edit(&mut app, |app| exclude(app, "Door"));
        edit(&mut app, |app| {
            let door = part(app, "Door");
            app.ui.hidden_meshes.insert(door);
        });
        edit(&mut app, |app| {
            let door = part(app, "Door");
            app.ui.selected_nodes = vec![door];
            app.ui.selection = Selection::Node(door);
            app.ui.solo = true;
        });
        app.undo();
        assert!(
            !app.undo.redo.is_empty(),
            "one step to redo, about the door"
        );
        app.redo();

        let next = scene.export(&[Part("Body", None, "Wood")], &[wood()]);
        let next = review_import::load_model(&next).expect("the new version reads");
        let dropped = app.dropped_edits(&Rematch::between(&app.scene_model, &next));
        assert_eq!(dropped.len(), 4, "{dropped:?}");
        assert!(dropped[0].contains("Glass"), "{dropped:?}");
        assert!(dropped[1..].iter().all(|line| line.contains("Door")));
        scene.reload_in(&mut app);

        assert_eq!(state(&app, "Wood").roughness, 0.25);
        assert!(app.ui.hidden_meshes.is_empty());
        assert!(app.ui.opt.stack.overrides.is_empty());
        assert_eq!(app.ui.selection, Selection::None);
        assert!(!app.ui.solo, "nothing is left to isolate");
        assert_eq!(app.undo.undo.len(), 1, "only the edit to Wood is left");
        app.undo();
        assert_eq!(state(&app, "Wood").roughness, 0.5);
        assert!(app.undo.undo.is_empty());
    }

    /// The file's textures land a moment after the model. An edit made in that
    /// moment keeps its step, and undoing it does not take the textures off.
    #[test]
    fn textures_landing_are_not_an_edit() {
        let scene = TestScene::new("carry_landing");
        scene.paint_texture("wood.png", [90, 60, 30, 255]);
        let rust = scene.paint_texture("rust.png", [150, 70, 20, 255]);
        scene.export(
            &[Part("Body", None, "Wood"), Part("Door", None, "Trim")],
            &[
                Paint("Wood", WOOD, Some("wood.png")),
                Paint("Trim", WOOD, Some("wood.png")),
            ],
        );
        let mut app = viewer();
        scene.open_in(&mut app);
        // Back to the moment before they landed.
        let extras = app.scene_extras.take();
        let model = Arc::clone(&app.scene_model);
        app.reset_texture_state();
        app.start_materials(&model);
        app.reset_undo_history();
        assert_eq!(worn(&app, "Wood"), None);
        edit(&mut app, |app| set_roughness(app, "Wood", 0.25));
        edit(&mut app, |app| assign(app, "Trim", rust.clone()));

        app.scene_extras = extras;
        app.load_imported_textures();
        assert_eq!(worn(&app, "Wood").as_deref(), Some("wood.png"));
        assert_eq!(
            worn(&app, "Trim").as_deref(),
            Some("rust.png"),
            "the slot the user filled is theirs"
        );
        assert_eq!(app.undo.undo.len(), 2, "both edits, and nothing else");
        app.undo();
        assert_eq!(worn(&app, "Trim").as_deref(), Some("wood.png"));
        app.undo();
        assert_eq!(state(&app, "Wood").roughness, 0.5);
        assert_eq!(worn(&app, "Wood").as_deref(), Some("wood.png"));
    }

    const OLD: [u8; 4] = [90, 60, 30, 255];
    const NEW: [u8; 4] = [10, 200, 40, 255];

    /// The color of the texture on `name`'s base color; the ones here have one.
    fn shown(app: &App, name: &str) -> [u8; 4] {
        let slot = &state(app, name).textures[TextureSlot::BaseColor.index()];
        let binding = slot.as_ref().expect("a texture is on it");
        *binding.image.rgba.first_chunk().expect("it has pixels")
    }

    /// An artist paints with the model open. Every save shows, and none is
    /// anything to undo: the steps before it are as they were, the redo branch is
    /// still there, and all of them have the file's pixels as they are now.
    #[test]
    fn a_texture_saved_again_is_not_an_edit() {
        let scene = TestScene::new("carry_saved");
        let wood = scene.paint_texture("wood.png", OLD);
        scene.export(
            &[Part("Body", None, "Wood")],
            &[Paint("Wood", WOOD, Some("wood.png"))],
        );
        let mut app = viewer();
        scene.open_in(&mut app);
        edit(&mut app, |app| set_roughness(app, "Wood", 0.25));
        edit(&mut app, |app| set_roughness(app, "Wood", 0.125));
        app.undo();
        assert_eq!((app.undo.undo.len(), app.undo.redo.len()), (1, 1));

        scene.paint_texture("wood.png", NEW);
        app.reload_texture_file(&wood);
        app.observe_edit_state();
        assert_eq!(shown(&app, "Wood"), NEW);
        assert_eq!((app.undo.undo.len(), app.undo.redo.len()), (1, 1));
        // What the materials wear while a model opened again has its textures read.
        let file = &app.file_materials.textured[0].textures[TextureSlot::BaseColor.index()];
        assert_eq!(file.as_ref().expect("the file's own").image.rgba[..4], NEW);

        app.undo();
        assert_eq!(state(&app, "Wood").roughness, 0.5);
        assert_eq!(shown(&app, "Wood"), NEW);
        app.redo();
        app.redo();
        assert_eq!(state(&app, "Wood").roughness, 0.125);
        assert_eq!(shown(&app, "Wood"), NEW);
    }

    /// Bringing a texture into the scene is one, though its pixels are the
    /// file's.
    #[test]
    fn an_imported_texture_is_a_step() {
        let scene = TestScene::new("carry_import");
        let rust = scene.paint_texture("rust.png", OLD);
        let mut app = viewer();
        edit(&mut app, |app| app.import_texture_path(rust.clone()));
        assert!(app.textures.pool.contains(&rust));
        assert_eq!(app.undo.undo.len(), 1);
        app.undo();
        assert!(app.textures.pool.is_empty());
        app.redo();
        assert!(app.textures.pool.contains(&rust));
        assert_eq!(app.textures.cache[&rust].rgba[..4], OLD);
    }

    /// Nothing on screen shows a texture taken out of the scene, but Undo brings
    /// it back, and with it what the file holds by then.
    #[test]
    fn a_removed_texture_comes_back_as_its_file_is_now() {
        let scene = TestScene::new("carry_removed");
        let rust = scene.paint_texture("rust.png", OLD);
        scene.export(&[Part("Body", None, "Wood")], &[Paint("Wood", WOOD, None)]);
        let mut app = viewer();
        scene.open_in(&mut app);
        edit(&mut app, |app| assign(app, "Wood", rust.clone()));
        edit(&mut app, |app| app.remove_texture(&rust));
        assert_eq!(worn(&app, "Wood"), None);

        scene.paint_texture("rust.png", NEW);
        app.reload_texture_file(&rust);
        app.undo();
        assert_eq!(shown(&app, "Wood"), NEW);
        assert_eq!(app.textures.cache[&rust].rgba[..4], NEW);
    }

    /// A decode lands when it is done, whatever the user is doing just then. An
    /// edit of that moment is still a step of its own, and a drag that goes on
    /// over it is still one - or none, let go of where it began.
    #[test]
    fn a_texture_landing_is_no_part_of_the_edit_being_made() {
        let scene = TestScene::new("carry_amid");
        let wood = scene.paint_texture("wood.png", OLD);
        scene.export(
            &[Part("Body", None, "Wood")],
            &[Paint("Wood", WOOD, Some("wood.png"))],
        );
        let mut app = viewer();
        scene.open_in(&mut app);

        set_roughness(&mut app, "Wood", 0.25);
        app.reload_texture_file(&wood);
        app.observe_edit_state();
        assert_eq!(app.undo.undo.len(), 1, "the edit is recorded");

        app.drag_in_progress = true;
        app.observe_edit_state();
        app.reload_texture_file(&wood);
        edit(&mut app, |app| app.drag_in_progress = false);
        assert_eq!(app.undo.undo.len(), 1, "nothing was dragged anywhere");

        app.drag_in_progress = true;
        edit(&mut app, |app| set_roughness(app, "Wood", 0.5));
        app.reload_texture_file(&wood);
        edit(&mut app, |app| set_roughness(app, "Wood", 0.75));
        edit(&mut app, |app| app.drag_in_progress = false);
        assert_eq!(app.undo.undo.len(), 2, "one drag, one step");
        app.undo();
        assert_eq!(state(&app, "Wood").roughness, 0.25);
    }

    fn image() -> Arc<DecodedImage> {
        Arc::new(DecodedImage {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
            rgba_linear: None,
            source_channels: 4,
            source_bit_depth: 8,
            source_format: "test",
            mips: Default::default(),
        })
    }

    fn binding(path: &str, channel: ChannelSelect) -> Option<TextureBinding> {
        Some(TextureBinding {
            path: PathBuf::from(path),
            image: image(),
            channel,
        })
    }

    /// Reading the file's own texture through another channel is a choice about
    /// the channel, so the texture still follows the file.
    #[test]
    fn a_channel_picked_by_hand_follows_the_file_to_its_new_texture() {
        let was = binding("a.png", ChannelSelect::R);
        let picked = binding("a.png", ChannelSelect::G);
        let now = binding("b.png", ChannelSelect::R);
        let carried = carry_slot(&picked, &was, &now).expect("the slot stays filled");
        assert_eq!(carried.path, Path::new("b.png"));
        assert_eq!(carried.channel, ChannelSelect::G);
        assert_eq!(
            carry_slot(&None, &was, &now),
            None,
            "a slot emptied by hand"
        );
        assert_eq!(carry_slot(&was, &was, &None), None, "the file lost its own");
        assert_eq!(carry_slot(&None, &None, &now), now, "the file gained one");
    }

    /// The pool holds what the file names and what the user added. A texture the
    /// file stopped naming goes unless a slot still shows it, and one the user
    /// took out of the pool does not come back with every export.
    #[test]
    fn the_pool_follows_the_file_but_not_over_the_user() {
        let path = |name: &str| PathBuf::from(name);
        let pool = TexturePool {
            pool: vec![path("mine.png"), path("gone.png"), path("shown.png")],
            cache: [path("mine.png"), path("gone.png"), path("shown.png")]
                .map(|path| (path, image()))
                .into(),
        };
        let mut wearing = MaterialState::default();
        wearing.textures[0] = binding("shown.png", ChannelSelect::Rgb);
        let was = [path("gone.png"), path("shown.png"), path("removed.png")];
        let images = [(path("removed.png"), image()), (path("new.png"), image())];
        let carried = carry_pool(&pool, &[wearing], &was, &images);
        assert_eq!(
            carried.pool,
            [path("mine.png"), path("shown.png"), path("new.png")]
        );
        assert_eq!(carried.cache.len(), 3);
        assert!(Arc::ptr_eq(&carried.cache[&path("new.png")], &images[1].1));
    }
}
