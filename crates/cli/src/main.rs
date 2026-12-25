//! `review3d-cli`: the Opt and Aud workspaces' work from a terminal, a script or
//! Launcher, without opening the viewer. `review3d-cli --help` lists its commands,
//! `args` holds them, and each is a module of its own.
//!
//! `check`'s `--rules`, `--results` and `--staged`, and the `rules` command,
//! are Asset Check's (Lookout's `docs/CHECKERS.md`), through the `asset-rules`
//! crate every checker shares, so they sort a file into the same category and
//! type and write one results format.
//!
//! It keeps the contract every console tool Launcher drives keeps
//! (`docs/cli.md`):
//!
//! * long options only, no prompts, no standard input;
//! * exit status 2 for a command line it cannot follow, before anything runs
//!   (a report an earlier run left at its `--report` path is still removed), or
//!   for Asset Check's rules when they can't be used; 0 only when everything
//!   worked; 1 otherwise;
//! * `--report <file.json>`, an account of the run whose top-level fields a tool
//!   reads as results;
//! * plain lines, and `OSC 9;4` progress where it is shown.
//!
//! A batch never stops at the first model that fails: every model is tried,
//! each failure is said and recorded, and the exit status carries the verdict.

#![forbid(unsafe_code)]

mod args;
mod audit;
mod info;
mod jobs;
mod optimize;
mod render;
mod results;
mod rules;
mod staged;

use std::ffi::OsString;
use std::process::ExitCode;

use args::{PROGRAM, Parsed};
use review_batch::run::Exit;
use review_batch::{console, report};

/// The typed message keys, generated from `cli.ftl` by this crate's build
/// script.
mod keys {
    include!(concat!(env!("OUT_DIR"), "/keys.rs"));
}

/// The product version, from `product.json` (see build.rs).
pub(crate) const VERSION: &str = env!("REVIEW_VERSION");

/// This program and its version, as every file it writes names what made it.
pub(crate) fn generator() -> String {
    format!("{PROGRAM} {VERSION}")
}

fn main() -> ExitCode {
    review_localization::init(sys_locale::get_locale().as_deref());
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    let exit = match args::parse(&arguments) {
        Ok(Parsed::Run(work)) => work(),
        Ok(Parsed::Help(text)) => {
            console::say(&text);
            Exit::Worked
        }
        Ok(Parsed::Version) => {
            console::say(&generator());
            Exit::Worked
        }
        Err(refused) => {
            // Nothing runs and no report or results are written, but ones an
            // earlier run left at the paths this line names would read as this
            // run's.
            for path in args::output_files(&arguments) {
                report::discard_stale(&path);
            }
            console::warn(&refused.message);
            console::warn(&refused.hint());
            Exit::Refused
        }
    };
    exit.into()
}
