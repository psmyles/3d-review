//! Model import: FBX through the vendored-ufbx bridge and glTF through our own
//! reader, behind one small, safe API and one funnel (invariant 7).
//!
//! [`load_model`] is the whole of it for a batch caller; the viewer uses
//! [`load_model_staged`] so the mesh reaches the screen before the measurements
//! that do not affect it (each clip's motion envelope, the per-draw-group table)
//! have been made, and [`load_model_with_progress`] to report a stage as it goes.
//!
//! Everything that touches C lives in the `ffi` module, which layers the `unsafe`
//! into two small files and keeps the ~1500 lines of marshalling above them
//! provably safe (invariant 9).
//!
//! A file is somebody else's: whatever is in it, a load ends in a model or in an
//! [`ImportError`], never in a panic the caller has to know about (`guard`).

// Invariant 9, enforced: `unsafe` is refused crate-wide, and each leaf that
// needs it - the bridge call, the pointer leaves, the Windows launch hint and
// the Tracy allocator - opts in with a module-level `allow` that says why.
#![deny(unsafe_code)]

use std::io::Read;
use std::path::Path;

use review_model::{AnimContext, ModelData, SourceExtras};
use thiserror::Error;

mod ffi;
mod funnel;
pub mod gltf;
mod guard;
mod prof;
mod repair;
mod startup;
mod tracy_alloc;
mod warning;

pub use guard::in_import;
pub use startup::{StartupShow, startup_show};
#[cfg(windows)]
pub use startup::{show_window_maximized, show_window_minimized};
pub use tracy_alloc::TracyAllocator;
pub use warning::{GltfPart, ImportWarning};

/// Why a file did not load. The variants a reader can do something about say
/// which situation it is, for `review-labels` to put in words; `LoadFailed` is the
/// parser's own diagnostic.
#[derive(Debug, Error)]
pub enum ImportError {
    /// A file of a type nothing here reads: its extension, empty when it has none.
    #[error("unsupported file extension: {0:?}")]
    UnsupportedExtension(String),
    /// What Git leaves in place of a large file it has not fetched.
    #[error("the file is a Git LFS pointer, not the model")]
    LfsPointer,
    /// The file's meshes are packed with this glTF extension.
    #[error("the file's meshes are compressed with {0}")]
    GltfCompressed(String),
    /// The file says it cannot be read without this glTF extension.
    #[error("the file requires the glTF extension {0}")]
    GltfExtension(String),
    /// The glTF keeps part of itself in this file, which could not be read.
    #[error("part of the model is in {file}, which could not be read: {reason}")]
    GltfSeparateFile { file: String, reason: String },
    /// The file was read and has nothing in it: no mesh, no bone, no node at all.
    #[error("there is nothing in the file")]
    Empty,
    #[error("failed to load model: {0}")]
    LoadFailed(String),
    /// The source-property capture could not be read; the model it was taken with
    /// stands without it.
    #[error("{0}")]
    SourceProperties(String),
    #[error("the import was cancelled")]
    Cancelled,
}

/// A shared "is this load still wanted?" flag, checked from inside the parse.
///
/// Dropping a superseded result when it arrives — which `app` has always done by
/// generation — keeps the wrong model off screen but recovers none of the work.
/// Parsing a 120 MB FBX is ~1.6 s and the measuring stages behind it another
/// ~3 s, all of it spent producing something nobody will look at, and dropping
/// one model on the viewer after another is an ordinary thing to do.
///
/// The counter is the caller's own request generation: the token is live while
/// it still reads the value the token was made with. That makes cancellation a
/// consequence of the check `app` already performs, rather than a second piece of
/// state to keep in step with it.
pub use review_model::CancelToken;

/// The stage an import is in, as reported to [`load_model_with_progress`].
///
/// These are the five measured phases of a load, in order; the numbers beside
/// them are a 2.8M-triangle, 120 MB FBX, which is the shape that made a progress
/// indicator worth having at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportStage {
    /// ufbx parsing the file (~1.6 s). The one stage with a real denominator:
    /// `done`/`total` are bytes, straight from ufbx's own progress callback.
    Reading,
    /// Marshaling the bridge's flat arrays into `ModelData`, validating them, and
    /// the rest-pose bounds and tangents the first frame needs (~0.3 s). No
    /// denominator. The model is drawable at the end of this stage.
    Building,
    /// Marshaling the source-property capture ([`SourceExtras`]) — authored
    /// properties, textures, topology layers, curves. No denominator, and after
    /// the model is on screen — see [`PendingExtras`].
    Extras,
    /// Measuring each clip's motion envelope (~0.6 s); `done`/`total` count clips.
    /// Runs *after* the model is on screen — see [`measure_clip_bounds`].
    Measuring,
    /// The per-draw-group stats table (~2.6 s). No denominator, and also after the
    /// model is on screen — see [`ModelData::mesh_group_stats`].
    Finishing,
}

impl ImportStage {
    /// A stable English name for this stage, for logs and the profiler. Not
    /// user-facing: the loading card names a stage through `app`'s own catalog
    /// key for it (invariant 12).
    pub fn label(self) -> &'static str {
        match self {
            Self::Reading => "Reading",
            Self::Building => "Building mesh",
            Self::Extras => "Reading source properties",
            Self::Measuring => "Measuring animation",
            Self::Finishing => "Measuring stats",
        }
    }
}

/// One progress report from an import. `total` is 0 when the stage has no
/// denominator, in which case only the stage itself is meaningful.
#[derive(Debug, Clone, Copy)]
pub struct ImportProgress {
    pub stage: ImportStage,
    pub done: u64,
    pub total: u64,
}

impl ImportProgress {
    /// A stage with no denominator, or one that hasn't started counting.
    pub fn stage(stage: ImportStage) -> Self {
        Self {
            stage,
            done: 0,
            total: 0,
        }
    }

    /// How far through this stage the import is, `None` when it can't be known.
    pub fn fraction(self) -> Option<f32> {
        (self.total > 0).then(|| (self.done as f32 / self.total as f32).clamp(0.0, 1.0))
    }
}

/// What [`load_model_with_progress`] reports through. Called on the importing
/// thread — from inside the ufbx parse for [`ImportStage::Reading`] — so it must
/// be cheap and must not block: `app` throttles and forwards to the event loop.
pub type ProgressSink<'a> = &'a dyn Fn(ImportProgress);

/// What a load reads: a file on disk, or a file's bytes already in memory.
#[derive(Clone, Copy)]
pub(crate) enum Source<'a> {
    Path(&'a Path),
    /// `name` is the file's own path when it is known, or just its name: what the
    /// model is named after, and what the files it names (textures, a `.gltf`'s
    /// buffers) are found beside.
    Bytes {
        bytes: &'a [u8],
        name: &'a Path,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Fbx,
    Gltf,
}

impl<'a> Source<'a> {
    /// The file's path, or the name its bytes came with.
    pub(crate) fn name(self) -> &'a Path {
        match self {
            Self::Path(path) | Self::Bytes { name: path, .. } => path,
        }
    }

    /// A file is what its extension says; bytes have none to trust, and are glTF
    /// when they look it (a GLB header, or JSON) and FBX otherwise.
    fn format(self) -> Result<Format, ImportError> {
        match self {
            Self::Path(path) => {
                let extension = path
                    .extension()
                    .map(|extension| extension.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if extension.eq_ignore_ascii_case("fbx") {
                    Ok(Format::Fbx)
                } else if is_gltf_extension(&extension) {
                    Ok(Format::Gltf)
                } else {
                    Err(ImportError::UnsupportedExtension(extension))
                }
            }
            Self::Bytes { bytes, .. } if gltf::sniff(bytes) => Ok(Format::Gltf),
            Self::Bytes { .. } => Ok(Format::Fbx),
        }
    }

    /// Whether this is the text Git leaves in place of a file it keeps in LFS and
    /// has not fetched: the usual reason a model in a fresh checkout is not one.
    fn is_lfs_pointer(self) -> bool {
        const HEAD: &[u8] = b"version https://git-lfs.github.com/spec/";
        match self {
            Self::Path(path) => {
                let mut head = [0u8; HEAD.len()];
                std::fs::File::open(path)
                    .and_then(|mut file| file.read_exact(&mut head))
                    .is_ok_and(|()| head == HEAD)
            }
            Self::Bytes { bytes, .. } => bytes.starts_with(HEAD),
        }
    }
}

/// The one way in, whatever the format and wherever the bytes are.
fn open(
    source: Source<'_>,
    progress: ProgressSink<'_>,
    capture_extras: bool,
    cancel: Option<&CancelToken>,
) -> Result<StagedImport, ImportError> {
    let format = source.format()?;
    guard::guarded(|| match format {
        Format::Fbx => ffi::load_fbx(source, progress, capture_extras, cancel),
        Format::Gltf => gltf::load(source, progress, cancel),
    })
    .map_err(|error| match error {
        ImportError::LoadFailed(_) if source.is_lfs_pointer() => ImportError::LfsPointer,
        error => error,
    })
}

/// Import `path` completely, reporting nothing: the drawable model plus every
/// measurement [`load_model_with_progress`] leaves for the caller. What a test or
/// a batch tool wants; the viewer takes the staged path instead, so it can put
/// the mesh on screen before the measuring is done.
pub fn load_model(path: impl AsRef<Path>) -> Result<ModelData, ImportError> {
    let mut model = load_model_with_progress(path, &|_| {})?;
    model.stats.gpu_vertex_count = model.count_gpu_vertices();
    Ok(model)
}

/// [`load_model`] plus the source-property capture, for tests: one that cannot
/// be read fails here, where [`StagedImport::finish`] only says so. `None` extras
/// means the format has no capture (glTF).
pub fn load_model_full(
    path: impl AsRef<Path>,
) -> Result<(ModelData, Option<SourceExtras>), ImportError> {
    let StagedImport { mut model, extras } = load_model_staged(path, &|_| {})?;
    model.stats.gpu_vertex_count = model.count_gpu_vertices();
    let extras = extras.marshal(&model)?;
    Ok((model, extras))
}

/// A drawable model plus the source-property capture still waiting to be
/// marshaled. See [`load_model_staged`].
#[derive(Debug)]
pub struct StagedImport {
    pub model: ModelData,
    pub extras: PendingExtras,
}

/// A model read whole: see [`StagedImport::finish`].
#[derive(Debug)]
pub struct Import {
    pub model: ModelData,
    pub extras: Option<SourceExtras>,
    pub warnings: Vec<ImportWarning>,
}

impl StagedImport {
    /// What the import had to leave out to load the model at all — see
    /// [`PendingExtras::warnings`].
    pub fn warnings(&self) -> &[ImportWarning] {
        self.extras.warnings()
    }

    /// The rest of the import, at once: what a caller with no screen to put the
    /// model on first wants. A source-property capture that cannot be read costs
    /// the model nothing; it is one more warning.
    pub fn finish(self) -> Import {
        let Self { mut model, extras } = self;
        model.stats.gpu_vertex_count = model.count_gpu_vertices();
        let mut warnings = extras.warnings().to_vec();
        let extras = extras.marshal(&model).unwrap_or_else(|error| {
            warnings.push(ImportWarning::SourceProperties {
                reason: error.to_string(),
            });
            None
        });
        Import {
            model,
            extras,
            warnings,
        }
    }
}

/// The source-property capture as the C bridge left it: taken in the same
/// extraction call as the geometry (invariant 7), but marshaled into
/// [`SourceExtras`] only when [`PendingExtras::marshal`] is called — which
/// `app` does *after* it has published the model, so the viewport shows the
/// mesh first and the properties stream in behind it. The C buffers are freed
/// when this is marshaled or dropped, on every path.
#[derive(Default)]
pub struct PendingExtras {
    handle: Option<ffi::ExtrasHandle>,
    /// Why the bridge dropped the capture, when it did: the model loaded, and
    /// `marshal` reports this rather than publishing nothing in silence.
    dropped: Option<String>,
    /// What the import left out so the model could load at all.
    warnings: Vec<ImportWarning>,
}

impl PendingExtras {
    /// Nothing captured, but these warnings to pass on: a glTF import, which
    /// has no FBX property capture and keeps what it needs on the model.
    pub fn with_warnings(warnings: Vec<ImportWarning>) -> Self {
        Self {
            warnings,
            ..Self::default()
        }
    }

    /// What the import had to leave out of the model (or of the capture) to
    /// load it at all — a malformed animation key, blend shape or skin binding is
    /// dropped on its own rather than failing the whole file, and this is the
    /// record of it, for the caller to show. Empty for a file that loaded whole.
    pub fn warnings(&self) -> &[ImportWarning] {
        &self.warnings
    }

    /// Marshal the capture against the model it was taken with. `Ok(None)` when
    /// nothing was captured; `Err` when the capture does not describe `model`
    /// (a drift the funnel guard [`SourceExtras::validate`] caught) or the
    /// bridge had to drop it (out of memory, a count past its limits), in which
    /// case nothing is published and the model stands without it.
    pub fn marshal(self, model: &ModelData) -> Result<Option<SourceExtras>, ImportError> {
        let _z = crate::prof::zone!("Marshal Extras");
        if let Some(reason) = self.dropped {
            return Err(ImportError::SourceProperties(reason));
        }
        self.handle
            .map(|handle| guard::guarded(|| handle.marshal(model)))
            .transpose()
    }
}

impl std::fmt::Debug for PendingExtras {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PendingExtras")
    }
}

/// [`load_model_with_progress`] that also keeps the source-property capture,
/// for the caller to marshal once the model is on screen. Same stages, same
/// stopping point for the model itself.
pub fn load_model_staged(
    path: impl AsRef<Path>,
    progress: ProgressSink<'_>,
) -> Result<StagedImport, ImportError> {
    load_model_staged_cancellable(path, progress, None)
}

/// [`load_model_staged`] that abandons the parse when `cancel` says the request
/// has been superseded, reporting [`ImportError::Cancelled`].
///
/// The check rides the progress callback, which ufbx already calls every 512 KB,
/// so a cancelled load stops within a fraction of a second rather than running to
/// completion for a result that will be thrown away.
pub fn load_model_staged_cancellable(
    path: impl AsRef<Path>,
    progress: ProgressSink<'_>,
    cancel: Option<&CancelToken>,
) -> Result<StagedImport, ImportError> {
    open(Source::Path(path.as_ref()), progress, true, cancel)
}

/// [`load_model_staged`] over a file already in memory — what a shell extension
/// is handed, which gets the file's bytes as a stream rather than its path.
/// `name` is the file's own path when the caller knows it, or just its name: the
/// model is named after it, and the files it names are found beside it.
pub fn load_model_staged_from_bytes(
    bytes: &[u8],
    name: &Path,
) -> Result<StagedImport, ImportError> {
    open(Source::Bytes { bytes, name }, &|_| {}, true, None)
}

/// Import `path` as far as *drawable*, reporting each stage to `progress` as it
/// goes: geometry, materials, the scene graph, the rest-pose bounds the camera
/// frames on, and tangents.
///
/// This is the one import funnel (invariant 7), and it stops where the viewport
/// stops caring. Two measurements are deliberately **not** made here, because
/// nothing on screen needs them and together they are the majority of a large
/// load — a 2.8M-triangle scene reaches this point in 1.8 s and takes another
/// 3.2 s to measure:
///
/// * each clip's motion envelope ([`measure_clip_bounds`]), which only framing
///   and the bounding box on a *selected* clip use;
/// * the per-draw-group table ([`ModelData::mesh_group_stats`]) behind the stats
///   card's GPU Verts row and its scoped columns — hence `stats.gpu_vertex_count`
///   is left `0`, which the card reads as "not measured yet" and simply omits.
///
/// The caller makes them when it wants them; [`load_model`] makes them straight
/// away, `app` makes them on the import worker after the model is on screen and
/// folds each into the UI as it lands.
pub fn load_model_with_progress(
    path: impl AsRef<Path>,
    progress: ProgressSink<'_>,
) -> Result<ModelData, ImportError> {
    open(Source::Path(path.as_ref()), progress, false, None).map(|staged| staged.model)
}

/// Whether `extension` names a format this crate reads: `fbx`, `gltf` or
/// `glb`, in any case.
pub fn is_supported_extension(extension: &str) -> bool {
    extension.eq_ignore_ascii_case("fbx") || is_gltf_extension(extension)
}

/// `gltf` or `glb`, in any case.
pub fn is_gltf_extension(extension: &str) -> bool {
    extension.eq_ignore_ascii_case("gltf") || extension.eq_ignore_ascii_case("glb")
}

/// Each clip's motion envelope — the union of the posed mesh's bounds over every
/// frame — parallel to [`ModelData::animations`]. `None` for a clip that moves
/// nothing measurable.
///
/// Split out of the import funnel so it can run *after* the model is drawn (see
/// [`load_model_with_progress`]); it lives here rather than in the caller so the
/// [`AnimContext`] is built once rather than per clip. Each clip is stepped at
/// its own frame rate.
pub fn measure_clip_bounds(model: &ModelData) -> Vec<Option<review_model::Bounds>> {
    measure_clip_bounds_of(model, &model.animations)
}

/// How many frames of one clip a thread measures at a time. Small enough that a
/// long clip is shared out among the cores; large enough that the rest pose each
/// piece measures again for the static corners stays a small part of it.
const ENVELOPE_FRAMES_PER_PIECE: usize = 128;

/// [`measure_clip_bounds`] for clips that are not `model`'s own but play on it —
/// an attached animation file's, already re-pointed at `model`.
///
/// Measured on every core. Each frame is a pose and a walk of the moving mesh,
/// independent of every other, and a rig's clips are many and long: nine body
/// clips on a 210k-triangle character were 9.8 s on one thread, and one of them
/// was over a third of the frames, so sharing out whole clips still left that one
/// on a single core for 4 s. The clips are therefore cut into pieces of
/// [`ENVELOPE_FRAMES_PER_PIECE`] frames, which the threads claim one at a time,
/// and each clip's pieces are united. That is exact — a box is a minimum and a
/// maximum, which do not depend on the order they were taken in — so the result
/// is the same on any number of threads.
pub fn measure_clip_bounds_of(
    model: &ModelData,
    clips: &[review_model::AnimationClip],
) -> Vec<Option<review_model::Bounds>> {
    use std::sync::atomic::{AtomicUsize, Ordering};

    if clips.is_empty() {
        return Vec::new();
    }
    let ctx = AnimContext::new(model);
    let pieces: Vec<(usize, std::ops::Range<usize>)> = clips
        .iter()
        .enumerate()
        .flat_map(|(index, clip)| {
            let frames = clip.frame_count();
            (0..frames)
                .step_by(ENVELOPE_FRAMES_PER_PIECE)
                .map(move |start| {
                    (
                        index,
                        start..(start + ENVELOPE_FRAMES_PER_PIECE).min(frames),
                    )
                })
        })
        .collect();
    let measure = |(index, frames): &(usize, std::ops::Range<usize>)| {
        review_model::anim::clip_bounds_over(model, &ctx, &clips[*index], frames.clone())
    };
    let threads = std::thread::available_parallelism()
        .map_or(1, |count| count.get())
        .min(pieces.len());
    let next = AtomicUsize::new(0);
    let mut bounds: Vec<Option<review_model::Bounds>> = vec![None; clips.len()];
    let mut unite = |index: usize, piece: Option<review_model::Bounds>| {
        if let Some(piece) = piece {
            let whole = bounds[index].get_or_insert(review_model::Bounds::EMPTY);
            whole.include_point(piece.min);
            whole.include_point(piece.max);
        }
    };
    if threads <= 1 {
        for piece in &pieces {
            unite(piece.0, measure(piece));
        }
        return bounds;
    }
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut measured = Vec::new();
                    while let Some(piece) = pieces.get(next.fetch_add(1, Ordering::Relaxed)) {
                        measured.push((piece.0, measure(piece)));
                    }
                    measured
                })
            })
            .collect();
        for worker in workers {
            match worker.join() {
                Ok(measured) => {
                    for (index, piece) in measured {
                        unite(index, piece);
                    }
                }
                // A panic in a measurement is a bug; carry it on rather than
                // report an envelope that was never measured.
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
    });
    bounds
}
