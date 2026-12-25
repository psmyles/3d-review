//! `optimize --jobs`: a list of models, each with options of its own.
//!
//! A set of parts that each need their own budget runs in one call: a line is a
//! model, then the options for it alone, read on top of the command line's exactly
//! as if they had been added to its end.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use review_batch::inputs;
use review_localization::tr;

use crate::args::{ModelCommand, no_such_option, options, takes};
use crate::keys::cli as k;
use crate::optimize::{EachModel, Optimize};

/// The models a list names, each with its options: `shared`, the command line's,
/// with the line's own over them. Blank lines and lines starting with `#` are
/// skipped. The first line that cannot be followed is the problem, named by its
/// number.
pub(crate) fn read(list: &Path, shared: &EachModel) -> Result<Vec<(PathBuf, EachModel)>, String> {
    let bytes = std::fs::read(list).map_err(|error| {
        k::JobsUnreadable {
            file: list.display().to_string(),
            reason: error.to_string(),
        }
        .text()
    })?;
    let mut jobs = Vec::new();
    for (number, line) in inputs::decode(&bytes).lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let job = job(line, shared).map_err(|problem| {
            k::JobsBadLine {
                file: list.display().to_string(),
                line: (number + 1) as f64,
                problem,
            }
            .text()
        })?;
        jobs.push(job);
    }
    Ok(jobs)
}

/// One line: a model, then its options. Double quotes keep a path with spaces
/// together.
fn job(line: &str, shared: &EachModel) -> Result<(PathBuf, EachModel), String> {
    let mut words = split_words(line).into_iter();
    let model = match words.next() {
        Some(word) if !word.starts_with('-') => PathBuf::from(word),
        _ => return Err(tr(k::JOBS_NEEDS_MODEL).into_owned()),
    };
    let mut own = shared.clone();
    let line = options::read(words.map(OsString::from), &mut [&mut own], &|option| {
        if takes(Optimize::WORD, option) {
            k::jobs_not_per_model(option.to_owned())
        } else {
            no_such_option(option, Optimize::WORD)
        }
    })?;
    if !line.words.is_empty() {
        return Err(tr(k::JOBS_ONE_MODEL).into_owned());
    }
    own.check()?;
    Ok((model, own))
}

/// A line's words, split at spaces and tabs; a run between double quotes is one
/// word, without its quotes.
fn split_words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let (mut quoted, mut started) = (false, false);
    for character in line.chars() {
        match character {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            ' ' | '\t' if !quoted => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            other => {
                word.push(other);
                started = true;
            }
        }
    }
    if started {
        words.push(word);
    }
    words
}

#[cfg(test)]
mod tests {
    use review_batch::stack::Target;

    use super::*;
    use crate::args::options::Options;

    /// A job's line is read on top of the command line: what it gives replaces the
    /// command line's for that model, what it leaves out comes from the command
    /// line, a quoted path keeps its spaces, and what belongs to the whole run is
    /// refused.
    #[test]
    fn a_jobs_line_is_read_on_top_of_the_command_line() {
        let mut shared = EachModel::default();
        for (option, given) in [
            ("--out", "out"),
            ("--reduce", "0.5"),
            ("--target-error", "1"),
            ("--suffix", "_low"),
        ] {
            shared.set(option, given.as_ref()).expect(option);
        }
        let line = r#""parts/my link.fbx" --reduce 1500t --out "build/my parts""#;
        let (model, own) = job(line, &shared).expect("a job");
        assert_eq!(model, PathBuf::from("parts/my link.fbx"));
        assert_eq!(own.reduce, Some(Target::Triangles(1500)), "the line's own");
        assert_eq!(own.out, PathBuf::from("build/my parts"));
        assert_eq!(own.target_error, Some(1.0), "the command line's");
        assert_eq!(own.suffix, "_low");

        for (line, says) in [
            ("--reduce 0.5", "starts with its model"),
            ("a.fbx b.fbx --reduce 0.5", "one model"),
            ("a.fbx --report r.json", "--report is for the whole run"),
            ("a.fbx --jobs more.txt", "--jobs is for the whole run"),
            ("a.fbx --fail-on error", "an option of check"),
            ("a.fbx --reduce 2", "takes a share"),
        ] {
            let error = job(line, &shared).expect_err(line);
            assert!(error.contains(says), "{line}: {error}");
        }
        let nothing = EachModel::default();
        let error = job("a.fbx --suffix _low", &nothing).expect_err("nothing to do");
        assert!(error.contains("--preset, --lods or --reduce"), "{error}");
    }
}
