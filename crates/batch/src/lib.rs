//! What the command line tools share: a run over models, from the files and
//! folders named to the report written.
//!
//! Every command of `review3d-cli` that works on models does the same around its
//! own work, and the render engine behind `render` loads and optimizes models as
//! they do. That is written once, here, so a command is only what it does to a
//! model and keeps the contract (`docs/cli.md`) by being built on this:
//!
//! * [`inputs`] - the models that files, folders and lists stand for;
//! * [`load`] - one model, loaded as the viewer loads it, with what it opened
//!   without in words;
//! * [`stack`] - a preset, its per-object settings matched to each model, and
//!   the targets a command line lays over it;
//! * [`starters`] - the presets that come with the tool, by name;
//! * [`notices`] - what an import, a stack or an export has to say, once however
//!   many objects it goes for;
//! * [`outputs`] - which model writes which file, and `--if-exists`;
//! * [`render`] - what `render` asks of the render engine, and what it hears back;
//! * [`run`] - the run itself: several models at once, their lines in order, and
//!   the exit status;
//! * [`report`] - the account of the run (`--report`);
//! * [`console`] - lines, colour and the progress bar.
//!
//! Nothing here touches a GPU: `review3d-cli` runs on machines that have none.

#![forbid(unsafe_code)]

use std::path::PathBuf;

pub mod console;
pub mod inputs;
pub mod load;
pub mod notices;
pub mod outputs;
pub mod render;
pub mod report;
pub mod run;
pub mod stack;
pub mod starters;

/// The typed message keys, generated from `batch.ftl` by this crate's build
/// script.
mod keys {
    include!(concat!(env!("OUT_DIR"), "/keys.rs"));
}

/// What every command that works on models takes, whatever it does to them.
#[derive(Debug)]
pub struct Common {
    /// Models and folders, as given.
    pub inputs: Vec<PathBuf>,
    /// `--files-from`: a file listing more of them, one per line.
    pub files_from: Option<PathBuf>,
    /// How to tell what the command takes behind a file's name from the name.
    pub ending: Option<inputs::Ending>,
    pub recurse: bool,
    pub report: Option<PathBuf>,
    pub progress_bar: console::BarMode,
}
