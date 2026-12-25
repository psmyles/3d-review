//! Catalog text for what opening a file has to say: why it did not open, and what
//! it opened without.
//!
//! As with the optimizer's errors (`opt.rs`), a parser's diagnostic keeps its own
//! words; the errors with a message here are the ones that describe a situation
//! the reader can do something about.

use review_import::{GltfPart, ImportError, ImportWarning};
use review_localization::tr;

use crate::keys::labels_import as k;

/// What to say when a file did not open.
pub fn explain_import_error(error: &ImportError) -> String {
    match error {
        ImportError::UnsupportedExtension(extension) if extension.is_empty() => {
            tr(k::ERROR_NO_EXTENSION).into_owned()
        }
        ImportError::UnsupportedExtension(extension) => {
            k::error_unsupported_extension(extension.clone())
        }
        ImportError::LfsPointer => tr(k::ERROR_LFS_POINTER).into_owned(),
        ImportError::GltfCompressed(extension) => k::error_gltf_compressed(extension.clone()),
        ImportError::GltfExtension(extension) => k::error_gltf_extension(extension.clone()),
        ImportError::GltfSeparateFile { file, reason } => k::ErrorGltfSeparateFile {
            file: file.clone(),
            reason: reason.clone(),
        }
        .text(),
        ImportError::Empty => tr(k::ERROR_EMPTY).into_owned(),
        // The parser's own words, without the sentence `Display` puts before them:
        // every message this goes into has already said the file did not load.
        ImportError::LoadFailed(reason) | ImportError::SourceProperties(reason) => reason.clone(),
        ImportError::Cancelled => error.to_string(),
    }
}

/// What to say about a part of a file it opened without.
pub fn explain_import_warning(warning: &ImportWarning) -> String {
    let count = |value: usize| value as f64;
    match warning {
        ImportWarning::InvalidPositions { vertices } => {
            k::warning_invalid_positions(count(*vertices))
        }
        ImportWarning::ClipKeys { clip, keys } => k::WarningClipKeys {
            clip,
            keys: count(*keys),
        }
        .text(),
        ImportWarning::ClipRange { clip } => k::warning_clip_range(clip.clone()),
        ImportWarning::BlendShape { shape } => k::warning_blend_shape(shape.clone()),
        ImportWarning::BlendWeight { channel } => k::warning_blend_weight(channel.clone()),
        ImportWarning::InBetweens { channel, targets } => k::WarningInBetweens {
            channel,
            targets: count(*targets),
        }
        .text(),
        ImportWarning::BindMatrix { bone } => k::warning_bind_matrix(bone.clone()),
        ImportWarning::MeshLayers { layers } => k::warning_mesh_layers(count(*layers)),
        ImportWarning::SourceProperties { reason } => k::warning_source_properties(reason.clone()),
        ImportWarning::GltfParts { parts } => {
            let parts: Vec<String> = parts.iter().map(gltf_part).collect();
            k::warning_gltf_parts(parts.join(", "))
        }
        ImportWarning::GltfTextures { images } => k::warning_gltf_textures(count(*images)),
        ImportWarning::GltfPrimitive { mesh, reason } => {
            k::WarningGltfPrimitive { mesh, reason }.text()
        }
        ImportWarning::GltfNotTriangles { mesh } => k::warning_gltf_not_triangles(mesh.clone()),
        ImportWarning::GltfTriangles { mesh, triangles } => k::WarningGltfTriangles {
            mesh,
            triangles: count(*triangles),
        }
        .text(),
        ImportWarning::GltfAttribute { attribute } => k::warning_gltf_attribute(attribute.clone()),
        ImportWarning::GltfSharedNode { node } => k::warning_gltf_shared_node(node.clone()),
        ImportWarning::GltfOtherScenes { nodes } => k::warning_gltf_other_scenes(count(*nodes)),
        ImportWarning::GltfImage { image } => k::warning_gltf_image(count(*image)),
    }
}

/// One part of a glTF file, as a word or two in a list.
fn gltf_part(part: &GltfPart) -> String {
    match part {
        GltfPart::Animations { count } => k::part_animations(*count as f64),
        GltfPart::Skins => tr(k::PART_SKINS).into_owned(),
        GltfPart::MorphTargets => tr(k::PART_MORPH_TARGETS).into_owned(),
        GltfPart::ColorSets => tr(k::PART_COLOR_SETS).into_owned(),
        GltfPart::Instances => tr(k::PART_INSTANCES).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_is_said_once_and_a_situation_in_plain_words() {
        let parser = ImportError::LoadFailed("glTF: nodes[0].mesh: Index out of bounds".to_owned());
        assert_eq!(
            explain_import_error(&parser),
            "glTF: nodes[0].mesh: Index out of bounds"
        );
        // Launcher's add-on looks for these words to say what to do about it.
        assert!(explain_import_error(&ImportError::LfsPointer).contains("Git LFS pointer"));
        assert_eq!(
            explain_import_error(&ImportError::UnsupportedExtension("obj".to_owned())),
            "3D Review opens .fbx, .gltf and .glb files, not .obj files."
        );
        assert!(
            explain_import_error(&ImportError::UnsupportedExtension(String::new()))
                .contains("no extension")
        );
    }

    #[test]
    fn a_warnings_values_are_in_their_places() {
        assert_eq!(
            explain_import_warning(&ImportWarning::ClipKeys {
                clip: "Walk".to_owned(),
                keys: 2,
            }),
            "2 keys of the animation 'Walk' are not numbers and were left out."
        );
        assert_eq!(
            explain_import_warning(&ImportWarning::GltfPrimitive {
                mesh: "Hull".to_owned(),
                reason: "accessor 3 claims 9 elements".to_owned(),
            }),
            "Part of the mesh 'Hull' could not be read and was left out: accessor 3 claims 9 \
             elements"
        );
        assert_eq!(
            explain_import_warning(&ImportWarning::GltfParts {
                parts: vec![
                    GltfPart::Animations { count: 1 },
                    GltfPart::Skins,
                    GltfPart::Instances,
                ],
            }),
            "3D Review doesn't read everything in a glTF file yet. Left out here: one animation, \
             skin weights, instanced copies."
        );
    }
}
