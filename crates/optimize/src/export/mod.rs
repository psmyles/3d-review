//! Writing a processed LOD chain out: as FBX, through the vendored ufbx_write,
//! or as glb ([`glb`]).
//!
//! ## Shape of the work
//!
//! [`export_fbx`] turns one or more [`ProcessedLod`]s into either a single file
//! holding the whole chain as suffixed sibling nodes, or one file per level. The
//! per-level geometry is regrouped back into meshes (one per source node), the
//! scene graph is either rebuilt or flattened, and the whole payload crosses
//! into C once per file as flat arrays — see `export_bridge.h`.
//!
//! ## What is written
//!
//! Everything the source authored that the optimization stack did not change.
//! With the source-property capture ([`SourceExtras`]) in hand, the export
//! writes the **whole** scene graph — every node, not only the mesh-bearing
//! ones — from each node's authored properties (local transform, rotation
//! order, pivots, pre/post rotations, geometric transform, inherit type,
//! visibility, user properties), its node attribute (bone, light, camera, null,
//! LOD group) with the attribute's own properties, every material with its
//! full property set on the shader model the file declared, the textures and
//! embedded videos those materials reference, the scene's settings and
//! metadata, and the authored tangent basis. Without the capture (a glTF
//! source, which has none, or an export in the moments before it lands) every
//! node is written all the same, from the transform the viewer has, and each
//! material as a Phong one carrying the viewer's PBR figures.
//!
//! Materials are the ones the *source file* declared. Material edits made in
//! the viewer are previews of a look, not authored asset data, so writing them
//! into an exported mesh would quietly change the asset.
//!
//! ## Layout
//!
//! This module is the public face — [`export_fbx`], its report, and the path
//! each level is written to. Everything below it is one builder per part of the
//! payload: [`scene`] defines the payload structs, [`tree`] plans the nodes,
//! [`build`] sequences the builders, [`nodes`] / [`mesh`] / [`materials`] /
//! [`deform`] / [`anim`] / [`settings`] each fill one part of it, and [`write`]
//! hands the whole to C.

use std::path::{Path, PathBuf};

use review_model::{ModelData, SourceExtras};

use crate::notice::ExportNote;
use crate::process::ProcessedLod;
use crate::replace_file::Staged;
use crate::stack::{ExportOptions, LodPackaging};
use crate::{CancelToken, OptError};

mod anim;
mod build;
mod deform;
mod glb;
mod materials;
mod mesh;
mod nodes;
mod scene;
mod settings;
mod tree;
mod unit;
mod user_props;
mod util;
mod write;

pub(crate) use anim::*;
pub(crate) use build::*;
pub(crate) use deform::*;
pub use glb::export_glb;
pub(crate) use materials::*;
pub(crate) use mesh::*;
pub(crate) use nodes::*;
pub(crate) use scene::*;
pub(crate) use settings::*;
pub(crate) use tree::*;
pub(crate) use unit::*;
pub(crate) use user_props::*;
pub(crate) use util::*;
pub(crate) use write::*;

/// What an export actually produced, for the confirmation the user sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportReport {
    /// Every file written, in order.
    pub files: Vec<PathBuf>,
    pub mesh_count: usize,
    pub triangle_count: usize,
    /// Things worth saying about the result — a dropped skin, a node whose
    /// transform could not be inverted, properties that had not loaded.
    pub notes: Vec<ExportNote>,
}

/// True when this build has the vendored ufbx_write compiled in.
pub const fn available() -> bool {
    cfg!(has_ufbxw)
}

/// Write `lods` to `path` in the file type `options` names: [`export_fbx`] or
/// [`export_glb`]. `extras` is only an FBX's to give, and only FBX reads it.
pub fn export(
    lods: &[ProcessedLod],
    source: &ModelData,
    extras: Option<&SourceExtras>,
    path: &Path,
    options: &ExportOptions,
) -> Result<ExportReport, OptError> {
    export_cancellable(lods, source, extras, path, options, None)
}

/// [`export`] that gives up when `cancel` says so, returning
/// [`OptError::Cancelled`] **without replacing any file**.
///
/// Checked before each file is built and once more before the first is put in
/// place. A file being written is finished first - the writer is one call - but
/// it is only ever a staging file, removed as it drops, so a cancel at any
/// point leaves the user's files exactly as they were.
pub fn export_cancellable(
    lods: &[ProcessedLod],
    source: &ModelData,
    extras: Option<&SourceExtras>,
    path: &Path,
    options: &ExportOptions,
    cancel: Option<&CancelToken>,
) -> Result<ExportReport, OptError> {
    match options.file_type {
        crate::stack::ExportFileType::Fbx => fbx(lods, source, extras, path, options, cancel),
        crate::stack::ExportFileType::Glb => glb::glb(lods, source, path, options, cancel),
    }
}

/// [`OptError::Cancelled`] once `cancel` says the export is no longer wanted.
fn check_cancel(cancel: Option<&CancelToken>) -> Result<(), OptError> {
    if crate::cancel::cancelled(cancel) {
        Err(OptError::Cancelled)
    } else {
        Ok(())
    }
}

/// Write `lods` to `path` as FBX, according to `options`.
///
/// `extras` is the source's property capture, when it has landed; without it
/// the export writes what the viewer shows and says so in the report.
///
/// `path` is the file the user chose; under [`LodPackaging::FilePerLod`] it
/// supplies the stem and each level gets a `_LOD<n>` suffix — unless there is
/// only one level, which is written to `path` itself.
pub fn export_fbx(
    lods: &[ProcessedLod],
    source: &ModelData,
    extras: Option<&SourceExtras>,
    path: &Path,
    options: &ExportOptions,
) -> Result<ExportReport, OptError> {
    fbx(lods, source, extras, path, options, None)
}

/// [`export_fbx`], checking `cancel` as [`export_cancellable`] describes.
fn fbx(
    lods: &[ProcessedLod],
    source: &ModelData,
    extras: Option<&SourceExtras>,
    path: &Path,
    options: &ExportOptions,
    cancel: Option<&CancelToken>,
) -> Result<ExportReport, OptError> {
    let _z = crate::prof::zone!("Export FBX");

    if !available() {
        return Err(OptError::Unavailable);
    }
    if lods.is_empty() {
        return Err(OptError::EmptyMesh);
    }

    let mut report = ExportReport {
        files: Vec::new(),
        mesh_count: 0,
        triangle_count: 0,
        notes: Vec::new(),
    };
    if source.gltf.is_some() {
        report.notes.push(ExportNote::GltfIntoFbx);
    } else if extras.is_none() {
        report.notes.push(ExportNote::CaptureNotLoaded);
    }
    if !source.custom_attributes.is_empty() {
        let names = source.custom_attributes.iter();
        report.notes.push(ExportNote::CustomAttributesLeftOut {
            names: names.map(|attribute| attribute.name.clone()).collect(),
        });
    }

    // Every file is written to a temporary sibling first and the whole set is
    // committed only once all of it is on disk. Two things would otherwise go
    // wrong on a failure: ufbx_write opens the destination with `fopen(…, "wb")`,
    // which truncates the user's previous export before writing a byte, and a
    // chain whose third level failed would already have replaced the first two.
    let mut staged: Vec<Staged> = Vec::with_capacity(lods.len());
    // A generated chain replaces the file's own lower LOD levels, as the run
    // that made it did (`process::drop_authored_lods`) — in every file of it.
    let generated = lods.len() > 1;
    let paths = planned_files(lods.iter().map(|lod| lod.level), path, options);
    match options.packaging {
        LodPackaging::SingleFileSuffixed => {
            check_cancel(cancel)?;
            let scene = build_scene(lods, generated, source, extras, options, &mut report)?;
            staged.push(Staged::write(&paths[0], |staging| {
                write_scene(&scene, staging, options.format)
            })?);
        }
        LodPackaging::FilePerLod => {
            for (lod, file) in lods.iter().zip(&paths) {
                check_cancel(cancel)?;
                // Each file holds one level, so its meshes and their nodes keep
                // their plain names rather than a suffix the filename already
                // carries — and the level goes on the source node itself, not
                // on a suffixed copy beside it (see [`tree`]).
                let scene = build_scene(
                    std::slice::from_ref(lod),
                    generated,
                    source,
                    extras,
                    options,
                    &mut report,
                )?;
                staged.push(Staged::write(file, |staging| {
                    write_scene(&scene, staging, options.format)
                })?);
            }
        }
    }

    // The last moment a cancel can leave everything as it was: the staged files
    // are removed as they drop.
    check_cancel(cancel)?;

    // Everything is written; put each file in its place. A rename this late is
    // rare — the directory is known writable, since the staging files are in it
    // — but if one does fail the user still has to be told which of their assets
    // were already replaced, so the report travels with the error.
    for entry in staged {
        let destination = entry.destination().to_path_buf();
        match entry.commit() {
            Ok(committed) => report.files.push(committed),
            Err(error) => {
                dedup_notes(&mut report.notes);
                return Err(OptError::ExportIncomplete {
                    replaced: report.files,
                    failed: destination,
                    reason: error.to_string(),
                });
            }
        }
    }

    dedup_notes(&mut report.notes);
    Ok(report)
}

/// Every note once, in the order it was first raised. The same loss can be
/// reported by several meshes that are not next to each other, which a plain
/// `dedup` (adjacent repeats only) lets through.
fn dedup_notes(notes: &mut Vec<ExportNote>) {
    let mut seen = std::collections::HashSet::new();
    notes.retain(|note| seen.insert(note.clone()));
}

/// The files [`export_fbx`] writes for a chain holding `levels` (each level's
/// number, level 0 first) to `path`, in the order it writes them.
///
/// Public so a caller can decide what to do about files already there *before*
/// it spends a run on a chain it will not write: the batch tool's
/// `--if-exists`. One function, so the two can never disagree about a name.
pub fn planned_files(
    levels: impl IntoIterator<Item = usize>,
    path: &Path,
    options: &ExportOptions,
) -> Vec<PathBuf> {
    let levels: Vec<usize> = levels.into_iter().collect();
    match options.packaging {
        LodPackaging::SingleFileSuffixed => vec![path.to_path_buf()],
        // A lone level is not a chain: there is nothing for a `_LOD0` suffix to
        // distinguish it from, and a stack that only reduces the mesh in place
        // is meant to stand in for the source asset — so it goes to the path the
        // user actually chose.
        LodPackaging::FilePerLod if levels.len() <= 1 => vec![path.to_path_buf()],
        LodPackaging::FilePerLod => levels
            .into_iter()
            .map(|level| level_path(path, level))
            .collect(),
    }
}

/// `asset.fbx` → `asset_LOD2.fbx`.
fn level_path(path: &Path, level: usize) -> PathBuf {
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "mesh".to_owned());
    let extension = path
        .extension()
        .map(|extension| extension.to_string_lossy().into_owned())
        .unwrap_or_else(|| "fbx".to_owned());
    path.with_file_name(format!("{stem}_LOD{level}.{extension}"))
}

/// Unit coverage for the pure helpers. The FFI write path is covered end to end
/// by `tests/export_round_trip.rs`, which reads every written file back.
#[cfg(test)]
mod tests {
    use std::ffi::c_char;

    use super::*;

    #[test]
    fn planned_files_name_a_chain_by_level_and_a_lone_level_by_the_path() {
        let path = Path::new("out/asset.fbx");
        let per_lod = ExportOptions {
            packaging: LodPackaging::FilePerLod,
            ..ExportOptions::default()
        };
        assert_eq!(
            planned_files([0, 1, 2], path, &per_lod),
            [
                PathBuf::from("out/asset_LOD0.fbx"),
                PathBuf::from("out/asset_LOD1.fbx"),
                PathBuf::from("out/asset_LOD2.fbx"),
            ]
        );
        assert_eq!(planned_files([0], path, &per_lod), [path.to_path_buf()]);
        assert_eq!(
            planned_files([0, 1, 2], path, &ExportOptions::default()),
            [path.to_path_buf()]
        );
    }

    #[test]
    fn level_path_suffixes_the_stem_and_keeps_the_extension() {
        assert_eq!(
            level_path(Path::new("out/asset.fbx"), 2),
            PathBuf::from("out/asset_LOD2.fbx")
        );
    }

    #[test]
    fn level_path_supplies_a_name_and_an_extension_when_the_path_has_neither() {
        assert_eq!(
            level_path(Path::new("asset"), 1),
            PathBuf::from("asset_LOD1.fbx")
        );
        assert_eq!(level_path(Path::new(""), 0), PathBuf::from("mesh_LOD0.fbx"));
    }

    #[test]
    fn level_name_suffixes_only_inside_a_chain() {
        assert_eq!(level_name("Body", 0, true), "Body_LOD0");
        assert_eq!(level_name("Body", 2, true), "Body_LOD2");
        assert_eq!(level_name("Body", 0, false), "Body");
        // One file per LOD: the file name carries the level, the node keeps
        // the source's own name.
        assert_eq!(level_name("Body", 2, false), "Body");
    }

    #[test]
    fn unit_scale_follows_the_source_and_snaps_to_the_unit_it_meant() {
        // A centimeter file's 0.01 arrives through an f32, so the naive
        // `x * 100.0` is 0.99999998 — a factor no importer names, and one whose
        // reciprocal drifts every coordinate written with it.
        let centimeters = UnitScale::from_source(0.01);
        assert_eq!(centimeters.unit_scale_cm, 1.0);
        assert_eq!(centimeters.per_meter, 100.0);

        let inches = UnitScale::from_source(0.0254);
        assert_eq!(inches.unit_scale_cm, 2.54);

        let meters = UnitScale::from_source(1.0);
        assert_eq!(meters.unit_scale_cm, 100.0);
        assert_eq!(meters.per_meter, 1.0);

        // An unrecognised unit is still the file's own unit and is written as
        // declared; only a missing one falls back to the meters the geometry
        // already is.
        assert_eq!(UnitScale::from_source(0.5).unit_scale_cm, 50.0);
        for missing in [0.0, -1.0, f32::NAN] {
            let fallback = UnitScale::from_source(missing);
            assert_eq!(fallback.unit_scale_cm, DEFAULT_UNIT_SCALE_CM);
            assert_eq!(fallback.per_meter, 1.0);
        }
    }

    #[test]
    fn time_mode_matches_standard_rates_and_leaves_the_rest_custom() {
        assert_eq!(time_mode_for(30.0), Some(6));
        assert_eq!(time_mode_for(24.0), Some(11));
        assert_eq!(time_mode_for(59.94), Some(17));
        assert_eq!(time_mode_for(31.5), None);
    }

    #[test]
    fn c_string_falls_back_for_empty_text() {
        assert_eq!(c_string("", "Mesh").to_bytes(), b"Mesh");
    }

    #[test]
    fn c_string_keeps_a_name_carrying_an_interior_nul() {
        assert_eq!(c_string("Bo\0dy", "Mesh").to_bytes(), b"Body");
    }

    #[cfg(has_ufbxw)]
    #[test]
    fn error_message_reads_the_bridge_text_and_explains_its_absence() {
        let mut buffer = [0; crate::export_ffi::ERROR_LENGTH];
        for (slot, &byte) in buffer.iter_mut().zip(b"could not write the file") {
            *slot = byte as c_char;
        }
        assert_eq!(error_message(&buffer), "could not write the file");
        assert_eq!(
            error_message(&[0; 8]),
            "the FBX writer failed without reporting a reason"
        );
    }
}
