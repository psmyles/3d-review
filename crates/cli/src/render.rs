//! `render`: headless pictures of models through the viewer's own renderer.
//!
//! The GPU work is the render engine's (`crates/snapshot`), a program of its own
//! beside this one. It is a separate process so that every other command stays
//! free of a GPU: linking the renderer here would make `optimize` on a headless
//! build machine need a Vulkan loader it never uses. One call still starts the
//! GPU once for every model it is given.
//!
//! The arguments after `render` go to the engine as they are; its exit status
//! is this command's. `review3d-cli render --help` is the engine's own help.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

use review_batch::console;

use crate::keys::cli as k;

/// The engine, by the one name every build gives it.
const ENGINE: &str = "review3d-render";

/// The render engine beside this binary, if there is one.
///
/// Beside the binary itself, wherever it was started from: the Mac app and the
/// Linux install put a link to it on the PATH, and macOS gives `current_exe` as
/// the link.
fn engine() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let program = std::fs::canonicalize(&program).unwrap_or(program);
    let name = format!("{ENGINE}{}", std::env::consts::EXE_SUFFIX);
    let path = program.with_file_name(name);
    path.is_file().then_some(path)
}

/// Run `render` with the arguments after it.
pub(crate) fn run(arguments: &[OsString]) -> ExitCode {
    let Some(engine) = engine() else {
        console::warn(&review_localization::tr(k::RENDER_NO_ENGINE));
        return ExitCode::from(2);
    };
    match Command::new(&engine).args(arguments).status() {
        Ok(status) => match status.code() {
            Some(0) => ExitCode::SUCCESS,
            Some(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
            None => ExitCode::FAILURE,
        },
        Err(error) => {
            console::warn(
                &k::RenderEngineFailed {
                    engine: engine.display().to_string(),
                    error: error.to_string(),
                }
                .text(),
            );
            ExitCode::FAILURE
        }
    }
}
