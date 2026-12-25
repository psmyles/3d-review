//! The file a stack or a profile was last saved to or loaded from.
//!
//! `review3d-cli` runs a saved preset or profile by its file, so the button that
//! copies a command for it has to know whether a file holds what is on screen.

use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A document's file, and the document as that file has it.
///
/// Compared by what is in it rather than by a revision: an edit that is undone
/// leaves the document as it was saved, though its revision has moved on.
#[derive(Debug, Clone)]
pub struct SavedFile<T> {
    path: PathBuf,
    contents: Arc<T>,
}

impl<T: PartialEq> SavedFile<T> {
    pub fn new(path: PathBuf, contents: Arc<T>) -> Self {
        Self { path, contents }
    }

    /// The file, if it holds `document` as it stands.
    pub fn holding(&self, document: &Arc<T>) -> Option<&Path> {
        (Arc::ptr_eq(&self.contents, document) || self.contents == *document)
            .then_some(self.path.as_path())
    }
}
