//! The material and texture half of the [`Renderer`] façade.
//!
//! Materials are edited as *previews of a look*, not as authored asset data —
//! which is why an export writes the materials the source file declared rather
//! than these. The uploaded table and its path-keyed cache live in
//! [`crate::material`].

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::Vec3;
use review_model::MaterialImportDefaults;

use crate::Renderer;
use crate::material::{
    AlphaMode, MaterialChange, MaterialEdit, MaterialSnapshot, MaterialState, TextureBinding,
};
use crate::texture::DecodedImage;
use crate::texture::imported::{ImportedBinding, LoadedTextures};
use crate::texture::{ChannelSelect, TextureSlot};

impl Renderer {
    /// Seed the editable material table from a freshly loaded model's import
    /// defaults (or clear it for an empty model). Bumps the material revision so
    /// the GPU table is rebuilt/re-uploaded on the next frame.
    pub fn set_model_materials(&mut self, materials: &[MaterialImportDefaults]) {
        self.material_states = materials
            .iter()
            .map(|material| MaterialState {
                base_color: material.base_color,
                metallic: material.metallic,
                // Roughness is the complement of the imported glossiness.
                roughness: (1.0 - material.smoothness).clamp(0.0, 1.0),
                emissive: material.emissive,
                ..MaterialState::default()
            })
            .collect();
        self.material_names = materials
            .iter()
            .map(|material| material.name.clone())
            .collect();
        self.material_revision = self.material_revision.wrapping_add(1);
    }

    /// Apply one UI material-edit intent to the editable table, bumping the
    /// revision so the renderer re-uploads. Out-of-range indices are ignored.
    pub fn set_material_param(&mut self, edit: MaterialEdit) {
        let Some(state) = self.material_states.get_mut(edit.index) else {
            return;
        };
        match edit.change {
            MaterialChange::BaseColor(rgb) => state.base_color = Vec3::from_array(rgb),
            MaterialChange::Metallic(value) => state.metallic = value.clamp(0.0, 1.0),
            MaterialChange::Roughness(value) => state.roughness = value.clamp(0.0, 1.0),
            MaterialChange::Emissive(rgb) => state.emissive = Vec3::from_array(rgb),
            MaterialChange::Channel(slot, channel) => {
                // Re-route an already-assigned slot; ignored if the slot is empty
                // or out of range.
                if let Some(Some(binding)) = state.textures.get_mut(slot) {
                    binding.channel = channel;
                }
            }
            MaterialChange::AlphaMode(mode) => state.alpha_mode = mode,
            MaterialChange::AlphaCutoff(value) => state.alpha_cutoff = value.clamp(0.0, 1.0),
            MaterialChange::Workflow(workflow) => state.workflow = workflow,
        }
        self.material_revision = self.material_revision.wrapping_add(1);
    }

    /// The editable material parameters, carried into the scene render each frame.
    pub fn material_states(&self) -> &[MaterialState] {
        &self.material_states
    }

    /// The current material revision (bumped on edit / load).
    pub fn material_revision(&self) -> u64 {
        self.material_revision
    }

    /// A name+value snapshot of the editable materials for the UI (invariant 2:
    /// the UI reads this plain value, never renderer-owned state).
    pub fn material_snapshot(&self) -> Vec<MaterialSnapshot> {
        self.material_names
            .iter()
            .cloned()
            .zip(self.material_states.iter().cloned())
            .map(|(name, state)| MaterialSnapshot { name, state })
            .collect()
    }

    /// Replace the entire editable material table with a captured set of states
    /// (the undo/redo restore path). Bumps the revision so the GPU table
    /// re-uploads on the next frame. The names are left untouched: `states` has one
    /// entry for each, since a model load that changes the materials clears the undo
    /// history or writes every step of it over onto the new ones.
    pub fn restore_materials(&mut self, states: Vec<MaterialState>) {
        self.material_states = states;
        self.material_revision = self.material_revision.wrapping_add(1);
    }

    /// Assign (or replace) a decoded image to one of a material's seven texture
    /// slots, with the chosen channel routing. The image is shared by `Arc` (the
    /// app decodes once and may reuse it across slots / materials). Bumps the
    /// revision so the GPU table uploads + rebinds on the next frame. Out-of-range
    /// material indices are ignored.
    pub fn set_texture_slot(
        &mut self,
        material: usize,
        slot: TextureSlot,
        path: PathBuf,
        image: Arc<DecodedImage>,
        channel: ChannelSelect,
    ) {
        let Some(state) = self.material_states.get_mut(material) else {
            return;
        };
        state.textures[slot.index()] = Some(TextureBinding {
            path,
            image,
            channel,
        });
        // Assigning an opacity map switches the material to alpha-blend so the
        // translucency shows; the Inspector can switch it to Clip.
        if slot == TextureSlot::Opacity && state.alpha_mode == AlphaMode::Opaque {
            state.alpha_mode = AlphaMode::Blend;
        }
        self.material_revision = self.material_revision.wrapping_add(1);
    }

    /// Bind a texture the model's own materials name ([`crate::imported_textures`])
    /// as `binding` says: the slot and channel, plus what the source implies
    /// beside them — the color factor a connected texture replaces, the
    /// smoothness workflow of a glossiness map, an opacity map's cutout. One
    /// revision bump, like any other edit.
    pub fn bind_imported_texture(
        &mut self,
        binding: &ImportedBinding,
        path: PathBuf,
        image: Arc<DecodedImage>,
    ) {
        let Some(state) = self.material_states.get_mut(binding.material) else {
            return;
        };
        state.textures[binding.slot.index()] = Some(TextureBinding {
            path,
            image,
            channel: binding.channel,
        });
        if let Some(workflow) = binding.workflow {
            state.workflow = workflow;
        }
        if let Some(alpha_mode) = binding.alpha_mode {
            state.alpha_mode = alpha_mode;
        }
        if let Some(base_color) = binding.base_color {
            state.base_color = base_color;
        }
        if let Some(emissive) = binding.emissive {
            state.emissive = emissive;
        }
        self.material_revision = self.material_revision.wrapping_add(1);
    }

    /// Bind every decoded texture of `loaded` to every use it binds for. What a
    /// caller with no texture pool of its own does in place of
    /// [`Self::bind_imported_texture`] per image.
    pub fn bind_imported_textures(&mut self, loaded: &LoadedTextures) {
        for (texture, image) in loaded.planned.textures.iter().zip(&loaded.images) {
            let Ok(image) = image else {
                continue;
            };
            for texture_use in &texture.uses {
                if let Some(binding) = texture_use.binding(&texture.key, image) {
                    self.bind_imported_texture(&binding, texture.key.clone(), Arc::clone(image));
                }
            }
        }
    }

    /// Clear a material's texture slot back to the shader's neutral fallback.
    pub fn clear_texture_slot(&mut self, material: usize, slot: TextureSlot) {
        let Some(state) = self.material_states.get_mut(material) else {
            return;
        };
        state.textures[slot.index()] = None;
        // Clearing the opacity map restores opaque compositing.
        if slot == TextureSlot::Opacity {
            state.alpha_mode = AlphaMode::Opaque;
        }
        self.material_revision = self.material_revision.wrapping_add(1);
    }

    /// Replace the decoded image of every texture binding that references `path`
    /// (across all materials / slots) with `image` — the disk-auto-reload path.
    /// Keeps each binding's channel routing. Returns `true` (and bumps the
    /// revision) when at least one binding matched.
    pub fn reload_texture(&mut self, path: &Path, image: Arc<DecodedImage>) -> bool {
        let mut changed = false;
        for state in &mut self.material_states {
            for binding in state.textures.iter_mut().flatten() {
                if binding.path == path {
                    binding.image = Arc::clone(&image);
                    changed = true;
                }
            }
        }
        if changed {
            self.material_revision = self.material_revision.wrapping_add(1);
        }
        changed
    }

    /// The textures the graphics device has refused since this was last asked: the
    /// materials using them are drawn without them, and the UV and Tex viewports
    /// without the picture. Each is named once in every place it was to be shown. Read
    /// after a frame, which is what uploads them.
    pub fn take_refused_textures(&mut self) -> Vec<PathBuf> {
        let mut refused = self
            .scene
            .as_mut()
            .map_or_else(Vec::new, |scene| scene.take_refused_textures());
        if let Some(tex) = self.tex.as_mut() {
            refused.extend(tex.take_refused());
        }
        refused
    }

    /// Every distinct source path currently bound to a material slot (for the disk
    /// watcher to register / reconcile).
    pub fn texture_paths(&self) -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = Vec::new();
        for state in &self.material_states {
            for binding in state.textures.iter().flatten() {
                if !paths.contains(&binding.path) {
                    paths.push(binding.path.clone());
                }
            }
        }
        paths
    }
}

#[cfg(test)]
mod tests {
    use review_model::MaterialMap;

    use super::*;
    use crate::material::RoughnessWorkflow;
    use crate::texture::imported::{ImportedTexture, ImportedTextures, TextureSource, TextureUse};
    use crate::{MipChains, RendererConfig};

    fn imported(name: &str, smoothness: f32) -> MaterialImportDefaults {
        MaterialImportDefaults {
            name: name.to_owned(),
            base_color: Vec3::new(0.2, 0.4, 0.6),
            smoothness,
            metallic: 0.5,
            emissive: Vec3::ZERO,
            emission_factor: 1.0,
            maps: [None; MaterialMap::COUNT],
        }
    }

    /// A renderer with one material for each of `names`. It draws nothing, so it needs
    /// no device.
    fn with_materials(names: &[&str]) -> Renderer {
        let mut renderer = Renderer::new(RendererConfig::default());
        let materials: Vec<_> = names.iter().map(|name| imported(name, 0.5)).collect();
        renderer.set_model_materials(&materials);
        renderer
    }

    fn image(shade: u8) -> Arc<DecodedImage> {
        Arc::new(DecodedImage {
            width: 1,
            height: 1,
            rgba: vec![shade, shade, shade, 255],
            rgba_linear: None,
            source_channels: 3,
            source_bit_depth: 8,
            source_format: "test",
            mips: MipChains::default(),
        })
    }

    /// Run `edit`, and return whether it moved the revision the uploaded table is
    /// rebuilt by.
    fn moves(renderer: &mut Renderer, edit: impl FnOnce(&mut Renderer)) -> bool {
        let before = renderer.material_revision();
        edit(renderer);
        renderer.material_revision() != before
    }

    fn channel_of(renderer: &Renderer, material: usize, slot: TextureSlot) -> ChannelSelect {
        let binding = renderer.material_states()[material].textures[slot.index()].as_ref();
        binding.expect("the slot is bound").channel
    }

    /// A model's materials take the place of the last model's, edits and textures
    /// included, and a file that speaks of smoothness is read as roughness.
    #[test]
    fn a_model_brings_its_own_materials() {
        let mut renderer = with_materials(&["hull", "deck"]);
        renderer.set_texture_slot(
            0,
            TextureSlot::BaseColor,
            "hull.png".into(),
            image(1),
            ChannelSelect::Rgb,
        );
        let next = [imported("bark", 0.75), imported("leaf", 1.5)];
        assert!(moves(&mut renderer, |r| r.set_model_materials(&next)));
        let shown = renderer.material_snapshot();
        let names: Vec<_> = shown.iter().map(|material| &material.name).collect();
        assert_eq!(names, ["bark", "leaf"]);
        assert_eq!(shown[0].state.roughness, 0.25);
        assert_eq!(shown[1].state.roughness, 0.0, "out of range in the file");
        assert_eq!(shown[0].state.base_color, next[0].base_color);
        assert_eq!(shown[0].state.metallic, next[0].metallic);
        assert!(shown[0].state.textures.iter().all(Option::is_none));

        assert!(moves(&mut renderer, |r| r.set_model_materials(&[])));
        assert!(renderer.material_snapshot().is_empty());
    }

    /// An edit reaches its own material, in range, and the uploaded table is told.
    #[test]
    fn an_edit_changes_its_own_material() {
        type Read = fn(&MaterialState) -> f32;
        let edits: [(MaterialChange, f32, Read); 7] = [
            (MaterialChange::BaseColor([0.1, 0.2, 0.3]), 0.2, |m| {
                m.base_color.y
            }),
            (MaterialChange::Emissive([4.0, 5.0, 6.0]), 5.0, |m| {
                m.emissive.y
            }),
            (MaterialChange::Metallic(0.25), 0.25, |m| m.metallic),
            (MaterialChange::Metallic(-1.0), 0.0, |m| m.metallic),
            (MaterialChange::Roughness(3.0), 1.0, |m| m.roughness),
            (MaterialChange::AlphaCutoff(3.0), 1.0, |m| m.alpha_cutoff),
            (
                MaterialChange::Workflow(RoughnessWorkflow::Smoothness),
                1.0,
                |m| f32::from(u8::from(m.workflow == RoughnessWorkflow::Smoothness)),
            ),
        ];
        for (change, wanted, read) in edits {
            let mut renderer = with_materials(&["hull", "deck"]);
            let untouched = renderer.material_states()[0].clone();
            let edit = MaterialEdit { index: 1, change };
            assert!(moves(&mut renderer, |r| r.set_material_param(edit)));
            assert_eq!(read(&renderer.material_states()[1]), wanted, "{change:?}");
            assert_eq!(renderer.material_states()[0], untouched, "{change:?}");
        }
    }

    /// An index that is nobody's changes nothing and rebuilds nothing: the interface
    /// can still hold one of a model that has just been replaced.
    #[test]
    fn a_material_that_is_not_there_is_left_alone() {
        let mut renderer = with_materials(&["hull"]);
        let before = renderer.material_states().to_vec();
        type Edit = fn(&mut Renderer);
        let edits: [(&str, Edit); 4] = [
            ("param", |r| {
                r.set_material_param(MaterialEdit {
                    index: 1,
                    change: MaterialChange::Metallic(1.0),
                });
            }),
            ("texture", |r| {
                let slot = TextureSlot::Ao;
                r.set_texture_slot(1, slot, "ao.png".into(), image(1), ChannelSelect::R);
            }),
            ("clear", |r| r.clear_texture_slot(1, TextureSlot::Ao)),
            ("imported", |r| {
                r.bind_imported_texture(&binding(1), "ao.png".into(), image(1));
            }),
        ];
        for (name, edit) in edits {
            assert!(!moves(&mut renderer, edit), "{name}");
            assert_eq!(renderer.material_states(), before, "{name}");
        }
    }

    /// A channel is a property of the texture in a slot, so an empty one has none to
    /// set, and neither has a slot there is no such thing as.
    #[test]
    fn a_channel_is_routed_where_there_is_a_texture() {
        let mut renderer = with_materials(&["hull"]);
        let slot = TextureSlot::Roughness;
        renderer.set_texture_slot(0, slot, "orm.png".into(), image(1), ChannelSelect::R);
        for index in [slot.index(), TextureSlot::Ao.index(), usize::MAX] {
            renderer.set_material_param(MaterialEdit {
                index: 0,
                change: MaterialChange::Channel(index, ChannelSelect::G),
            });
        }
        assert_eq!(channel_of(&renderer, 0, slot), ChannelSelect::G);
        let textures = &renderer.material_states()[0].textures;
        assert_eq!(textures.iter().flatten().count(), 1);
    }

    /// An opacity map shows from the moment it is assigned, whatever is chosen for it
    /// stays when the map is replaced, and a material without one is opaque again.
    #[test]
    fn an_opacity_map_decides_how_the_material_is_composited() {
        let mut renderer = with_materials(&["leaf"]);
        let assign = |renderer: &mut Renderer, slot, file: &str| {
            renderer.set_texture_slot(0, slot, file.into(), image(1), ChannelSelect::R);
            renderer.material_states()[0].alpha_mode
        };
        assert_eq!(
            assign(&mut renderer, TextureSlot::BaseColor, "leaf.png"),
            AlphaMode::Opaque
        );
        assert_eq!(
            assign(&mut renderer, TextureSlot::Opacity, "mask.png"),
            AlphaMode::Blend
        );
        renderer.set_material_param(MaterialEdit {
            index: 0,
            change: MaterialChange::AlphaMode(AlphaMode::Clip),
        });
        assert_eq!(
            assign(&mut renderer, TextureSlot::Opacity, "mask2.png"),
            AlphaMode::Clip
        );

        renderer.clear_texture_slot(0, TextureSlot::BaseColor);
        assert_eq!(renderer.material_states()[0].alpha_mode, AlphaMode::Clip);
        assert!(moves(&mut renderer, |r| {
            r.clear_texture_slot(0, TextureSlot::Opacity);
        }));
        assert_eq!(renderer.material_states()[0].alpha_mode, AlphaMode::Opaque);
        assert_eq!(renderer.texture_paths(), Vec::<PathBuf>::new());
    }

    /// What a texture that says nothing beside itself binds as.
    fn binding(material: usize) -> ImportedBinding {
        ImportedBinding {
            material,
            slot: TextureSlot::Roughness,
            channel: ChannelSelect::G,
            workflow: None,
            alpha_mode: None,
            base_color: None,
            emissive: None,
        }
    }

    /// A texture the file names brings what the file says beside it, and leaves alone
    /// what it does not speak of.
    #[test]
    fn an_imported_texture_brings_what_its_file_says() {
        let mut renderer = with_materials(&["hull"]);
        let before = renderer.material_states()[0].clone();
        renderer.bind_imported_texture(&binding(0), "gloss.png".into(), image(1));
        let mut bound = renderer.material_states()[0].clone();
        assert!(bound.textures[TextureSlot::Roughness.index()].is_some());
        bound.textures = before.textures.clone();
        assert_eq!(bound, before);

        let says = ImportedBinding {
            workflow: Some(RoughnessWorkflow::Smoothness),
            alpha_mode: Some(AlphaMode::Clip),
            base_color: Some(Vec3::ONE),
            emissive: Some(Vec3::splat(3.0)),
            ..binding(0)
        };
        assert!(moves(&mut renderer, |r| {
            r.bind_imported_texture(&says, "gloss.png".into(), image(1));
        }));
        let state = &renderer.material_states()[0];
        assert_eq!(state.workflow, RoughnessWorkflow::Smoothness);
        assert_eq!(state.alpha_mode, AlphaMode::Clip);
        assert_eq!(state.base_color, Vec3::ONE);
        assert_eq!(state.emissive, Vec3::splat(3.0));
    }

    /// Every use of every texture that could be read is bound. One that could not
    /// leaves its slot empty and the others as they are.
    #[test]
    fn the_textures_that_decoded_are_bound_to_all_their_uses() {
        let texture = |key: &str, uses: &[(usize, MaterialMap)]| ImportedTexture {
            key: key.into(),
            source: TextureSource::File(key.into()),
            uses: uses
                .iter()
                .map(|&(material, map)| TextureUse {
                    material,
                    map,
                    emission_factor: 1.0,
                })
                .collect(),
        };
        let shared = image(1);
        let loaded = LoadedTextures {
            planned: ImportedTextures {
                textures: vec![
                    texture("broken.png", &[(0, MaterialMap::BaseColor)]),
                    texture(
                        "shared.png",
                        &[(0, MaterialMap::Normal), (1, MaterialMap::BaseColor)],
                    ),
                ],
                missing: Vec::new(),
            },
            images: vec![Err("not an image".to_owned()), Ok(Arc::clone(&shared))],
        };
        let mut renderer = with_materials(&["hull", "deck"]);
        renderer.bind_imported_textures(&loaded);
        let bound: Vec<_> = renderer
            .material_states()
            .iter()
            .enumerate()
            .flat_map(|(material, state)| {
                TextureSlot::ALL.into_iter().filter_map(move |slot| {
                    let binding = state.textures[slot.index()].as_ref()?;
                    Some((material, slot, &binding.image))
                })
            })
            .collect();
        assert_eq!(bound.len(), 2, "{bound:?}");
        assert_eq!((bound[0].0, bound[0].1), (0, TextureSlot::Normal));
        assert_eq!((bound[1].0, bound[1].1), (1, TextureSlot::BaseColor));
        assert!(
            bound
                .iter()
                .all(|(_, _, image)| Arc::ptr_eq(image, &shared))
        );
    }

    /// A file that changed on disk is shown afresh wherever it is used, each use still
    /// reading the channel it did. One that is used nowhere costs no upload.
    #[test]
    fn a_file_read_again_is_shown_wherever_it_is_used() {
        let mut renderer = with_materials(&["hull", "deck"]);
        let orm = PathBuf::from("orm.png");
        let uses = [
            (0, TextureSlot::Roughness, ChannelSelect::G),
            (1, TextureSlot::Metallic, ChannelSelect::B),
        ];
        for (material, slot, channel) in uses {
            renderer.set_texture_slot(material, slot, orm.clone(), image(1), channel);
        }
        let other = image(2);
        let color = TextureSlot::BaseColor;
        let rgb = ChannelSelect::Rgb;
        renderer.set_texture_slot(1, color, "deck.png".into(), Arc::clone(&other), rgb);
        assert_eq!(renderer.texture_paths(), [orm.clone(), "deck.png".into()]);

        let fresh = image(3);
        let mut found = false;
        assert!(moves(&mut renderer, |r| {
            found = r.reload_texture(&orm, Arc::clone(&fresh));
        }));
        assert!(found);
        for (material, slot, channel) in uses {
            let binding = renderer.material_states()[material].textures[slot.index()].as_ref();
            assert!(binding.is_some_and(|binding| Arc::ptr_eq(&binding.image, &fresh)));
            assert_eq!(channel_of(&renderer, material, slot), channel);
        }
        let untouched = renderer.material_states()[1].textures[color.index()].as_ref();
        assert!(untouched.is_some_and(|binding| Arc::ptr_eq(&binding.image, &other)));

        assert!(!moves(&mut renderer, |r| {
            found = r.reload_texture(Path::new("elsewhere.png"), image(4));
        }));
        assert!(!found);
    }

    /// An undo puts a whole table back, and the materials keep their names.
    #[test]
    fn a_table_put_back_keeps_its_names() {
        let mut renderer = with_materials(&["hull", "deck"]);
        let before = renderer.material_states().to_vec();
        renderer.set_material_param(MaterialEdit {
            index: 0,
            change: MaterialChange::Metallic(1.0),
        });
        assert_ne!(renderer.material_states(), before);
        assert!(moves(&mut renderer, |r| r.restore_materials(before.clone())));
        assert_eq!(renderer.material_states(), before);
        let names: Vec<_> = renderer
            .material_snapshot()
            .into_iter()
            .map(|material| material.name)
            .collect();
        assert_eq!(names, ["hull", "deck"]);
    }
}
