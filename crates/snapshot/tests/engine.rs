//! The render engine as `review3d-cli render` finds and starts it.
//!
//! Drawing needs a GPU, so nothing here draws.

use std::process::Command;

/// The CLI looks for `review3d-render` beside itself (`crates/cli/src/render.rs`),
/// in a checkout's `target` folder as in an install, so that is what every build
/// has to make.
#[test]
fn the_engine_is_built_under_the_name_the_cli_looks_for() {
    let output = Command::new(env!("CARGO_BIN_EXE_review3d-render"))
        .arg("--help")
        .output()
        .expect("the engine runs");
    assert!(output.status.success());
    let help = String::from_utf8_lossy(&output.stdout);
    assert!(help.contains("review3d-cli render"), "{help}");
}
