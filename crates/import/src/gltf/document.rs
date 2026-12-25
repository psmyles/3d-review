//! The file as a document: parsed, and checked far enough that the reader can
//! walk it.
//!
//! The `gltf` crate has a check of its own, but it refuses any file that *requires*
//! an extension the crate has no types for - a quantized mesh, which `accessor`
//! reads, or an unlit material, which changes nothing here - and names what is wrong
//! as a list of JSON paths. So the parse is the crate's, its structural check is run
//! from here (every index in range, which the crate's own accessors `unwrap`), and
//! which required extensions a file can be read under is decided here.

use gltf::json::validation::{Error, Validate};

use crate::ImportError;

/// Parse `bytes`, a GLB container or a `.gltf`'s JSON.
pub(super) fn parse(bytes: &[u8]) -> Result<gltf::Gltf, ImportError> {
    let parsed = gltf::Gltf::from_slice_without_validation(bytes)
        .map_err(|error| ImportError::LoadFailed(format!("glTF: {error}")))?;
    let json = parsed.document.as_json();
    // Before the structure: a compressed mesh's accessors have no data behind
    // them, which would read as a broken file rather than as a compressed one.
    for extension in &json.extensions_required {
        if is_mesh_compression(extension) {
            return Err(ImportError::GltfCompressed(extension.clone()));
        }
        if !reads(extension) {
            return Err(ImportError::GltfExtension(extension.clone()));
        }
    }
    let mut first = None;
    let mut broken = 0usize;
    json.validate(json, gltf::json::Path::new, &mut |path, error| {
        // The crate's word on required extensions; the loop above has had ours.
        if error != Error::Unsupported {
            broken += 1;
            first.get_or_insert_with(|| format!("{}: {error}", path()));
        }
    });
    match first {
        None => Ok(parsed),
        Some(first) => Err(ImportError::LoadFailed(if broken == 1 {
            format!("glTF: {first}")
        } else {
            format!("glTF: {first}, and {} more like it", broken - 1)
        })),
    }
}

/// The extensions that pack a mesh's data, which nothing here unpacks.
fn is_mesh_compression(extension: &str) -> bool {
    matches!(
        extension,
        "KHR_draco_mesh_compression" | "EXT_meshopt_compression" | "KHR_meshopt_compression"
    )
}

/// Whether a file that requires `extension` still reads right without it: it
/// changes nothing about the shape, or the reader handles it. Anything not named
/// here might be about the shape, so a file that requires it is refused rather
/// than shown wrong.
fn reads(extension: &str) -> bool {
    // How a surface looks: its textures and finish, which the viewer does not take
    // from a glTF file yet and says so.
    extension.starts_with("KHR_materials_")
        || matches!(
            extension,
            "KHR_texture_transform"
                | "KHR_texture_basisu"
                | "EXT_texture_webp"
                | "EXT_texture_avif"
                | "MSFT_texture_dds"
                // Smaller number types, read as the file declares them.
                | "KHR_mesh_quantization"
                // Copies of a mesh, reported as left out.
                | "EXT_mesh_gpu_instancing"
                // Listed in the Outliner, and lighting nothing, as an FBX's are.
                | "KHR_lights_punctual"
                | "EXT_lights_image_based"
                // Notes about the file.
                | "KHR_xmp"
                | "KHR_xmp_json_ld"
        )
}
