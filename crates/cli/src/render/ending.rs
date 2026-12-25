//! What `render` takes behind a model's name: `[@<stack>][#<level>]`.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use review_batch::inputs::Ending;
use review_batch::render::{Level, Stack};
use review_batch::stack::{Lods, Target};

use crate::args::values::{error_limit, levels};
use crate::keys::cli as k;

pub(super) const ENDING: Ending = Ending {
    split,
    check: |ending| read(ending).map(|_| ()),
};

/// The stack that is a LOD chain, and how an error in one names it.
const LODS: &str = "@lods";

/// The shares of the triangles `@lods` makes levels of when it names none.
const USUAL_LODS: [f32; 3] = [0.5, 0.25, 0.125];

/// The file and what is behind it, or `None` when that is nothing.
///
/// The file is everything up to the last `.fbx`, `.glb` or `.gltf` (in any case) that
/// `@` or `#` follows, so `exports.fbx_old/hero.fbx` and `hero.fbx.v2.fbx` are files,
/// and a `#` or `@` in a folder's name is not mistaken for an ending. Nor is one in the
/// name of something that is there.
fn split(argument: &Path) -> Option<(PathBuf, String)> {
    let text = argument.to_str()?;
    if argument.exists() {
        return None;
    }
    let lower = text.to_ascii_lowercase();
    let ends = [".fbx", ".glb", ".gltf"].into_iter().flat_map(|extension| {
        lower
            .match_indices(extension)
            .map(move |(at, _)| at + extension.len())
    });
    let follows = |end: usize| lower.as_bytes().get(end).copied();
    let ends: Vec<usize> = ends
        .filter(|&end| matches!(follows(end), None | Some(b'@' | b'#')))
        .collect();
    let (file, ending) = text.split_at(ends.into_iter().max()?);
    (!ending.is_empty()).then(|| (file.into(), ending.to_owned()))
}

/// What an ending asks for.
///
/// The level is what follows the last `#` - but a preset's path may hold a `#` of its
/// own, so behind `@<preset>` one that starts no level is part of the path.
pub(super) fn read(ending: &str) -> Result<(Option<Stack>, Level), String> {
    let wrong = || k::usage_bad_ending(ending.to_owned());
    let (stack, level) = match ending.rsplit_once('#') {
        Some((stack, level)) => match read_level(level) {
            Some(level) => (stack, level),
            None if stack.starts_with('@') && !is_lods(stack) => (ending, Level::Whole),
            None => return Err(wrong()),
        },
        None => (ending, Level::Whole),
    };
    let stack = match stack.strip_prefix('@') {
        None if stack.is_empty() => None,
        None | Some("") => return Err(wrong()),
        Some(_) if is_lods(stack) => Some(read_lods(&stack[LODS.len()..])?),
        Some(preset) => Some(Stack::Preset(preset.into())),
    };
    Ok((stack, level))
}

/// Whether a stack is the `@lods[:targets][/error]` form rather than a preset.
fn is_lods(stack: &str) -> bool {
    stack
        .strip_prefix(LODS)
        .is_some_and(|rest| matches!(rest.as_bytes().first(), None | Some(b':' | b'/')))
}

/// `[:targets][/error]`, the targets as `--lods` takes them.
fn read_lods(text: &str) -> Result<Stack, String> {
    let (targets, error) = match text.split_once('/') {
        Some((targets, error)) => (targets, Some(error_limit(LODS, OsStr::new(error))?)),
        None => (text, None),
    };
    let targets = match targets.strip_prefix(':') {
        Some(targets) => match levels(LODS, OsStr::new(targets))? {
            Lods::Levels(targets) => targets,
            Lods::None => Vec::new(),
        },
        None => USUAL_LODS.map(Target::Share).to_vec(),
    };
    Ok(Stack::Lods(targets, error))
}

/// `all`, `<n>` or `LOD<n>`, in any case.
fn read_level(text: &str) -> Option<Level> {
    let text = text.to_ascii_lowercase();
    if text == "all" {
        return Some(Level::Each);
    }
    let number = text.strip_prefix("lod").unwrap_or(&text);
    number.parse().ok().map(Level::One)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The file, the stack and the level `text` names.
    fn input(text: &str) -> (PathBuf, Option<Stack>, Level) {
        let (file, ending) = split(Path::new(text)).unwrap_or_else(|| (text.into(), String::new()));
        let (stack, level) = read(&ending).unwrap_or_else(|error| panic!("{text}: {error}"));
        (file, stack, level)
    }

    fn preset(path: &str) -> Option<Stack> {
        Some(Stack::Preset(path.into()))
    }

    fn lods(shares: &[f32], error: Option<f32>) -> Option<Stack> {
        let targets = shares.iter().copied().map(Target::Share).collect();
        Some(Stack::Lods(targets, error))
    }

    #[test]
    fn the_file_ends_at_the_last_extension_an_ending_may_follow() {
        for path in [
            "D:/exports.fbx_old/hero.fbx",
            "hero.fbx.v2.fbx",
            "D:/odd#dir/a@b/hero.FBX",
            "a.fbx.gltf",
            "a_folder",
        ] {
            assert_eq!(input(path), (path.into(), None, Level::Whole));
        }
        assert_eq!(
            input("D:/exports.fbx_old/hero.fbx#LOD2"),
            ("D:/exports.fbx_old/hero.fbx".into(), None, Level::One(2))
        );
        assert_eq!(
            input("parts/link.glb@lods#1"),
            (
                "parts/link.glb".into(),
                lods(&[0.5, 0.25, 0.125], None),
                Level::One(1)
            )
        );
    }

    #[test]
    fn a_level_follows_the_stack_and_a_presets_path_keeps_its_own_hash() {
        assert_eq!(
            input("a.fbx@C:/my#presets/p.json"),
            ("a.fbx".into(), preset("C:/my#presets/p.json"), Level::Whole)
        );
        assert_eq!(
            input("a.fbx@C:/my#presets/p.json#all"),
            ("a.fbx".into(), preset("C:/my#presets/p.json"), Level::Each)
        );
        assert_eq!(
            input("a.FBX@lods:0.5,0.25/0.02#lod1"),
            (
                "a.FBX".into(),
                lods(&[0.5, 0.25], Some(0.02)),
                Level::One(1)
            )
        );
        assert_eq!(input("a.fbx#3").2, Level::One(3));
        assert_eq!(
            input("a.fbx@lodsofpresets.json").1,
            preset("lodsofpresets.json")
        );
    }

    #[test]
    fn an_ending_that_is_none_is_refused() {
        // Where a `#` cannot belong to a path, it must be a level.
        for ending in [
            "#bogus",
            "@lods#bogus",
            "@",
            "@#1",
            "@lods:0.5,x",
            "@lods:2",
            "@lods/9",
        ] {
            assert!(read(ending).is_err(), "{ending}");
        }
    }

    /// A folder called like a model with an ending is still a folder.
    #[test]
    fn what_is_there_is_taken_by_its_whole_name() {
        let folder = std::env::temp_dir().join(format!("review-cli-{}.fbx#1", std::process::id()));
        assert!(split(&folder).is_some());
        std::fs::create_dir_all(&folder).expect("a folder");
        let split = split(&folder);
        std::fs::remove_dir(&folder).expect("removed");
        assert!(split.is_none());
    }
}
