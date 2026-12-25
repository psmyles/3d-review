//! A model loaded for previewing: the mesh, its textures decoded, the pose it rests
//! in and which of its parts are collision meshes.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use review_import::{Import, ImportError};
use review_model::glob::GlobSet;
use review_model::naming::{COLLIDER_NAMES, collider_nodes};
use review_model::{Bounds, DeformPose, ModelData, anim};
use review_render::{LoadedTextures, imported_textures};

/// Where a preview's model comes from.
#[derive(Debug, Clone, Copy)]
pub enum SceneSource<'a> {
    /// A file on disk: textures resolve against its directory.
    Path(&'a Path),
    /// A file's bytes, as Explorer hands a thumbnail handler. `name` is the
    /// file's own path when the shell knows it, or only its name — then the
    /// only textures it can find are embedded ones and those at the absolute
    /// paths the file wrote down.
    Bytes { bytes: &'a [u8], name: &'a Path },
}

/// Why a scene could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error(transparent)]
    Import(#[from] ImportError),
    /// The file loaded but has nothing to draw: a skeleton and its clips, saved
    /// apart from the character they move.
    #[error("the file has no mesh to draw")]
    NothingToDraw,
}

impl LoadError {
    /// Whether the model is in more than one file, and the others can't be read: a
    /// `.gltf` with its mesh in a `.bin` beside it, which Quick Look's sandbox and
    /// Explorer's stream keep out of reach.
    pub fn is_separate_file(&self) -> bool {
        matches!(self, Self::Import(ImportError::GltfSeparateFile { .. }))
    }
}

/// Every scene gets its own id, which is also the revision the renderer keys
/// its mesh buffers on — unique across every mesh a process hands it, as `app`'s
/// own revisions are.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// A model ready to draw: the mesh, the textures its materials name (decoded),
/// and the pose a skinned model rests in.
#[derive(Debug)]
pub struct PreviewScene {
    pub(crate) id: u64,
    pub(crate) model: Arc<ModelData>,
    pub(crate) textures: LoadedTextures,
    /// The rest pose a skinned or blend-shaped model is shown in, as the viewer
    /// shows it; `None` for a static model, which draws its own buffers.
    pub(crate) pose: Option<DeformPose>,
    /// The collision meshes, known by name (sorted node indices). The viewer starts
    /// out drawing them as their edges, so a preview does too: drawn solid, a hull
    /// hides the model inside it.
    pub(crate) colliders: Vec<u32>,
}

impl PreviewScene {
    /// Load `source` and decode its textures, each halved to fit
    /// `max_texture_side` when one is given — a 256-pixel thumbnail has no use
    /// for a 4K map, and halving it on the CPU is cheaper than uploading and
    /// mipping the levels it will never sample.
    pub fn load(source: SceneSource<'_>, max_texture_side: Option<u32>) -> Result<Self, LoadError> {
        let (staged, model_path) = match source {
            SceneSource::Path(path) => {
                let staged = review_import::load_model_staged(path, &|_| {})?;
                (staged, Some(path))
            }
            SceneSource::Bytes { bytes, name } => {
                let staged = review_import::load_model_staged_from_bytes(bytes, name)?;
                (staged, name.is_absolute().then_some(name))
            }
        };
        let Import {
            model,
            extras,
            warnings,
        } = staged.finish();
        for warning in &warnings {
            log::warn!(
                "{}: loaded without part of the file: {warning:?}",
                model.name
            );
        }
        if model.vertices.is_empty() || model.indices.is_empty() {
            return Err(LoadError::NothingToDraw);
        }
        // The capture is only needed to find the textures: everything else in it
        // is for an exporter, and it is dropped here rather than held beside the
        // decoded images for as long as the preview is up.
        let textures = extras.map_or_else(LoadedTextures::default, |extras| {
            imported_textures::load(&model.materials, &extras, model_path, max_texture_side)
        });
        for name in &textures.planned.missing {
            log::info!("{}: texture not found: {name}", model.name);
        }
        for (texture, error) in textures.failures() {
            log::warn!(
                "{}: texture {} did not decode: {error}",
                model.name,
                texture.key.display()
            );
        }
        Ok(Self::new(model, textures))
    }

    /// `model` as the viewer opens it.
    pub(crate) fn new(model: ModelData, textures: LoadedTextures) -> Self {
        let colliders = GlobSet::new(COLLIDER_NAMES)
            .map(|names| collider_nodes(&model, &names))
            .unwrap_or_default();
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            pose: anim::rest_deform(&model),
            colliders,
            model: Arc::new(model),
            textures,
        }
    }

    /// The model's name: its file name without the extension.
    pub fn name(&self) -> &str {
        &self.model.name
    }

    /// What framing fits: the model's bounds at its rest pose.
    pub fn bounds(&self) -> Option<Bounds> {
        self.model.bounds
    }

    /// The authored names of textures the model names that could not be found.
    pub fn missing_textures(&self) -> &[String] {
        &self.textures.planned.missing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/test_models")
            .join(name)
    }

    /// Skip a fixture test in a checkout without fixtures — unless
    /// `REVIEW_REQUIRE_FIXTURES` says this run may not (`scripts/check`).
    fn present(path: &Path) -> bool {
        if path.exists() {
            return true;
        }
        assert!(
            !std::env::var_os("REVIEW_REQUIRE_FIXTURES").is_some_and(|value| value != "0"),
            "REVIEW_REQUIRE_FIXTURES is set, so this run may not skip: {} is missing",
            path.display()
        );
        false
    }

    /// The thumbnail's way in (bytes, named by the stream) and the preview's
    /// (the path) are the same model, ready to draw.
    #[test]
    fn a_scene_from_bytes_is_the_scene_from_the_path() {
        let path = fixture("SM_Wall_Break_4x3m.fbx");
        if !present(&path) {
            return;
        }
        let from_path = PreviewScene::load(SceneSource::Path(&path), None).expect("loads");
        let bytes = std::fs::read(&path).expect("read the fixture");
        let from_bytes = PreviewScene::load(
            SceneSource::Bytes {
                bytes: &bytes,
                name: Path::new("SM_Wall_Break_4x3m.fbx"),
            },
            Some(256),
        )
        .expect("loads from bytes");
        assert_eq!(from_bytes.model.vertices, from_path.model.vertices);
        assert_eq!(from_bytes.bounds(), from_path.bounds());
        assert_eq!(from_bytes.name(), "SM_Wall_Break_4x3m");
        assert_ne!(
            from_bytes.id, from_path.id,
            "every scene is its own mesh revision"
        );
    }

    /// A glb is one file, so bytes are enough for it. A `.gltf` may not be, and then
    /// says why there is nothing to show.
    #[test]
    fn a_gltf_loads_from_bytes_when_it_is_one_file() {
        let path = fixture("hierarchy.glb");
        if !present(&path) {
            return;
        }
        let load = |bytes: &[u8], name: &str| {
            let name = Path::new(name);
            PreviewScene::load(SceneSource::Bytes { bytes, name }, Some(256))
        };
        let from_path = PreviewScene::load(SceneSource::Path(&path), None).expect("loads");
        let bytes = std::fs::read(&path).expect("read the fixture");
        let from_bytes = load(&bytes, "hierarchy.glb").expect("loads from bytes");
        assert_eq!(from_bytes.model.vertices, from_path.model.vertices);
        assert_eq!(from_bytes.name(), "hierarchy");

        let apart = br#"{ "asset": { "version": "2.0" },
            "buffers": [{ "uri": "crate.bin", "byteLength": 36 }] }"#;
        let error = load(apart, "crate.gltf").expect_err("only half of it is here");
        assert!(error.is_separate_file(), "{error}");
    }

    #[test]
    fn a_file_that_is_not_an_fbx_does_not_load() {
        let result = PreviewScene::load(
            SceneSource::Bytes {
                bytes: b"not an fbx",
                name: Path::new("broken.fbx"),
            },
            None,
        );
        assert!(matches!(result, Err(LoadError::Import(_))));
    }
}
