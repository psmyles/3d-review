//! Which model of a run writes which file, and what happens to one that is
//! already there.
//!
//! Settled for every model before it is loaded, so a model whose files are
//! already there costs nothing to skip and a batch can never write one model
//! over another - or over a model it is reading, but for a model replacing
//! itself under `--replace-models`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::inputs::{Model, identity};
use crate::keys::batch as k;
use crate::report::Status;

/// `--if-exists`: what to do about a file a run would write that is already
/// there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IfExists {
    Fail,
    Skip,
    Replace,
}

/// The files the models of one run write.
pub struct Claims {
    if_exists: IfExists,
    /// `--replace-models`: a model's results may be written over the model
    /// itself.
    replace_models: bool,
    /// Every model being read, by [`identity`]: none of them may be written
    /// over, but by its own results under `--replace-models`.
    sources: HashSet<PathBuf>,
    /// Every file a model of this run is to write, by [`identity`], with that
    /// model.
    claimed: HashMap<PathBuf, String>,
}

impl Claims {
    pub fn new<'a>(
        models: impl IntoIterator<Item = &'a Model>,
        if_exists: IfExists,
        replace_models: bool,
    ) -> Self {
        Self {
            if_exists,
            replace_models,
            sources: models
                .into_iter()
                .map(|model| identity(&model.path))
                .collect(),
            claimed: HashMap::new(),
        }
    }

    /// Claim `files` for `model`, or say why it cannot have them: one is a
    /// model of this run, another model of this run is to write one, or one is
    /// already there and `--if-exists` does not say to replace it.
    ///
    /// `--replace-models` lets one of them be `model` itself, whatever
    /// `--if-exists` says: the model is loaded in full before anything is
    /// written, and the export puts a file in place only once it is all on
    /// disk. Another model of the run is still refused - it may not have been
    /// read yet.
    ///
    /// The first two are asked of each file's identity, not its spelling: the
    /// output's extension is lower case whatever the source's, `Rock.FBX` and
    /// `Rock.fbx` are one file on Windows and macOS, and a folder `--out`
    /// creates part-way through the run must not make a later model's file look
    /// different from an earlier one's. Both are asked before the third, so a
    /// file another model of this run has just written is reported as that,
    /// never as one `--if-exists replace` would let it overwrite.
    pub fn claim(&mut self, model: &Model, files: &[PathBuf]) -> Result<(), (Status, String)> {
        let resolved: Vec<PathBuf> = files.iter().map(|file| identity(file)).collect();
        let itself = identity(&model.path);
        let replaces_itself = |resolved: &PathBuf| self.replace_models && *resolved == itself;
        for (file, resolved) in files.iter().zip(&resolved) {
            let shown = file.display().to_string();
            if *resolved == itself && !replaces_itself(resolved) {
                return Err((Status::Failed, k::is_this_model(shown)));
            }
            if *resolved != itself && self.sources.contains(resolved) {
                return Err((Status::Failed, k::is_a_model(shown)));
            }
            if let Some(other) = self.claimed.get(resolved)
                && *other != model.label()
            {
                return Err((
                    Status::Failed,
                    k::WrittenTwice {
                        file: shown,
                        other: other.clone(),
                    }
                    .text(),
                ));
            }
        }
        let existing = files
            .iter()
            .zip(&resolved)
            .find(|(file, resolved)| !replaces_itself(resolved) && file.exists());
        for resolved in &resolved {
            self.claimed.insert(resolved.clone(), model.label());
        }
        let Some((existing, _)) = existing else {
            return Ok(());
        };
        let shown = existing.display().to_string();
        match self.if_exists {
            IfExists::Replace => Ok(()),
            IfExists::Skip => Err((Status::Skipped, k::skipped(shown))),
            IfExists::Fail => Err((Status::Failed, k::exists(shown))),
        }
    }
}
