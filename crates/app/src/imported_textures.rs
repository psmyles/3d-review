//! The textures the model's own materials name, found, decoded and bound as it
//! loads (an `impl App` block).
//!
//! The capture that names them (`review_model::SourceExtras`) is marshaled on
//! the import worker just after the mesh is on screen, so this starts when that
//! lands: a worker of its own plans the textures (embedded bytes, or the first
//! authored path that exists — `review_render::imported_textures`), decodes
//! them in parallel, and posts them back in one message. Each image then joins
//! the scene texture pool exactly as an imported one would — so the Inspector
//! lists it, the Tex viewport shows it, and a file on disk reloads when it is
//! saved — and is bound to every slot the materials use it for.
//!
//! They are part of the file rather than an edit, so they are written into every
//! step of the undo history ([`App::set_file_textures`]): undoing a color nudged
//! in the second before they landed leaves them on, and a slot the user filled or
//! cleared in that second keeps what they chose.
//!
//! A model opened again after its file changed goes through here too. Until its
//! textures land, its materials wear the previous version's.

use std::path::PathBuf;
use std::sync::Arc;

use review_model::{CancelToken, MaterialMap, ModelData, SourceExtras};
use review_render::{DecodedImage, ImportedTexture, imported_textures};
use review_ui::{ActivityId, NoticeKind};

use crate::events::UserEvent;
use crate::jobs::{JobKind, Post, Worker};
use crate::loading::file_label;
use crate::{App, keys, prof};

/// The model's textures, found and decoded on a worker.
#[derive(Debug)]
pub(crate) struct ImportedTexturesLoaded {
    /// The load's token: one stopped since, by its card or by another model, is dropped.
    job: CancelToken,
    activity: ActivityId,
    /// What there was, or why the load broke off.
    found: Result<FoundTextures, String>,
}

#[derive(Debug)]
struct FoundTextures {
    textures: Vec<(ImportedTexture, Result<Arc<DecodedImage>, String>)>,
    /// The authored names of textures that were named but not found.
    missing: Vec<String>,
}

/// Whether any material of `model` names a texture at all — a model that names
/// none starts no worker and raises no card.
fn names_textures(model: &ModelData) -> bool {
    model.materials.iter().any(|material| {
        MaterialMap::ALL
            .iter()
            .any(|&map| material.map(map).is_some())
    })
}

impl App {
    /// Find and decode the textures the model on screen names, now that the
    /// capture naming them has landed.
    pub(crate) fn load_imported_textures(&mut self) {
        let Some(extras) = self.scene.extras.clone() else {
            return;
        };
        let model = Arc::clone(&self.scene.model);
        if !names_textures(&model) {
            // Which, for a model opened again, may be news.
            self.set_file_textures(&[]);
            return;
        }
        let model_path = self.scene.files.first().cloned();
        let (activity, job) = self.begin_job(
            JobKind::ModelTextures,
            review_localization::tr(keys::app_notifications::LOADING_TEXTURES),
        );
        self.gate_textures_loading();
        let loaded = {
            let job = job.clone();
            move |found| {
                UserEvent::ImportedTexturesLoaded(Box::new(ImportedTexturesLoaded {
                    job,
                    activity,
                    found,
                }))
            }
        };
        let failed = {
            let loaded = loaded.clone();
            move |reason| loaded(Err(reason))
        };
        // Stopped, it starts no further image; those already decoding finish.
        let load = move |_: Post<'_>| loaded(Ok(load(&model, &extras, model_path, &job)));
        self.spawn_job(Worker::Thread("model-textures"), load, failed);
    }

    /// Pool and bind the model's textures, and say which could not be loaded.
    pub(crate) fn handle_imported_textures_loaded(&mut self, message: ImportedTexturesLoaded) {
        let ImportedTexturesLoaded {
            job,
            activity,
            found,
        } = message;
        self.end_job(activity);
        if job.is_cancelled() {
            log::debug!("model textures no longer wanted, dropped");
            return;
        }
        let FoundTextures { textures, missing } = match found {
            Ok(found) => found,
            Err(reason) => {
                self.gate_textures_abandoned();
                self.notifications
                    .warning(keys::app_notifications::model_textures_failed(reason));
                return;
            }
        };

        let mut unreadable = Vec::new();
        let mut loaded = Vec::new();
        for (texture, image) in textures {
            let image = match image {
                Ok(image) => image,
                Err(error) => {
                    log::warn!(
                        "model texture {} could not be read: {error}",
                        texture.key.display()
                    );
                    unreadable.push((file_label(&texture.key), error));
                    continue;
                }
            };
            if texture.source.is_embedded() {
                // Its key names no file, so there is nothing to watch.
                self.textures.embedded.insert(texture.key.clone());
            }
            loaded.push((texture, image));
        }
        let bound = self.set_file_textures(&loaded);
        log::info!(
            "model textures: {bound} binding(s), {} not found, {} unreadable",
            missing.len(),
            unreadable.len()
        );
        self.gate_textures_bound(bound);
        self.request_redraw();
        self.report_textures_not_loaded(&missing, unreadable);
    }

    /// One card listing every texture the model names that could not be loaded.
    fn report_textures_not_loaded(
        &mut self,
        missing: &[String],
        unreadable: Vec<(String, String)>,
    ) {
        let count = missing.len() + unreadable.len();
        if count == 0 {
            return;
        }
        let model = self
            .scene
            .files
            .first()
            .map(|path| file_label(path))
            .unwrap_or_default();
        let lines = missing
            .iter()
            .map(|name| keys::app_notifications::texture_not_found(name.clone()))
            .chain(unreadable.into_iter().map(|(name, detail)| {
                keys::app_notifications::TextureUnreadable { file: name, detail }.text()
            }))
            .collect();
        self.notifications.report(
            NoticeKind::Warning,
            keys::app_notifications::TexturesNotLoaded {
                count: count as f64,
                model,
            }
            .text(),
            lines,
        );
    }
}

/// Plan and decode `model`'s textures. Runs on the worker.
fn load(
    model: &ModelData,
    extras: &SourceExtras,
    model_path: Option<PathBuf>,
    job: &CancelToken,
) -> FoundTextures {
    let _z = prof::zone!("Load Model Textures");
    let loaded = imported_textures::load_cancellable(
        &model.materials,
        extras,
        model_path.as_deref(),
        None,
        Some(job),
    );
    for name in &loaded.planned.missing {
        log::warn!("model texture not found: {name}");
    }
    FoundTextures {
        textures: loaded
            .planned
            .textures
            .into_iter()
            .zip(loaded.images)
            .collect(),
        missing: loaded.planned.missing,
    }
}
