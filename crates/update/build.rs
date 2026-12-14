//! 3D Review's identity for its updater, from `product.json` (the one place each
//! value is set): the product name, the version, the homepage (whose GitHub
//! releases are the updates), and `update.asset` / `update.updater` (the installer
//! every release carries, and this crate's exe). The exe's name is `[[bin]]`'s in
//! Cargo.toml, so a `product.json` naming another one fails the build here rather
//! than leaving the viewer looking for an updater that isn't installed.

use std::path::PathBuf;

const PRODUCT_JSON: &str = "../../product.json";

fn main() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    println!("cargo:rerun-if-changed={PRODUCT_JSON}");
    println!("cargo:rerun-if-changed=Cargo.toml");
    let raw = std::fs::read_to_string(manifest.join(PRODUCT_JSON))
        .unwrap_or_else(|e| panic!("failed to read {PRODUCT_JSON}: {e}"));
    let product: serde_json::Value =
        serde_json::from_str(&raw).unwrap_or_else(|e| panic!("{PRODUCT_JSON}: {e}"));
    let field = |pointer: &str| {
        product
            .pointer(pointer)
            .and_then(|v| v.as_str())
            .unwrap_or_else(|| panic!("{PRODUCT_JSON} is missing the string field {pointer}"))
            .to_owned()
    };

    let updater = field("/update/updater");
    let stem = updater.trim_end_matches(".exe");
    // A Windows checkout may have CRLF line ends.
    let cargo_toml = std::fs::read_to_string(manifest.join("Cargo.toml"))
        .unwrap_or_else(|e| panic!("failed to read Cargo.toml: {e}"))
        .replace('\r', "");
    assert!(
        cargo_toml.contains(&format!("[[bin]]\nname = \"{stem}\"")),
        "{PRODUCT_JSON}'s update.updater ({updater}) must be this crate's [[bin]] name"
    );

    println!(
        "cargo:rustc-env=REVIEW_PRODUCT_NAME={}",
        field("/productName")
    );
    println!("cargo:rustc-env=REVIEW_VERSION={}", field("/version"));
    println!("cargo:rustc-env=REVIEW_HOMEPAGE={}", field("/homepage"));
    println!(
        "cargo:rustc-env=REVIEW_UPDATE_ASSET={}",
        field("/update/asset")
    );
    println!("cargo:rustc-env=REVIEW_UPDATE_EXE={updater}");
}
