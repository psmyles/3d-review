//! The models a run works on, from the files and folders it was given.
//!
//! A file is taken as given, whatever its extension (the import says so if it
//! is not a model). A folder stands for the models in it - every file with an
//! extension the import reads - in name order and, with `--recurse`, those in
//! its folders too, skipping any folder whose name starts with `.` and never
//! following a symlinked folder, which is what keeps a link cycle from walking
//! forever. A model reached twice is worked on once.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use crate::Common;
use crate::console;
use crate::keys::batch as k;
use crate::report::{Entry, Report, Status};

/// One model to work on.
#[derive(Debug, Clone)]
pub struct Model {
    pub path: PathBuf,
    /// Where it sits under the argument that named it: its file name for a file
    /// given directly, `props/chair.fbx` for one found in a folder. What an
    /// output keeps of the input's place.
    pub relative: PathBuf,
}

impl Model {
    /// The model as a line or a report names it: the path it was reached by.
    pub fn label(&self) -> String {
        self.path.display().to_string()
    }
}

/// An argument that could not be used, and why - a failed entry in the run.
#[derive(Debug, Clone)]
pub struct Unusable {
    pub path: PathBuf,
    pub problem: String,
}

#[derive(Debug, Default)]
pub struct Inputs {
    pub models: Vec<Model>,
    pub unusable: Vec<Unusable>,
}

/// The models a run works on, every argument it cannot use already said and
/// recorded as a failed entry. Empty when there is nothing to do, in which case
/// a run that found nothing at all has said so - and, unless the models came
/// from a `--files-from` list, recorded it as the run's problem: models and
/// folders given on the line that hold none are a mistake, while a list naming
/// none is a commit or an import with no models in it.
pub fn gather(common: &Common, report: &mut Report) -> Vec<Model> {
    let mut arguments: Vec<Argument> = common
        .inputs
        .iter()
        .map(|path| Argument {
            path: path.clone(),
            listed: false,
        })
        .collect();
    if let Some(list) = &common.files_from {
        match read_list(list) {
            Ok(listed) => arguments.extend(
                listed
                    .into_iter()
                    .map(|path| Argument { path, listed: true }),
            ),
            Err(problem) => {
                console::warn(&problem);
                report.problem(problem);
                return Vec::new();
            }
        }
    }
    let inputs = collect_arguments(&arguments, common.recurse);
    report.expect(inputs.models.len() + inputs.unusable.len());
    for unusable in &inputs.unusable {
        console::warn(&unusable.problem);
        let entry = Entry::new(&unusable.path.display().to_string());
        report.add(Status::Failed, entry, Some(unusable.problem.clone()));
    }
    if inputs.models.is_empty() && inputs.unusable.is_empty() {
        let message = review_localization::tr(k::NO_MODELS).into_owned();
        if common.files_from.is_some() {
            console::say(&message);
        } else {
            console::warn(&message);
            report.problem(message);
        }
    }
    inputs.models
}

/// A model or folder to work on, and whether a `--files-from` list named it.
struct Argument {
    path: PathBuf,
    listed: bool,
}

/// The paths a `--files-from` list names: one per line, blank lines skipped,
/// each relative to the current folder as one on the command line is. Read as
/// UTF-8 - or as UTF-16 when it starts with that byte-order mark, which is what
/// Windows PowerShell 5's `Out-File` writes.
fn read_list(list: &Path) -> Result<Vec<PathBuf>, String> {
    let bytes = std::fs::read(list).map_err(|error| {
        k::FilesFromUnreadable {
            file: list.display().to_string(),
            reason: error.to_string(),
        }
        .text()
    })?;
    Ok(decode(&bytes)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        .collect())
}

/// A list file's text: UTF-8, or UTF-16 when it starts with that byte-order mark
/// (what Windows PowerShell 5's `Out-File` writes). A `--jobs` list is read the
/// same way.
pub fn decode(bytes: &[u8]) -> String {
    match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        all => String::from_utf8_lossy(all).into_owned(),
    }
}

/// The one model `path` names, vetted as an argument on the command line is, or
/// why it cannot be used. `None` for a folder that does not come to one model.
pub fn single(path: &Path) -> Result<Option<Model>, String> {
    let argument = Argument {
        path: path.to_path_buf(),
        listed: false,
    };
    let mut inputs = collect_arguments(&[argument], false);
    if let Some(unusable) = inputs.unusable.pop() {
        return Err(unusable.problem);
    }
    Ok((inputs.models.len() == 1).then(|| inputs.models.remove(0)))
}

fn utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> String {
    let (pairs, _odd_byte) = bytes.as_chunks::<2>();
    let units: Vec<u16> = pairs.iter().map(|&pair| unit(pair)).collect();
    String::from_utf16_lossy(&units)
}

/// The models `arguments` given on the command line stand for.
#[cfg(test)]
fn collect(arguments: &[PathBuf], recurse: bool) -> Inputs {
    let arguments: Vec<Argument> = arguments
        .iter()
        .map(|path| Argument {
            path: path.clone(),
            listed: false,
        })
        .collect();
    collect_arguments(&arguments, recurse)
}

fn collect_arguments(arguments: &[Argument], recurse: bool) -> Inputs {
    let mut inputs = Inputs::default();
    for Argument {
        path: argument,
        listed,
    } in arguments
    {
        match std::fs::metadata(argument) {
            Ok(meta) if meta.is_dir() => walk(argument, Path::new(""), recurse, &mut inputs),
            // A list is often every file an import or a commit touched, so a
            // file in it is taken only if it is a model, as one in a folder is.
            Ok(_) if *listed && !is_model(argument) => {}
            Err(_) if *listed && !is_model(argument) => {}
            Ok(_) => inputs.models.push(Model {
                path: argument.clone(),
                relative: argument
                    .file_name()
                    .map_or_else(|| argument.clone(), PathBuf::from),
            }),
            Err(_) => inputs.unusable.push(Unusable {
                path: argument.clone(),
                problem: k::not_there(argument.display().to_string()),
            }),
        }
    }
    let mut seen = HashSet::new();
    inputs
        .models
        .retain(|model| seen.insert(identity(&model.path)));
    inputs
}

/// The models in `folder` (`relative` below the argument), depth first, in name
/// order.
fn walk(folder: &Path, relative: &Path, recurse: bool, inputs: &mut Inputs) {
    let mut entries: Vec<_> = match std::fs::read_dir(folder) {
        Ok(entries) => entries.filter_map(Result::ok).collect(),
        Err(error) => {
            inputs.unusable.push(Unusable {
                path: folder.to_path_buf(),
                problem: k::FolderUnreadable {
                    folder: folder.display().to_string(),
                    reason: error.to_string(),
                }
                .text(),
            });
            return;
        }
    };
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        // `file_type` does not follow symlinks: a symlinked folder is never
        // entered, while a symlinked file is still a file below.
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name();
        if kind.is_dir() {
            if recurse && !name.to_string_lossy().starts_with('.') {
                walk(&path, &relative.join(&name), recurse, inputs);
            }
        } else if is_model(&path) && path.is_file() {
            inputs.models.push(Model {
                relative: relative.join(&name),
                path,
            });
        }
    }
}

/// Whether `path` names a model `review-import` reads: FBX, glTF or glb.
pub fn is_model(path: &Path) -> bool {
    has_extension(path, review_import::is_supported_extension)
}

/// Whether `path` names a glTF, in its text form or the binary one.
pub fn is_gltf(path: &Path) -> bool {
    has_extension(path, review_import::is_gltf_extension)
}

fn has_extension(path: &Path, wanted: fn(&str) -> bool) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(wanted)
}

/// The one spelling of `path` two spellings of a file are told apart by -
/// whether the file is there yet or not.
///
/// Absolute, with the longest part of it that exists resolved by the file
/// system (every link and `..`, and on Windows the case each name has on disk)
/// and the rest appended as given. That makes a file's identity the same before
/// and after its folder is created, which is what lets a run compare a file it
/// has yet to write with one an earlier model just wrote. Where the file system
/// ignores case (Windows and macOS) the result is also folded to one case, so
/// `Rock.fbx` is `Rock.FBX` even where neither exists to ask.
pub fn identity(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let components: Vec<Component<'_>> = absolute.components().collect();
    let resolved = (0..=components.len()).rev().find_map(|split| {
        let existing: PathBuf = components[..split].iter().collect();
        let mut resolved = std::fs::canonicalize(existing).ok()?;
        for component in &components[split..] {
            match component {
                Component::ParentDir => {
                    resolved.pop();
                }
                Component::CurDir => {}
                other => resolved.push(other),
            }
        }
        Some(resolved)
    });
    fold_case(resolved.unwrap_or(absolute))
}

/// `path` in the one case a case-insensitive file system cannot tell from any
/// other. The price on a case-sensitive volume there (rare on both) is that two
/// names differing only in case are taken for one file, so a run refuses to
/// write the second rather than risk writing over the first.
#[cfg(any(windows, target_os = "macos"))]
pub fn fold_case(path: PathBuf) -> PathBuf {
    PathBuf::from(path.to_string_lossy().to_lowercase())
}

/// `path` as it is: here, two names that differ only in case are two files.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn fold_case(path: PathBuf) -> PathBuf {
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_gives_its_models_in_name_order_and_recursing_keeps_their_place() {
        let root = std::env::temp_dir().join(format!("review-batch-inputs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for file in [
            "b.fbx",
            "a.FBX",
            "notes.txt",
            "props/chair.fbx",
            ".hidden/skip.fbx",
        ] {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().expect("has a folder")).expect("folder");
            std::fs::write(&path, b"").expect("file");
        }

        let flat = collect(std::slice::from_ref(&root), false);
        let names: Vec<_> = flat.models.iter().map(|m| m.relative.clone()).collect();
        assert_eq!(names, [PathBuf::from("a.FBX"), PathBuf::from("b.fbx")]);

        let deep = collect(&[root.clone(), root.join("b.fbx")], true);
        let names: Vec<_> = deep.models.iter().map(|m| m.relative.clone()).collect();
        assert_eq!(
            names,
            [
                PathBuf::from("a.FBX"),
                PathBuf::from("b.fbx"),
                Path::new("props").join("chair.fbx"),
            ],
            "the second spelling of b.fbx is dropped, the dot-folder skipped"
        );

        let missing = collect(&[root.join("nope.fbx")], false);
        assert!(missing.models.is_empty());
        assert_eq!(missing.unusable.len(), 1);

        let _ = std::fs::remove_dir_all(&root);
    }

    /// A run compares a file it has yet to write with one an earlier model
    /// wrote, so a file's identity cannot change when its folder is created -
    /// it used to go from a relative key to a resolved one, and the second
    /// model of two writing `build/body.fbx` wrote over the first.
    #[test]
    fn a_files_identity_does_not_change_when_its_folder_appears() {
        let root =
            std::env::temp_dir().join(format!("review-batch-identity-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("root");
        let file = root.join("build").join("props").join("body.fbx");
        let before = identity(&file);
        assert!(before.is_absolute(), "{}", before.display());
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("folders");
        assert_eq!(identity(&file), before, "the folders now exist");
        std::fs::write(&file, b"").expect("file");
        assert_eq!(identity(&file), before, "the file now exists");
        // Another spelling of the same place is the same file.
        let dotted = root.join("build").join(".").join("props").join("body.fbx");
        assert_eq!(identity(&dotted), before);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// NTFS and APFS ignore case: `Rock.FBX` on disk is the file `Rock.fbx`
    /// writes to, and two outputs differing only in case are one file.
    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn names_differing_only_in_case_are_one_file_where_case_is_ignored() {
        let root =
            std::env::temp_dir().join(format!("review-batch-identity-case-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("root");
        let source = root.join("Rock.FBX");
        std::fs::write(&source, b"").expect("file");
        assert_eq!(identity(&root.join("Rock.fbx")), identity(&source));
        assert_eq!(identity(&root.join("rock.fbx")), identity(&source));
        // And where neither exists yet.
        assert_eq!(
            identity(&root.join("out").join("Body.fbx")),
            identity(&root.join("OUT").join("body.fbx"))
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
