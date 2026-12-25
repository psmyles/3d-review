//! The end of every import, whichever reader filled the model in (invariant 7):
//! the one guard on what it built, and the few measurements a drawable model
//! needs.

use std::collections::HashSet;

use review_model::{AnimContext, ModelData, anim};

use crate::repair::repair_deform;
use crate::{ImportError, ImportWarning};

/// Check `model` and make it drawable: bounds, a tangent basis wherever the file
/// had none, and the draw count.
///
/// A value the *file* got wrong - a key, a blend-shape offset, a bind matrix
/// that is not a number - costs that piece, not the model: it is taken out here,
/// on its own, and said so. A table that does not fit the others is a reader's
/// bug, and refuses the load.
///
/// Neither a clip's motion envelope nor `stats.gpu_vertex_count` is measured
/// here. Nothing the first frame draws needs them, and on a large scene each
/// costs more than everything below; the caller makes them once the model is up.
pub(crate) fn finish(model: &mut ModelData) -> Result<Vec<ImportWarning>, ImportError> {
    let mut warnings = repair_deform(model);
    model.validate().map_err(ImportError::LoadFailed)?;
    if model.is_empty() {
        return Err(ImportError::Empty);
    }
    let vertices = invalid_positions(model);
    if vertices > 0 {
        warnings.push(ImportWarning::InvalidPositions { vertices });
    }

    // Bounds describe what is on screen. A skinned or morphed model rests in
    // the file's default pose, which the GPU skins into, so its bounds are
    // measured through the same deformation rather than from the bind-pose buffer.
    if model.needs_deform() {
        let _z = crate::prof::zone!("Rest Bounds");
        let ctx = AnimContext::new(model);
        model.bounds = anim::rest_bounds(model, &ctx);
    } else {
        model.recompute_bounds();
    }
    // A file may carry UVs and no tangents (common for Maya exports), and the
    // reader then leaves a zero tangent per vertex. Per vertex, not per file: a
    // scene whose meshes disagree keeps every authored tangent and gains one for
    // the meshes that had none.
    if model.has_degenerate_tangents() {
        model.generate_missing_tangents();
    }
    // The renderer draws once per distinct material slot, so Draws is that count
    // rather than the number of materials the file lists.
    model.stats.draw_count = model.material_draw_count();
    Ok(warnings)
}

/// How many source vertices have a position that is not a number, or is infinite.
fn invalid_positions(model: &ModelData) -> usize {
    let broken: HashSet<u32> = model
        .vertices
        .iter()
        .enumerate()
        .filter(|(_, vertex)| !vertex.position.is_finite())
        .map(|(corner, _)| {
            model
                .corner_to_logical
                .get(corner)
                .copied()
                .unwrap_or(corner as u32)
        })
        .collect();
    broken.len()
}
