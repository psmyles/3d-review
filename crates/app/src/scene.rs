//! The model on screen, with everything known about it alone.
//!
//! Held together so it is replaced together (`App::replace_scene_model`): what is
//! measured about one model indexes its nodes and triangles, and says something else
//! about the next.

use std::path::PathBuf;
use std::sync::Arc;

use review_model::{ModelData, PosedScene, SceneBvh, SourceExtras};

use crate::colliders::ColliderCache;
use crate::paths::FileStamp;

/// The model on screen. The default is the empty viewport the viewer starts with.
#[derive(Default)]
pub(crate) struct Scene {
    pub(crate) model: Arc<ModelData>,
    /// What the renderer knows [`Self::model`] by (`App::next_model_revision`).
    pub(crate) revision: u64,
    /// The files the session was opened from: the model's own first, then each
    /// attached animation file, in the order they were attached (so entry `n` is
    /// file `n` of a `review_model::ClipId`). What a rig taking over from a
    /// stand-in skeleton opens again, and what the notices name.
    pub(crate) files: Vec<PathBuf>,
    /// The model's file as the viewer left it, once an export has replaced it:
    /// the change that raises is the viewer's own, and is not opened.
    pub(crate) written: Option<FileStamp>,
    /// The source-property capture that accompanies [`Self::model`]: everything the
    /// file authored that the viewer does not draw with, carried so an export can
    /// write it back. `None` until the import worker marshals it, which happens right
    /// after the mesh is on screen.
    pub(crate) extras: Option<Arc<SourceExtras>>,
    /// Per-mesh-part triangle BVH over [`Self::model`]: the spatial index behind both
    /// the viewport pick and the bounding-box dimension labels' occlusion.
    ///
    /// Built on the **import worker**, once, after the model is already on screen,
    /// and posted back as its own measurement — the build is `O(n log n)` over every
    /// triangle, which on a multi-million-triangle scene is far too long to spend on
    /// the main thread (invariant 6), and a pick has to answer the first time the
    /// pointer moves.
    ///
    /// `None` until it lands, which every reader treats as "not ready": the labels
    /// draw unoccluded and a pick finds nothing, for the moment between the mesh
    /// appearing and this arriving.
    pub(crate) bvh: Option<Arc<SceneBvh>>,
    /// [`Self::bvh`] projected onto the pose currently drawn, so a pick on an animated
    /// model hits the mesh where it is rather than where its bind pose sits. Keyed on
    /// the pose revision, so a paused clip is indexed once however long it is looked
    /// at, and a static model never builds one at all.
    pub(crate) posed_pick: Option<(u64, PosedScene)>,
    /// Which nodes are collision meshes, worked out once per list of names
    /// (`colliders.rs`).
    pub(crate) colliders: ColliderCache,
}

#[cfg(test)]
impl Scene {
    /// `model` on screen, with nothing measured about it yet.
    pub(crate) fn showing(model: ModelData) -> Self {
        Self {
            model: Arc::new(model),
            ..Self::default()
        }
    }
}
