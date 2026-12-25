//! What reads the values only `render`'s options take.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::str::FromStr;

use review_batch::render::{Clip, CurveStyle, Frame, Look, View};
use review_model::glob::GlobSet;

use crate::args::options::bad_choice;
use crate::args::values::{NONE, listed, plain};
use crate::keys::cli as k;

/// The smallest and the largest a view can be, in pixels.
const SIZE: std::ops::RangeInclusive<u32> = 16..=8192;

/// Where a zoom stops, short of a camera infinitely far away.
const LEAST_ZOOM: f32 = 0.01;

/// `wire,matte`, each look once.
pub(super) fn looks(name: &str, given: &OsStr) -> Result<Vec<Look>, String> {
    let mut looks = Vec::new();
    for item in listed(&given.to_string_lossy()) {
        let look = Look::named(item)
            .ok_or_else(|| bad_choice(name, Look::ALL.iter().map(|look| look.name()), item))?;
        if !looks.contains(&look) {
            looks.push(look);
        }
    }
    Ok(looks)
}

/// `iso;30,-20,1.5`: views separated by `;`, and by `,` where they are all names.
pub(super) fn views(name: &str, given: &OsStr) -> Result<Vec<View>, String> {
    let given = given.to_string_lossy();
    let mut views = Vec::new();
    for item in given
        .split(';')
        .map(str::trim)
        .filter(|item| !item.is_empty())
    {
        match listed(item).map(View::named).collect::<Option<Vec<_>>>() {
            Some(named) => views.extend(named),
            None => views.push(numbered(item).ok_or_else(|| {
                let names = View::NAMED.iter().map(|(name, ..)| *name);
                k::UsageBadView {
                    option: name.to_owned(),
                    views: names.collect::<Vec<_>>().join(", "),
                    value: item.to_owned(),
                }
                .text()
            })?),
        }
    }
    Ok(views)
}

/// `yaw,pitch[,zoom[,x,y,z]]`.
fn numbered(text: &str) -> Option<View> {
    let numbers: Vec<f32> = numbers(text, ',')?;
    let (yaw_degrees, pitch_degrees, zoom, focus) = match numbers[..] {
        [yaw, pitch] => (yaw, pitch, 1.0, None),
        [yaw, pitch, zoom] => (yaw, pitch, zoom, None),
        [yaw, pitch, zoom, x, y, z] => (yaw, pitch, zoom, Some([x, y, z])),
        _ => return None,
    };
    let finite = numbers.iter().all(|number| number.is_finite());
    finite.then(|| View {
        name: text.to_owned(),
        yaw_degrees,
        pitch_degrees,
        zoom: zoom.max(LEAST_ZOOM),
        focus,
    })
}

/// Every one of the numbers `separator` stands between, or `None` when one is not.
fn numbers<T: FromStr>(text: &str, separator: char) -> Option<Vec<T>> {
    text.split(separator)
        .map(|number| number.trim().parse().ok())
        .collect()
}

/// `800x600`.
pub(super) fn size(name: &str, given: &OsStr) -> Result<(u32, u32), String> {
    let given = given.to_string_lossy();
    match numbers(&given.to_ascii_lowercase(), 'x').as_deref() {
        Some(&[width, height]) if SIZE.contains(&width) && SIZE.contains(&height) => {
            Ok((width, height))
        }
        _ => Err(k::UsageBadSize {
            option: name.to_owned(),
            min: SIZE.start().to_string(),
            max: SIZE.end().to_string(),
            value: given.into_owned(),
        }
        .text()),
    }
}

/// `left,top,right,bottom`, in pixels.
pub(super) fn chrome(name: &str, given: &OsStr) -> Result<[u32; 4], String> {
    let given = given.to_string_lossy();
    numbers(&given, ',')
        .and_then(|numbers| numbers.try_into().ok())
        .ok_or_else(|| {
            k::UsageBadChrome {
                option: name.to_owned(),
                value: given.into_owned(),
            }
            .text()
        })
}

/// The number of a model, for every view to be framed on.
pub(super) fn subject(name: &str, given: &OsStr) -> Result<Frame, String> {
    let given = given.to_string_lossy();
    given.trim().parse().map(Frame::Subject).map_err(|_| {
        k::UsageBadFrame {
            option: name.to_owned(),
            value: given.into_owned(),
        }
        .text()
    })
}

/// `<clip>[:<frame>]`, both counted from 0.
pub(super) fn clip(name: &str, given: &OsStr) -> Result<Clip, String> {
    let given = given.to_string_lossy();
    match numbers(&given, ':').as_deref() {
        Some(&[index]) => Ok(Clip { index, frame: 0 }),
        Some(&[index, frame]) => Ok(Clip { index, frame }),
        _ => Err(k::UsageBadClip {
            option: name.to_owned(),
            value: given.into_owned(),
        }
        .text()),
    }
}

/// `straight` or `smooth`, then as much of `:<width>:<opacity>:<dot size>` as is wanted.
pub(super) fn curve_style(name: &str, given: &OsStr) -> Result<CurveStyle, String> {
    let given = given.to_string_lossy();
    let read = || {
        let (shape, rest) = given.split_once(':').unwrap_or((&given, ""));
        let smooth = match shape.trim().to_ascii_lowercase().as_str() {
            "smooth" => true,
            "straight" => false,
            _ => return None,
        };
        let numbers: Vec<f32> = match rest {
            "" => Vec::new(),
            rest => numbers(rest, ':')?,
        };
        let usable = numbers.len() <= 3
            && numbers
                .iter()
                .all(|number| number.is_finite() && *number >= 0.0);
        usable.then(|| CurveStyle {
            smooth,
            width: numbers.first().copied(),
            opacity: numbers.get(1).copied(),
            dot_size: numbers.get(2).copied(),
        })
    };
    read().ok_or_else(|| {
        k::UsageBadCurveStyle {
            option: name.to_owned(),
            value: given.clone().into_owned(),
        }
        .text()
    })
}

/// A size or a density: a number above 0.
pub(super) fn above_zero(name: &str, given: &OsStr) -> Result<f32, String> {
    let given = given.to_string_lossy();
    given
        .trim()
        .parse()
        .ok()
        .filter(|number: &f32| number.is_finite() && *number > 0.0)
        .ok_or_else(|| {
            k::UsageNotAboveZero {
                option: name.to_owned(),
                value: given.into_owned(),
            }
            .text()
        })
}

/// What the pictures' files start with, which is a name and not a place.
pub(super) fn file_name(name: &str, given: &OsStr) -> Result<String, String> {
    let text = plain(name, given)?;
    if text.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
        return Err(k::UsageBadName {
            option: name.to_owned(),
            value: text,
        }
        .text());
    }
    Ok(text)
}

/// Names, separated by commas.
pub(super) fn names(_: &str, given: &OsStr) -> Result<Vec<String>, String> {
    Ok(listed(&given.to_string_lossy())
        .map(str::to_owned)
        .collect())
}

/// Files, separated by commas.
pub(super) fn files(name: &str, given: &OsStr) -> Result<Vec<PathBuf>, String> {
    Ok(names(name, given)?.into_iter().map(PathBuf::from).collect())
}

/// `--colliders`: which parts are drawn as their edges.
#[derive(Debug, Clone, Default)]
pub(crate) enum Colliders {
    /// The ones with the names every engine and tool gives them.
    #[default]
    Usual,
    None,
    Named(Vec<String>),
}

/// `*_hull,UCX_*`, or `none`.
pub(super) fn colliders(name: &str, given: &OsStr) -> Result<Colliders, String> {
    let names = names(name, given)?;
    if matches!(&names[..], [only] if only.eq_ignore_ascii_case(NONE)) {
        return Ok(Colliders::None);
    }
    if let Some(wrong) = names.iter().find(|name| GlobSet::new([name]).is_err()) {
        return Err(k::UsageBadPattern {
            option: name.to_owned(),
            value: wrong.clone(),
        }
        .text());
    }
    Ok(Colliders::Named(names))
}
