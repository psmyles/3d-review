//! product.json's `fileTypes`, the one list of what 3D Review opens from a file
//! browser, held to what each system registers: the scripts that write the Mac app's
//! types without a JSON parser, and the Windows installer, which spells them out.

use std::path::Path;

use serde_json::Value;

/// One type a file browser hands to 3D Review.
struct FileType {
    /// With its dot, as Windows spells it.
    extension: String,
    prog_id: String,
    name: String,
    mac_content_type: String,
}

fn repo() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask sits in the repository")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(repo().join(path)).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn file_types() -> Vec<FileType> {
    let product: Value = serde_json::from_str(&read("product.json")).expect("it parses");
    let types = product["fileTypes"].as_array().expect("a `fileTypes` list");
    types
        .iter()
        .map(|entry| {
            let text = |field: &str| entry[field].as_str().expect(field).to_owned();
            FileType {
                extension: text("extension"),
                prog_id: text("progId"),
                name: text("typeName"),
                mac_content_type: text("macContentType"),
            }
        })
        .collect()
}

/// The first is the one Linux declares a type for (`cargo xtask register`): the desktop
/// knows the other two already. macOS has names of its own for all three.
#[test]
fn the_types_are_the_ones_the_viewer_reads() {
    let types = file_types();
    let types: Vec<_> = types
        .iter()
        .map(|kind| (kind.extension.as_str(), kind.mac_content_type.as_str()))
        .collect();
    assert_eq!(
        types,
        [
            (".fbx", "com.autodesk.mac.fbx"),
            (".glb", "org.khronos.glb"),
            (".gltf", "org.khronos.gltf"),
        ]
    );
}

/// Setup's entries for every type, whole: its ProgID and place in Open With under the
/// file association task, both handlers under the extension and the ProgID under the
/// Explorer one, and the uninstaller's list of the slots to take back.
#[test]
fn the_windows_installer_registers_every_type() {
    let script = read("packaging/3d-review.iss").replace("\r\n", "\n");
    // An entry goes over more than one line with a `\` at the end of each.
    let entries: String = script
        .split("\\\n")
        .map(str::trim_start)
        .collect::<Vec<_>>()
        .concat();
    let entries: Vec<&str> = entries.lines().map(str::trim).collect();
    let mut owners = Vec::new();
    for FileType {
        extension,
        prog_id,
        name,
        ..
    } in &file_types()
    {
        let key = |subkey: &str, value: &str| {
            format!(r#"Root: HKA; Subkey: "Software\Classes\{subkey}"; ValueType: string; {value}"#)
        };
        let mut expected = vec![
            key(
                prog_id,
                &format!(
                    r#"ValueName: ""; ValueData: "{name}"; Flags: uninsdeletekey; Tasks: associate"#
                ),
            ),
            key(
                &format!(r"{prog_id}\DefaultIcon"),
                r#"ValueName: ""; ValueData: "{app}\{#MyAppExe},0"; Tasks: associate"#,
            ),
            key(
                &format!(r"{prog_id}\shell\open\command"),
                r#"ValueName: ""; ValueData: """{app}\{#MyAppExe}"" ""%1"""; Tasks: associate"#,
            ),
            key(
                &format!(r"{extension}\OpenWithProgIds"),
                &format!(
                    r#"ValueName: "{prog_id}"; ValueData: ""; Flags: uninsdeletevalue; Tasks: associate"#
                ),
            ),
        ];
        for owner in [extension, prog_id] {
            for (slot, class) in [
                ("ThumbnailSlot", "MyThumbnailGuid"),
                ("PreviewSlot", "MyPreviewGuid"),
            ] {
                expected.push(key(
                    &format!(r"{owner}\ShellEx\{{{{{{#{slot}}}}}"),
                    &format!(r#"ValueName: ""; ValueData: "{{{{{{#{class}}}}}"; Tasks: shellext"#),
                ));
            }
            owners.push(format!("Owners[{}] := '{owner}';", owners.len()));
        }
        for entry in expected {
            assert!(entries.contains(&entry.as_str()), "missing: {entry}");
        }
        assert!(
            entries
                .iter()
                .any(|line| line.contains("Description: \"Associate ")
                    && line.contains(extension.as_str())),
            "the file association task names {extension}"
        );
    }
    let listed: Vec<&str> = entries
        .iter()
        .copied()
        .filter(|line| line.starts_with("Owners["))
        .collect();
    assert_eq!(listed, owners);
    let last = owners.len() - 1;
    assert!(entries.contains(&format!("Owners: array[0..{last}] of string;").as_str()));
    assert!(entries.contains(&format!("for I := 0 to {last} do").as_str()));
}

/// `scripts/programs.sh` matches lines rather than parsing, so an entry laid out
/// another way would drop out of the Mac app without a word.
#[cfg(unix)]
#[test]
fn the_mac_app_declares_every_type() {
    let says = |function: &str| {
        let run = format!("repo=\"$1\"; . \"$repo/scripts/programs.sh\"; {function}");
        let output = std::process::Command::new("bash")
            .args(["-euc", &run, "bash"])
            .arg(repo())
            .output()
            .expect("bash runs");
        assert!(output.status.success(), "{function}: {output:?}");
        String::from_utf8(output.stdout).expect("the script prints text")
    };
    let [documents, imported, previewed] = [
        "mac_document_types",
        "mac_imported_types",
        "mac_content_types",
    ]
    .map(says);
    let types = file_types();
    for kind in &types {
        let content_type = format!("<string>{}</string>", kind.mac_content_type);
        for (entries, more) in [
            (&documents, vec![kind.name.as_str()]),
            (
                &imported,
                vec![kind.name.as_str(), kind.extension.trim_start_matches('.')],
            ),
            (&previewed, Vec::new()),
        ] {
            assert_eq!(entries.matches(&content_type).count(), 1, "{entries}");
            for text in more {
                assert!(entries.contains(&format!("<string>{text}</string>")));
            }
        }
    }
    assert_eq!(documents.matches("LSItemContentTypes").count(), types.len());
    assert_eq!(imported.matches("UTTypeIdentifier").count(), types.len());
    assert_eq!(previewed.lines().count(), types.len());
}
