//! Answers about files that several modules need: whether two paths name the same
//! one, whether anybody has written one since, and where the ones the viewer keeps
//! for itself live.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The directory of the viewer's own files: `<config dir>/<app name>` -
/// `%APPDATA%\3D Review` on Windows (the per-user *Roaming* profile) and
/// `~/Library/Application Support/3D Review` on macOS (`docs/ARCHITECTURE.md`,
/// Platform decisions D17). `None` where `dirs` has no answer, and then nothing
/// is remembered.
fn config_dir() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join(crate::APP_NAME))
}

/// The viewer's own file `name`, in [`config_dir`].
///
/// A test has none. Tests open models, change settings and close sessions
/// through the code the viewer runs, and none of that may reach the settings of
/// whoever runs them.
pub(crate) fn config_file(name: &str) -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(config_dir()?.join(name))
}

/// Write one of the viewer's own files, making its directory on the first
/// launch. Replaced rather than overwritten: a process killed mid-write would
/// otherwise leave half a file for the next launch to read. The error is for
/// the log, since losing a preference is not worth interrupting the user for.
pub(crate) fn write_config_file(path: &Path, contents: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    }
    review_optimize::write_bytes_replacing(path, contents)
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// Whether `a` and `b` name the same file.
///
/// Cheapest answer first. Equal paths are the same file. On Windows a path that
/// differs only in case is too — a file opened once from the dialog and once
/// from a command line typed in another case is one file, and the watcher
/// reports the name as the file system spells it, not as it was imported.
/// Failing both, the canonical forms decide (a relative path, a `..`, a
/// symlink); a path that no longer exists cannot be canonicalized, and is
/// judged by the first two tests alone.
pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    if cfg!(windows) && a.as_os_str().eq_ignore_ascii_case(b.as_os_str()) {
        return true;
    }
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// A file as it was at one moment: enough to tell whether it has been written
/// since.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileStamp {
    len: u64,
    modified: SystemTime,
}

impl FileStamp {
    /// `path` as it is now, or `None` where the disk will not say.
    pub(crate) fn of(path: &Path) -> Option<Self> {
        let metadata = path.metadata().ok()?;
        Some(Self {
            len: metadata.len(),
            modified: metadata.modified().ok()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`config_dir`] must stay the directory the hand-read `APPDATA`
    /// environment variable used to give (`docs/ARCHITECTURE.md`, Platform
    /// decisions D17). Getting this wrong would silently strand every existing
    /// user's window placement and settings, with no error and no way to notice
    /// but a window that stopped reopening where it was left.
    #[cfg(windows)]
    #[test]
    fn the_config_directory_is_still_appdata_on_windows() {
        let Some(appdata) = std::env::var_os("APPDATA") else {
            // No roaming profile in this environment; nothing to compare against.
            return;
        };
        assert_eq!(
            config_dir(),
            Some(PathBuf::from(appdata).join(crate::APP_NAME))
        );
    }

    /// The macOS twin: `~/Library/Application Support/3D Review` (D17). A `dirs`
    /// upgrade that moved it would strand a Mac user's settings exactly as
    /// silently.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_config_directory_is_application_support_on_macos() {
        let Some(home) = std::env::var_os("HOME") else {
            return;
        };
        assert_eq!(
            config_dir(),
            Some(
                PathBuf::from(home)
                    .join("Library/Application Support")
                    .join(crate::APP_NAME)
            )
        );
    }

    #[test]
    fn a_path_through_a_parent_directory_is_the_same_file() {
        let dir = std::env::temp_dir();
        let file = dir.join(format!("review-same-file-{}.txt", std::process::id()));
        std::fs::write(&file, b"x").expect("write the probe file");
        let name = file.file_name().expect("the probe has a name");
        let detour = dir
            .join("..")
            .join(dir.file_name().expect("temp dir has a name"))
            .join(name);

        let same = same_file(&file, &detour);
        let _ = std::fs::remove_file(&file);
        assert!(same);
    }

    #[test]
    fn two_files_that_do_not_exist_are_the_same_only_when_equal() {
        let a = Path::new("/no/such/a.fbx");
        assert!(same_file(a, a));
        assert!(!same_file(a, Path::new("/no/such/b.fbx")));
    }

    #[cfg(windows)]
    #[test]
    fn a_path_in_another_case_is_the_same_file_on_windows() {
        assert!(same_file(
            Path::new(r"C:\Models\Barrel.fbx"),
            Path::new(r"c:\models\barrel.FBX")
        ));
    }
}
