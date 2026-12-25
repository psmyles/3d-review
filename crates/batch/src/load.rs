//! Loading one model, as the viewer does.
//!
//! The same import funnel (invariant 7) and the same two steps after it: the
//! GPU-vertex count the stats card and the Opt baseline read, and the
//! source-property capture the export and the audit read. A capture that cannot
//! be marshaled costs the model nothing - it loads, the run goes on, and the
//! warning says what will not carry over - exactly as it is in the viewer.

use std::path::Path;

use review_import::{Import, ImportProgress, ImportStage, ImportWarning};
use review_labels::import::explain_import_error;
use review_model::{ModelData, SourceExtras};

use crate::notices::import_warnings;

pub struct Loaded {
    pub model: ModelData,
    pub extras: Option<SourceExtras>,
    /// Things worth saying that did not stop the load.
    pub warnings: Vec<String>,
    /// What it holds that a picture of it will lack, which is only worth saying to
    /// someone who has one drawn.
    pub not_drawn: Vec<String>,
}

/// Load `path`, reporting how far through reading the file it is (`0.0..=1.0`),
/// or say why it did not load.
pub fn load(path: &Path, progress: &dyn Fn(f32)) -> Result<Loaded, String> {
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
    let (not_drawn, warnings): (Vec<_>, Vec<_>) = warnings
        .into_iter()
        .partition(|warning| matches!(warning, ImportWarning::GltfTextures { .. }));
    Ok(Loaded {
        model,
        extras,
        warnings: import_warnings(&warnings),
        not_drawn: import_warnings(&not_drawn),
    })
}
