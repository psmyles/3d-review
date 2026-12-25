//! `review3d-cli`: the Opt and Aud workspaces' work from a terminal, a script or
//! Launcher, without opening the viewer.
//!
//! ```text
//! review3d-cli optimize <models or folders>... --out <folder> [--preset <file>]
//!            [--lods <ratios>|none] [--reduce <ratio>]
//!            [--packaging single-file|file-per-lod] [--hierarchy rebuild|flat]
//!            [--format binary|ascii] [--suffix <text>] [--if-exists fail|skip|replace]
//!            [--replace-models]
//! review3d-cli audit <models or folders>... | --staged
//!            [--profile unity|unreal|generic|<file> | --rules <rules.json>]
//!            [--fail-on error|warning|info|never] [--results <file.json>]
//! review3d-cli info <models or folders>...
//!     every model command: [--files-from <list>] [--recurse] [--report <file.json>]
//!            [--progress-bar auto|on|off]
//! review3d-cli rules check <rules.json>
//! review3d-cli rules explain <files>... --rules <rules.json>
//! review3d-cli --version | --help | <command> --help
//! ```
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
mod optimize;
mod render;
mod results;
mod rules;
mod staged;

use std::ffi::OsString;
use std::process::ExitCode;

use args::{Command, PROGRAM, Parsed};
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
    // `render` is the render engine's to parse (`render.rs`).
    if arguments.first().is_some_and(|word| word == "render") {
        return render::run(&arguments[1..]);
    }
    let parsed = match args::parse(arguments.clone()) {
        Ok(parsed) => parsed,
        Err(error) => {
            // Nothing runs and no report or results are written, but ones an
            // earlier run left at the paths this line names would read as this
            // run's.
            for option in [args::REPORT, args::RESULTS] {
                if let Some(path) = args::output_path(&arguments, option) {
                    report::discard_stale(&path);
                }
            }
            console::warn(&error.message);
            console::warn(&error.hint());
            return Exit::Refused.into();
        }
    };
    let exit = match parsed {
        Parsed::Version => {
            console::say(&format!("{PROGRAM} {VERSION}"));
            Exit::Worked
        }
        Parsed::Help(topic) => {
            console::say(&args::help(topic));
            Exit::Worked
        }
        Parsed::Run(run) => match &run.command {
            Command::Optimize(args) => optimize::run(&run.common, args),
            Command::Audit(args) => audit::run(&run.common, args),
            Command::Info => info::run(&run.common),
        },
        // `asset-rules` says how its own commands end.
        Parsed::Rules(args) => return ExitCode::from(rules::run(&args)),
    };
    exit.into()
}
