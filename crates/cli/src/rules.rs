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
use review_batch::run::Exit;
use review_localization::{Key, tr};

use crate::args::Command;
use crate::args::options::{Line, Options, options, value};
use crate::args::values::path;
use crate::keys::cli as k;
use crate::results::tool;

options! {
    pub(crate) struct RulesOptions(k::HELP_OPTIONS) {
        rules: Option<PathBuf> =
            "--rules", value(k::HELP_VALUE_RULES, path), k::HELP_OPTION_RULES_FILE;
    }
}

#[derive(Debug, Default)]
pub(crate) struct Rules {
    options: RulesOptions,
    asked: Asked,
}

/// Which of the `rules` commands.
#[derive(Debug, Clone, Default, PartialEq)]
enum Asked {
    /// The problems in a `rules.json`.
    Check(PathBuf),
    /// Which rules apply to each file, and why.
    Explain { rules: PathBuf, files: Vec<PathBuf> },
    /// Every rule this tool checks, as JSON.
    #[default]
    Catalog,
}

impl Command for Rules {
    const WORD: &'static str = "rules";
    const SUMMARY: Key = k::HELP_COMMAND_RULES;
    const USAGE: &'static [Key] = &[
        k::HELP_USAGE_RULES_CHECK,
        k::HELP_USAGE_RULES_EXPLAIN,
        k::HELP_USAGE_RULES_CATALOG,
    ];

    fn groups(&mut self) -> Vec<&mut dyn Options> {
        vec![&mut self.options]
    }

    /// The first word says which of them: `rules check <rules.json>`, `rules explain
    /// <files>... --rules <rules.json>` or `rules catalog`.
    fn check(&mut self, line: Line) -> Result<(), String> {
        let Some((first, rest)) = line.words.split_first() else {
            return Err(tr(k::USAGE_RULES_NO_COMMAND).into_owned());
        };
        let rules = self.options.rules.clone();
        self.asked = match first.to_string_lossy().as_ref() {
            "check" => match (rules, rest) {
                (Some(rules), []) => Asked::Check(rules),
                (None, [rules]) => Asked::Check(rules.clone()),
                _ => return Err(tr(k::USAGE_RULES_CHECK_ONE).into_owned()),
            },
            "explain" => {
                let Some(rules) = rules else {
                    return Err(tr(k::USAGE_RULES_EXPLAIN_NEEDS_RULES).into_owned());
                };
                if rest.is_empty() {
                    return Err(tr(k::USAGE_RULES_EXPLAIN_NO_FILES).into_owned());
                }
                Asked::Explain {
                    rules,
                    files: rest.to_vec(),
                }
            }
            "catalog" => match (rules, rest) {
                (None, []) => Asked::Catalog,
                _ => return Err(tr(k::USAGE_RULES_CATALOG_ALONE).into_owned()),
            },
            other => return Err(k::usage_rules_unknown_command(other.to_owned())),
        };
        Ok(())
    }

    fn run(self) -> Exit {
        match self.asked {
            Asked::Check(rules) => check(&rules),
            Asked::Explain { rules, files } => explain_files(&rules, &files),
            Asked::Catalog => catalog(),
        }
    }
}

/// The category this tool provides and every rule it checks, as JSON, with
/// this tool's version.
fn catalog() -> Exit {
    let json = review_audit::rule::catalog().to_json(&tool().version);
    console::say(json.trim_end());
    Exit::Worked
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

fn check(path: &Path) -> Exit {
    let rules = match load(path) {
        Ok(rules) => rules,
        Err(problem) => {
            console::warn(&problem);
            return Exit::Refused;
        }
    };
    let problems = rules.problems(&[review_audit::rule::catalog()]);
    console::say(check_report(&problems).trim_end());
    let too_old = rules.too_old(&tool());
    if let Some(finding) = &too_old {
        console::say(&finding.what);
        console::say(&finding.how);
    }
    match check_exit_code(&problems) {
        0 if too_old.is_none() => Exit::Worked,
        0 | 1 => Exit::Failed,
        _ => Exit::Refused,
    }
}

fn explain_files(path: &Path, files: &[PathBuf]) -> Exit {
    let rules = match load(path) {
        Ok(rules) => rules,
        Err(problem) => {
            console::warn(&problem);
            return Exit::Refused;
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
    Exit::Worked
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::read_line;

    #[test]
    fn the_rules_commands_read_their_own_lines() {
        let asked = |line: &str| {
            let rules: Rules = read_line(line).unwrap_or_else(|error| panic!("{line}: {error}"));
            rules.asked
        };
        let check = Asked::Check(PathBuf::from("rules.json"));
        assert_eq!(asked("check rules.json"), check);
        assert_eq!(asked("check --rules rules.json"), check);
        assert_eq!(
            asked("explain SM_Rock.fbx a/b.png --rules rules.json"),
            Asked::Explain {
                rules: PathBuf::from("rules.json"),
                files: vec![PathBuf::from("SM_Rock.fbx"), PathBuf::from("a/b.png")],
            }
        );
        assert_eq!(asked("catalog"), Asked::Catalog);
    }
}
