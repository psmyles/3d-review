//! A fault in a reader costs the file it was reading, and nothing else.
//!
//! A model file comes from anywhere, and reading one runs a lot of code, some of
//! it a library's: a value nobody thought of can still make it panic. That must
//! not end a batch with models left to check, or the viewer with work in it, so a
//! panic while a file is read is caught here and becomes the reason that one file
//! did not load.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::ImportError;

thread_local! {
    static READING: Cell<bool> = const { Cell::new(false) };
}

/// Whether the calling thread is reading a model file, and so a panic on it is
/// caught here: for the viewer's panic hook, which ends the process on a panic
/// nobody is waiting for.
pub fn in_import() -> bool {
    READING.get()
}

/// Run `read`, with a panic in it as an error.
///
/// Unwind safety: everything `read` was building dies with it, and what it
/// borrows from the caller is the file's bytes and a progress sink.
pub(crate) fn guarded<T>(read: impl FnOnce() -> Result<T, ImportError>) -> Result<T, ImportError> {
    let outer = READING.replace(true);
    let result = catch_unwind(AssertUnwindSafe(read));
    READING.set(outer);
    result.unwrap_or_else(|payload| {
        let fault = payload
            .downcast_ref::<&str>()
            .map(|text| (*text).to_owned())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_default();
        Err(ImportError::LoadFailed(format!(
            "the reader stopped on a fault of its own: {fault}"
        )))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_becomes_the_reason_the_file_did_not_load() {
        assert!(!in_import());
        let broken: Result<(), _> = guarded(|| {
            assert!(in_import(), "the hook must be told while the file is read");
            panic!("index 7 of 3")
        });
        assert!(
            matches!(&broken, Err(ImportError::LoadFailed(reason)) if reason.ends_with("index 7 of 3")),
            "{broken:?}"
        );
        assert!(!in_import(), "and not after");
        assert!(matches!(guarded(|| Ok(3)), Ok(3)));
    }
}
