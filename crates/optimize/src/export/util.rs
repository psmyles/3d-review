//! Leaf helpers shared across the builders.

use std::ffi::CString;

use glam::Mat4;
use review_model::{GltfNode, ModelData};

/// What the glTF `source` was read from said of node `index`; `None` for any
/// other source.
pub(crate) fn gltf_node(source: &ModelData, index: Option<usize>) -> Option<&GltfNode> {
    source.gltf.as_deref()?.nodes.get(index?)
}

/// A C string from `text`, falling back to `fallback` when the text is empty or
/// contains an interior NUL (which a name read from a file legitimately might).
pub(crate) fn c_string(text: &str, fallback: &str) -> CString {
    if text.is_empty() {
        return CString::new(fallback).unwrap_or_default();
    }
    CString::new(text.replace('\0', ""))
        .unwrap_or_else(|_| CString::new(fallback).unwrap_or_default())
}

/// The version a written file says made it: this build's, or
/// `REVIEW_WRITTEN_VERSION` when that is set and not empty. Only the glb's
/// `generator` and the FBX's application version carry it. The variable lets
/// output from two versions be compared byte for byte: `review-cli`'s
/// `tests/determinism.rs` pins it, so a version bump changes none of the
/// hashes it checks (D27).
pub(crate) fn written_version() -> String {
    std::env::var("REVIEW_WRITTEN_VERSION")
        .ok()
        .filter(|version| !version.is_empty())
        .unwrap_or_else(|| env!("REVIEW_VERSION").to_owned())
}

/// A C string from `text`, empty when it is empty.
pub(crate) fn c_string_or_empty(text: &str) -> CString {
    CString::new(text.replace('\0', "")).unwrap_or_default()
}

/// A world matrix in meters, expressed in the file's unit: ufbx reads the
/// file's `TransformLink` / pose matrices and pre-multiplies its root scale,
/// so writing them back means scaling the whole 3×4 affine part by the units
/// per meter.
pub(crate) fn world_matrix_in_file_units(matrix: Mat4, per_meter: f32) -> [f64; 16] {
    let mut out = matrix.as_dmat4().to_cols_array();
    for column in 0..4 {
        for row in 0..3 {
            out[column * 4 + row] *= f64::from(per_meter);
        }
    }
    out
}
