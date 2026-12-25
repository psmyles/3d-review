//! product.json's `programs` and `presets`, the one list of what a release ships, held
//! to the workspace it names, to the rest of the file, and to the script that reads it
//! for macOS and Linux without a JSON parser.
//!
//! The macOS app went out without `review3d-cli render`'s engine once: every packaging
//! script kept a list of its own, and only two of the three had gained the program.

use std::path::Path;
use std::process::Command;

use serde_json::Value;

/// Programs the workspace builds that never ship, each with the reason.
const NOT_SHIPPED: &[(&str, &str)] = &[
    ("xtask", "the project's own automation"),
    ("bake_ibl", "bakes the lighting maps the viewer embeds"),
];

/// One program of a release.
#[derive(Debug, PartialEq)]
struct Shipped {
    package: String,
    name: String,
    /// The one system it ships on; `None` is all of them.
    on: Option<String>,
}

fn repo() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask sits in the repository")
}

fn product() -> Value {
    let path = repo().join("product.json");
    let text = std::fs::read_to_string(&path).expect("product.json reads");
    serde_json::from_str(&text).expect("product.json parses")
}

fn shipped() -> Vec<Shipped> {
    let product = product();
    let text = |entry: &Value, field: &str| entry[field].as_str().map(str::to_owned);
    product["programs"]
        .as_array()
        .expect("product.json has a `programs` list")
        .iter()
        .map(|entry| Shipped {
            package: text(entry, "package").expect("a program names its package"),
            name: text(entry, "name").expect("a program has a name"),
            on: text(entry, "on"),
        })
        .collect()
}

/// `(package, program)` for every program the workspace can build.
fn built() -> Vec<(String, String)> {
    let output = Command::new(env!("CARGO"))
        .args([
            "metadata",
            "--no-deps",
            "--offline",
            "--format-version",
            "1",
        ])
        .current_dir(repo())
        .output()
        .expect("cargo runs");
    assert!(
        output.status.success(),
        "cargo metadata: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: Value = serde_json::from_slice(&output.stdout).expect("cargo writes JSON");
    let mut built = Vec::new();
    for package in metadata["packages"].as_array().expect("a package list") {
        for target in package["targets"].as_array().expect("a target list") {
            let is_program = target["kind"]
                .as_array()
                .is_some_and(|kinds| kinds.iter().any(|kind| kind == "bin"));
            if is_program {
                let name = |value: &Value| value["name"].as_str().expect("a name").to_owned();
                built.push((name(package), name(target)));
            }
        }
    }
    built
}

#[test]
fn every_program_ships_or_is_one_that_never_does() {
    let built = built();
    let shipped = shipped();
    for (package, name) in &built {
        let ships = shipped
            .iter()
            .any(|program| program.package == *package && program.name == *name);
        let stays = NOT_SHIPPED.iter().any(|(program, _)| program == name);
        assert!(
            ships != stays,
            "{name} (package {package}) belongs in product.json's `programs`, or in \
             NOT_SHIPPED here with the reason, and in only one of them"
        );
    }
    for program in &shipped {
        assert!(
            built.contains(&(program.package.clone(), program.name.clone())),
            "product.json ships {} from package {}, which does not build it",
            program.name,
            program.package
        );
    }
}

#[test]
fn the_names_elsewhere_in_product_json_are_shipped_programs() {
    let product = product();
    let shipped = shipped();
    let viewer = product["exeName"].as_str().expect("exeName");
    assert!(
        shipped
            .iter()
            .any(|program| program.name == viewer && program.on.is_none()),
        "`exeName` is the viewer, which every release ships: {viewer}"
    );
    let updater = product["update"]["updater"]
        .as_str()
        .expect("update.updater");
    assert!(
        shipped.iter().any(|program| {
            format!("{}.exe", program.name) == updater
                && program.on.as_deref().is_none_or(|on| on == "windows")
        }),
        "`update.updater` is not a program the Windows release ships: {updater}"
    );
}

/// `scripts/programs.sh` matches lines rather than parsing, so an entry laid out
/// another way would drop out of a release without a word.
#[cfg(unix)]
#[test]
fn the_packaging_scripts_read_the_same_list() {
    let shipped = shipped();
    for system in ["macos", "linux", "windows"] {
        let output = Command::new("bash")
            .args([
                "-euc",
                "repo=\"$1\"; . \"$repo/scripts/programs.sh\"; _programs_on \"$2\"",
                "bash",
            ])
            .arg(repo())
            .arg(system)
            .output()
            .expect("bash runs");
        assert!(output.status.success(), "{output:?}");
        let read: Vec<String> = String::from_utf8(output.stdout)
            .expect("the script prints text")
            .lines()
            .map(str::to_owned)
            .collect();
        let listed: Vec<String> = shipped
            .iter()
            .filter(|program| program.on.as_deref().is_none_or(|on| on == system))
            .map(|program| format!("{} {}", program.package, program.name))
            .collect();
        assert_eq!(read, listed, "what scripts/programs.sh reads for {system}");
    }
}

/// The starter presets go out as files too, on every system: the script copies them all,
/// and each packaging script calls it, or reads the same field of product.json.
#[cfg(unix)]
#[test]
fn the_starter_presets_ship_on_every_system() {
    let names = |folder: &Path| {
        let mut names: Vec<_> = std::fs::read_dir(folder)
            .expect("a folder of presets")
            .map(|entry| entry.expect("a file").file_name())
            .collect();
        names.sort();
        names
    };
    let product = product();
    let source = repo().join(product["presets"].as_str().expect("a presets folder"));
    let staged = Path::new(env!("CARGO_TARGET_TMPDIR")).join("shipped-presets");
    let _ = std::fs::remove_dir_all(&staged);
    let output = Command::new("bash")
        .args([
            "-euc",
            "repo=\"$1\"; . \"$repo/scripts/programs.sh\"; ship_presets \"$2\"",
            "bash",
        ])
        .arg(repo())
        .arg(&staged)
        .output()
        .expect("bash runs");
    assert!(output.status.success(), "{output:?}");
    assert!(!names(&source).is_empty());
    assert_eq!(names(&staged.join("presets")), names(&source));

    for (script, copies) in [
        ("scripts/build-linux.sh", "\nship_presets "),
        ("scripts/build-mac.sh", "\nship_presets "),
        ("scripts/dev-app.sh", "\nship_presets "),
        ("packaging/build-windows-installer.ps1", "$meta.presets"),
        ("packaging/3d-review.iss", "\\presets\\*.json"),
    ] {
        let text = std::fs::read_to_string(repo().join(script)).expect("a script");
        assert!(text.contains(copies), "{script} leaves the presets out");
    }
}
