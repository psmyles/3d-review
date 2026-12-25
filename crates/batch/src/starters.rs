//! The presets that come with the tool, run by name (`--preset cleanup`).
//!
//! They are the files of the repository's `presets` folder, compiled in so that a name
//! works wherever the program is. A release has the folder itself too (`product.json`
//! names it), to open one in the Opt workspace and go on from there.

use std::path::Path;

use review_localization::Key;

use crate::keys::batch as k;

/// A preset with a name of its own.
pub struct Starter {
    /// What the command line and its file are called.
    pub name: &'static str,
    /// What it does, in a line for `--help`.
    pub about: Key,
    pub(crate) json: &'static str,
}

macro_rules! starters {
    ($($name:literal, $about:expr;)*) => {
        /// Every one of them, in the order `--help` lists them. A new one is its file in
        /// `presets`, an entry here and its line in `batch.ftl`.
        pub const STARTERS: &[Starter] = &[$(Starter {
            name: $name,
            about: $about,
            json: include_str!(concat!("../../../presets/", $name, ".json")),
        },)*];
    };
}

starters! {
    "cleanup", k::STARTER_CLEANUP;
    // Each level may be twice as far off as the one before: it is seen from twice as far.
    "lod-chain", k::STARTER_LOD_CHAIN;
    "mobile", k::STARTER_MOBILE;
    "collision", k::STARTER_COLLISION;
}

/// The starter `given` names, in any case. A file that happens to be called that is
/// reached as `./cleanup`.
pub(crate) fn named(given: &Path) -> Option<&'static Starter> {
    let given = given.to_str()?;
    STARTERS
        .iter()
        .find(|starter| starter.name.eq_ignore_ascii_case(given))
}

#[cfg(test)]
mod tests {
    use review_optimize::OpKind;

    use super::*;
    use crate::stack::load_preset;

    /// A release ships the folder and the tool lists the table, so they are the same
    /// presets; and each is one this version reads whole.
    #[test]
    fn the_presets_folder_is_the_table_and_every_one_loads() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../presets");
        let mut files: Vec<String> = std::fs::read_dir(&folder)
            .expect("the presets folder")
            .map(|entry| entry.expect("a file").file_name().display().to_string())
            .collect();
        files.sort();
        let mut names: Vec<String> = STARTERS
            .iter()
            .map(|starter| format!("{}.json", starter.name))
            .collect();
        names.sort();
        assert_eq!(files, names);
        for starter in STARTERS {
            let (stack, notes) = load_preset(Path::new(starter.name)).expect(starter.name);
            assert_eq!(notes, [""; 0], "{}", starter.name);
            assert!(stack.ops.iter().any(|op| op.enabled), "{}", starter.name);
        }
    }

    #[test]
    fn a_name_is_a_starter_and_a_path_is_a_file() {
        let (stack, _) = load_preset(Path::new("Collision")).expect("a starter");
        assert!(matches!(stack.ops[0].kind, OpKind::ConvexHull(_)));
        for file in ["./collision", "collision.json"] {
            assert!(load_preset(Path::new(file)).is_err(), "{file} is a file");
        }
        let misspelt = load_preset(Path::new("colision")).expect_err("no such preset");
        assert!(misspelt.contains("collision"), "{misspelt}");
    }
}
