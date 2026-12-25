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
use std::sync::atomic::{AtomicU64, Ordering};

use review_model::{CancelToken, MaterialMap, ModelData, SourceExtras};
use review_render::{DecodedImage, ImportedTexture, imported_textures};
use review_ui::{ActivityId, NoticeKind};

use crate::events::UserEvent;
use crate::loading::file_label;
use crate::{App, keys, prof};

/// The model's textures, found and decoded on a worker.
#[derive(Debug)]
pub(crate) struct ImportedTexturesLoaded {
    textures: Vec<(ImportedTexture, Result<Arc<DecodedImage>, String>)>,
    /// The authored names of textures that were named but not found.
    missing: Vec<String>,
    /// The card of the load, which also says which model it was for: a new one
    /// takes the job (`TextureSubsystem::imported_job`) with it.
    activity: ActivityId,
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
        let Some(extras) = self.scene_extras.clone() else {
            return;
        };
        let model = Arc::clone(&self.scene_model);
        if !names_textures(&model) {
            // Which, for a model opened again, may be news.
            self.set_file_textures(&[]);
            return;
        }
        let model_path = self.scene_files.first().cloned();
        let activity = self.notifications.begin_activity(review_localization::tr(
            keys::app_notifications::LOADING_TEXTURES,
        ));
        self.gate_textures_loading();
        // A counter of this load's own, which its card's Cancel and a new model
        // move (`cancel_imported_textures`, `supersede_imported_textures`).
        let stop = Arc::new(AtomicU64::new(0));
        let cancel = CancelToken::new(Arc::clone(&stop), 0);
        self.textures.imported_job = Some((activity, stop));
        let Some(proxy) = self.textures.proxy.clone() else {
            // No event loop to post back through (a headless run): load in place.
            let loaded = load(&model, &extras, model_path, activity, &cancel);
            self.handle_imported_textures_loaded(loaded);
            return;
        };
        let spawned = std::thread::Builder::new()
            .name("model-textures".into())
            .spawn(move || {
                prof::thread_name("model-textures");
                let loaded = load(&model, &extras, model_path, activity, &cancel);
                // A send failure only means the event loop has exited.
                let _ = proxy.send_event(UserEvent::ImportedTexturesLoaded(Box::new(loaded)));
            });
        if let Err(error) = spawned {
            log::error!("could not start the model texture thread: {error}");
            self.textures.imported_job = None;
            self.notifications.end_activity(activity);
            self.gate_textures_abandoned();
        }
    }

    /// The model-textures card's Cancel: stop decoding them. Whether `activity`
    /// was that card.
    ///
    /// No further image starts; those already decoding finish, and the whole
    /// result is dropped when it lands. The model keeps the materials it has:
    /// untextured, or in the previous version's textures when it was opened
    /// again after a change.
    pub(crate) fn cancel_imported_textures(&mut self, activity: ActivityId) -> bool {
        match &self.textures.imported_job {
            Some((card, stop)) if *card == activity => {
                stop.fetch_add(1, Ordering::Relaxed);
                log::info!("model textures cancelled");
                true
            }
            _ => false,
        }
    }

    /// The model on screen is being replaced: stop finding and decoding its
    /// textures, and drop what lands of them.
    pub(crate) fn supersede_imported_textures(&mut self) {
        if let Some((_, stop)) = self.textures.imported_job.take() {
            stop.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Pool and bind the model's textures, and say which could not be loaded.
    pub(crate) fn handle_imported_textures_loaded(&mut self, message: ImportedTexturesLoaded) {
        let ImportedTexturesLoaded {
            textures,
            missing,
            activity,
        } = message;
        self.notifications.end_activity(activity);
        let Some((_, stop)) = self
            .textures
            .imported_job
            .take_if(|(card, _)| *card == activity)
        else {
            log::debug!("model textures superseded, dropped");
            return;
        };
        // Read here rather than on the worker: a Cancel clicked after the last
        // image decoded but before this landed still means "don't".
        if stop.load(Ordering::Relaxed) != 0 {
            log::debug!("model textures cancelled, dropped");
            self.gate_textures_abandoned();
            return;
        }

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
            .scene_files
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
    activity: ActivityId,
    cancel: &CancelToken,
) -> ImportedTexturesLoaded {
    let _z = prof::zone!("Load Model Textures");
    let loaded = imported_textures::load_cancellable(
        &model.materials,
        extras,
        model_path.as_deref(),
        None,
        Some(cancel),
    );
    for name in &loaded.planned.missing {
        log::warn!("model texture not found: {name}");
    }
    ImportedTexturesLoaded {
        textures: loaded
            .planned
            .textures
            .into_iter()
            .zip(loaded.images)
            .collect(),
        missing: loaded.planned.missing,
        activity,
    }
}
