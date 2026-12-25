//! `review3d-cli rules check`, `rules explain` and `rules catalog`: Asset
//! Check's commands for the technical artist who writes the rules (`rules.json`
//! and its category files).
//!
//! `check` and `explain` are `asset-rules`' own, so every checker's `rules`
//! commands say the same thing about the same rules and the same file: `check`
//! lists the problems in the rules, reading the categories review3d-cli checks
//! against this tool's catalog; `explain` says how a file is checked: its
//! category, its type and why, and its mode. `catalog` prints this tool's
//! catalog, which Lookout reads. What they print is that crate's text, in
//! English, as a library's diagnostics are (invariant 12): it quotes the rules'
//! own fields, which are English too.
//!
//! `check` exits 2 on an error and 1 on a warning (Lookout's
//! `docs/CHECKERS.md`), so a CI step that runs it stops on either.

use std::path::{Path, PathBuf};

use asset_rules::Context;
use asset_rules::git::Repo;
use asset_rules::rules::{NoProperties, RulesRepo, check_exit_code, check_report, explain};

use review_batch::console;

use crate::args::RulesArgs;
use crate::keys::cli as k;
use crate::results::tool;

/// The exit code.
pub(crate) fn run(args: &RulesArgs) -> u8 {
    match args {
        RulesArgs::Check { rules } => check(rules),
        RulesArgs::Explain { rules, files } => explain_files(rules, files),
        RulesArgs::Catalog => catalog(),
    }
}

/// The category this tool provides and every rule it checks, as JSON, with
/// this tool's version.
fn catalog() -> u8 {
    let json = review_audit::rule::catalog().to_json(&tool().version);
    console::say(json.trim_end());
    0
}

/// Load the rules at `path`, saying why when they cannot be - and, for rules
/// too new for this tool, what to update.
pub(crate) fn load(path: &Path) -> Result<RulesRepo, String> {
    RulesRepo::load(path).map_err(|error| {
        let mut problem = k::RulesUnreadable {
            file: path.display().to_string(),
            reason: error.error.to_string(),
        }
        .text();
        if let Some(finding) = error.too_old(&tool()) {
            problem = format!("{problem}\n{}\n{}", finding.what, finding.how);
        }
        problem
    })
}

fn check(path: &Path) -> u8 {
    let rules = match load(path) {
        Ok(rules) => rules,
        Err(problem) => {
            console::warn(&problem);
            return 2;
        }
    };
    let problems = rules.problems(&[review_audit::rule::catalog()]);
    console::say(check_report(&problems).trim_end());
    let mut code = check_exit_code(&problems);
    if let Some(finding) = rules.too_old(&tool()) {
        console::say(&finding.what);
        console::say(&finding.how);
        code = code.max(1);
    }
    code
}

fn explain_files(path: &Path, files: &[PathBuf]) -> u8 {
    let rules = match load(path) {
        Ok(rules) => rules,
        Err(problem) => {
            console::warn(&problem);
            return 2;
        }
    };
    let ctx = context();
    for (index, file) in files.iter().enumerate() {
        if index > 0 {
            console::say("");
        }
        let absolute = std::path::absolute(file).unwrap_or_else(|_| file.clone());
        console::say(explain(&rules, &ctx, &absolute, &mut NoProperties).trim_end());
    }
    0
}

/// The repository the current folder is in, for the paths files are matched
/// by. Outside one, the current folder stands for the project's root.
pub(crate) fn context() -> Context {
    Repo::discover(Path::new("."))
        .and_then(|repo| repo.context())
        .unwrap_or_else(|_| Context {
            repo_root: std::path::absolute(".").unwrap_or_default(),
            branch: None,
        })
}
