//! What reads the values options take that are more than one of a few words, each
//! refusing what it cannot take with what it does.

use std::ffi::OsStr;
use std::path::PathBuf;

use review_batch::stack::{Lods, Target};
use review_optimize::SimplifyFlags;
use review_optimize::stack::limits::{
    DISTANCE_LIMIT_MAX, DISTANCE_LIMIT_MIN, LOD_ERROR_MAX, LOD_ERROR_MIN, LOD_RATIO_MAX,
    LOD_RATIO_MIN, LOD_TRIANGLES_MAX, LOD_TRIANGLES_MIN, MAX_LOD_LEVELS, VOLUME_CHANGE_MAX,
    VOLUME_CHANGE_MIN,
};

use super::options::bad_choice;
use crate::keys::cli as k;

/// What an option means by "none of them", or "switch it off".
pub(crate) const NONE: &str = "none";

/// A file or a folder, as given.
pub(crate) fn path(_: &str, given: &OsStr) -> Result<PathBuf, String> {
    Ok(PathBuf::from(given))
}

/// Plain text, without the spaces around it.
pub(crate) fn plain(_: &str, given: &OsStr) -> Result<String, String> {
    Ok(given.to_string_lossy().trim().to_owned())
}

/// A share of the triangles (`0.5` or `50%`), or a number of them (`1500t`).
pub(crate) fn target(name: &str, given: &OsStr) -> Result<Target, String> {
    one_target(name, &given.to_string_lossy())
}

/// `0.5,0.25`, `50%, 25%`, `750t,375t`, or a mix of the two.
pub(crate) fn levels(name: &str, given: &OsStr) -> Result<Lods, String> {
    let given = given.to_string_lossy();
    let targets = listed(&given)
        .map(|item| one_target(name, item))
        .collect::<Result<Vec<_>, _>>()?;
    if targets.is_empty() {
        return Err(k::UsageBadRatio {
            option: name.to_owned(),
            value: given.into_owned(),
        }
        .text());
    }
    if targets.len() > MAX_LOD_LEVELS {
        return Err(k::UsageTooManyLods {
            option: name.to_owned(),
            max: MAX_LOD_LEVELS as f64,
        }
        .text());
    }
    Ok(Lods::Levels(targets))
}

/// The items of a list: one value, separated by commas.
pub(crate) fn listed(given: &str) -> impl Iterator<Item = &str> {
    given
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
}

fn one_target(name: &str, value: &str) -> Result<Target, String> {
    let text = value.trim();
    // A count: digits, then a `t` (`1500t`, `1500 t`). A whole number only; a
    // fraction of a triangle is a typo, not a target.
    if let Some(count) = text.strip_suffix(['t', 'T']) {
        return count
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|count| (LOD_TRIANGLES_MIN..=LOD_TRIANGLES_MAX).contains(count))
            .map(Target::Triangles)
            .ok_or_else(|| {
                k::UsageBadCount {
                    option: name.to_owned(),
                    max: f64::from(LOD_TRIANGLES_MAX),
                    value: value.to_owned(),
                }
                .text()
            });
    }
    share(text, LOD_RATIO_MIN, LOD_RATIO_MAX)
        .map(Target::Share)
        .ok_or_else(|| {
            k::UsageBadRatio {
                option: name.to_owned(),
                value: value.to_owned(),
            }
            .text()
        })
}

/// A share as a number (`0.5`) or a percentage (`50%`), when it is within
/// `min..=max`.
fn share(text: &str, min: f32, max: f32) -> Option<f32> {
    let parsed = match text.strip_suffix('%') {
        Some(percent) => percent.trim().parse::<f32>().map(|percent| percent / 100.0),
        None => text.parse::<f32>(),
    };
    parsed.ok().filter(|share| (min..=max).contains(share))
}

/// An error limit, as the Inspector's slider takes it: `0` to `1`.
pub(crate) fn error_limit(name: &str, given: &OsStr) -> Result<f32, String> {
    let given = given.to_string_lossy();
    given
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|limit| (LOD_ERROR_MIN..=LOD_ERROR_MAX).contains(limit))
        .ok_or_else(|| {
            k::UsageBadError {
                option: name.to_owned(),
                value: given.into_owned(),
            }
            .text()
        })
}

/// How much of its volume an object may gain or lose: a share, or a percentage.
pub(crate) fn volume_limit(name: &str, given: &OsStr) -> Result<Option<f32>, String> {
    quality_limit(name, given, VOLUME_CHANGE_MIN, VOLUME_CHANGE_MAX)
}

/// How far an object's surface may move, as a share of its size.
pub(crate) fn distance_limit(name: &str, given: &OsStr) -> Result<Option<f32>, String> {
    quality_limit(name, given, DISTANCE_LIMIT_MIN, DISTANCE_LIMIT_MAX)
}

fn quality_limit(name: &str, given: &OsStr, min: f32, max: f32) -> Result<Option<f32>, String> {
    let given = given.to_string_lossy();
    // The bounds as the shortest text of their `f32`: widened to `f64` for the
    // message, 0.1 would print as `0.10000000149011612`.
    share(given.trim(), min, max).map(Some).ok_or_else(|| {
        k::UsageBadLimit {
            option: name.to_owned(),
            min: (min * 100.0).to_string(),
            max: (max * 100.0).to_string(),
            value: given.into_owned(),
        }
        .text()
    })
}

/// The simplifier's flags: each of the Inspector's checkboxes by the name it shows
/// there, in its order, with what switches it on.
type Flag = (&'static str, fn(&mut SimplifyFlags) -> &mut bool);
const FLAGS: &[Flag] = &[
    ("lock-border", |flags| &mut flags.lock_border),
    ("error-absolute", |flags| &mut flags.error_absolute),
    ("prune", |flags| &mut flags.prune),
    ("regularize", |flags| &mut flags.regularize),
    ("regularize-light", |flags| &mut flags.regularize_light),
    ("collapse-across-seams", |flags| &mut flags.permissive),
    ("preserve-folds", |flags| &mut flags.preserve_folds),
    ("clamp-attribute-error", |flags| {
        &mut flags.clamp_attribute_error
    }),
];

/// `regularize,lock-border`, or `none`: the whole set, so a flag the preset has on
/// and the list leaves out is off.
pub(crate) fn simplify_flags(name: &str, given: &OsStr) -> Result<SimplifyFlags, String> {
    let given = given.to_string_lossy();
    let mut flags = SimplifyFlags::default();
    if given.trim().eq_ignore_ascii_case(NONE) {
        return Ok(flags);
    }
    for item in listed(&given) {
        let (_, flag) = FLAGS
            .iter()
            .find(|(word, _)| item.eq_ignore_ascii_case(word))
            .ok_or_else(|| {
                let words = FLAGS.iter().map(|(word, _)| *word).chain([NONE]);
                bad_choice(name, words, item)
            })?;
        *flag(&mut flags) = true;
    }
    Ok(flags)
}
