//! What was in use when the viewer closed, kept so that the next launch starts
//! with it: the audit profile and the Opt stack.
//!
//! Each is a file of its own in the config dir, holding the whole document rather
//! than the name of one: a profile edited in the Inspector, or a stack built over
//! an afternoon, is there again without anybody having saved it. It is written
//! whenever an edit has settled (not on every frame of a drag) and on exit, so a
//! crash costs nothing either.

use std::fmt::Display;
use std::path::PathBuf;

use crate::paths::{config_file, write_config_file};

/// One such document's file, and what of the document is in it.
///
/// The default keeps nothing. It is what a test has, and a gate run, whose two
/// builds have to do the same work whatever was used last on this machine.
#[derive(Debug, Default)]
pub(crate) struct LastUsed {
    path: Option<PathBuf>,
    /// The revision of the document the file holds, or `None` when it is behind
    /// whatever the revision is.
    revision: Option<u64>,
}

impl LastUsed {
    /// The document kept in the viewer's own file `name`, of which the session
    /// starts with `revision` until the file says otherwise.
    pub(crate) fn new(name: &str, revision: u64) -> Self {
        Self {
            path: config_file(name),
            revision: Some(revision),
        }
    }

    /// What the last session left, or `None` when there is nothing: the first
    /// launch, or a file the system will not hand over. That one is left alone
    /// until the document is edited, since what is in it may be fine.
    pub(crate) fn read(&self) -> Option<String> {
        let path = self.path.as_ref()?;
        match std::fs::read_to_string(path) {
            Ok(text) => Some(text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                log::warn!("could not read {}: {error}", path.display());
                None
            }
        }
    }

    /// The file holds the document as of `revision`: it was just read from there.
    pub(crate) fn holds(&mut self, revision: u64) {
        self.revision = Some(revision);
    }

    /// The file is behind, though no revision says so: nothing this build can use
    /// is in it, or the change is one no revision counts. The next [`Self::keep`]
    /// writes it.
    pub(crate) fn outdated(&mut self) {
        self.revision = None;
    }

    /// Write the document, unless the file holds this `revision` of it already.
    pub(crate) fn keep<E: Display>(
        &mut self,
        revision: u64,
        text: impl FnOnce() -> Result<String, E>,
    ) {
        let Some(path) = &self.path else {
            return;
        };
        if self.revision == Some(revision) {
            return;
        }
        // Whether or not it can be written: a disk that is full would otherwise be
        // tried again on every frame.
        self.revision = Some(revision);
        let written = text()
            .map_err(|error| error.to_string())
            .and_then(|text| write_config_file(path, &text));
        if let Err(error) = written {
            log::warn!("not kept for the next launch: {error}");
        }
    }

    /// One that keeps its document at `path`.
    #[cfg(test)]
    pub(crate) fn at(path: PathBuf, revision: u64) -> Self {
        Self {
            path: Some(path),
            revision: Some(revision),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use super::*;
    use crate::test_scene::TestScene;

    fn text(text: &str) -> Result<String, Infallible> {
        Ok(text.to_owned())
    }

    /// Only an edit is written, once, and the next launch reads it back. The first
    /// one makes the folder.
    #[test]
    fn an_edit_is_kept_for_the_next_launch() {
        let scene = TestScene::new("last_used_edit");
        let path = scene.file("config").join("document.json");
        let mut kept = LastUsed::at(path.clone(), 0);
        assert_eq!(kept.read(), None);
        kept.keep(0, || text("untouched"));
        assert!(!path.exists(), "nothing was edited");

        kept.keep(1, || text("edited"));
        assert_eq!(LastUsed::at(path, 0).read().as_deref(), Some("edited"));
        kept.keep(1, || -> Result<String, Infallible> {
            panic!("written once, not on every frame")
        });
    }

    /// A file that could not be read is not taken for an empty one: it stays as it
    /// is until there is something newer to put in it. One that was read and is of
    /// no use is replaced, so that it is complained about once.
    #[test]
    fn a_file_that_could_not_be_read_is_left_alone() {
        let scene = TestScene::new("last_used_unreadable");
        let path = scene.file("document.json");
        let locked = [0xFF, 0xFE];
        std::fs::write(&path, locked).expect("written");
        let mut kept = LastUsed::at(path.clone(), 0);
        assert_eq!(kept.read(), None);
        kept.keep(0, || text("the default"));
        assert_eq!(std::fs::read(&path).expect("still there"), locked);

        kept.outdated();
        kept.keep(0, || text("the default"));
        assert_eq!(kept.read().as_deref(), Some("the default"));
    }
}
