//! Loading one model, as the viewer does.
//!
//! The same import funnel (invariant 7) and the same two steps after it: the
//! GPU-vertex count the stats card and the Opt baseline read, and the
//! source-property capture the export and the audit read. A capture that cannot
//! be marshaled costs the model nothing - it loads, the run goes on, and the
//! warning says what will not carry over - exactly as it is in the viewer.

use std::path::Path;

use review_import::{Import, ImportProgress, ImportStage, ImportWarning};
use review_labels::import::{explain_import_error, explain_import_warning};
use review_model::{ModelData, SourceExtras};

pub(crate) struct Loaded {
    pub(crate) model: ModelData,
    pub(crate) extras: Option<SourceExtras>,
    /// Things worth saying that did not stop the load.
    pub(crate) warnings: Vec<String>,
}

/// Load `path`, reporting how far through reading the file it is (`0.0..=1.0`),
/// or say why it did not load.
pub(crate) fn load(path: &Path, progress: &dyn Fn(f32)) -> Result<Loaded, String> {
    let report = |update: ImportProgress| {
        if matches!(update.stage, ImportStage::Reading)
            && let Some(fraction) = update.fraction()
        {
            progress(fraction);
        }
    };
    let Import {
        model,
        extras,
        warnings,
    } = review_import::load_model_staged(path, &report)
        .map_err(|error| explain_import_error(&error))?
        .finish();
    Ok(Loaded {
        model,
        extras,
        warnings: warnings
            .iter()
            // Nothing here draws a texture, and an optimized glTF keeps them.
            .filter(|warning| !matches!(warning, ImportWarning::GltfTextures { .. }))
            .map(explain_import_warning)
            .collect(),
    })
}
