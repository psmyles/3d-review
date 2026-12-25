//! A command's options, each written down once.
//!
//! [`options!`] makes a group of them: a struct with a field for each, and beside
//! the field the entry that says what the option is called, what it takes and what
//! `--help` says of it. Reading a line, listing the options and wording a refusal
//! all go by that entry, and a field nothing reads does not build - so an option is
//! never listed and not accepted, nor accepted and ignored.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use review_localization::{Key, tr};

use crate::keys::cli as k;

/// Turns what an option was given into what the command works with, or says why it
/// cannot. The option's name comes with it, for that refusal.
type Reader<T> = fn(&str, &OsStr) -> Result<T, String>;

/// What an option takes after its name.
pub(crate) struct Takes<T: 'static> {
    /// What the option means by itself, when it takes nothing.
    alone: Option<T>,
    /// The words it takes, whatever their case, each with its meaning.
    words: &'static [(&'static str, T)],
    /// Any other value: what `--help` calls it, and what reads it.
    value: Option<(Key, Reader<T>)>,
    /// Whether it names a file the run writes its account of itself to.
    output: bool,
    /// What parts the items of a list that goes on when the option is given again.
    separator: Option<&'static str>,
}

/// Nothing: writing the option switches it on.
pub(crate) const fn nothing() -> Takes<bool> {
    Takes {
        alone: Some(true),
        words: &[],
        value: None,
        output: false,
        separator: None,
    }
}

/// One of `words`.
pub(crate) const fn word<T>(words: &'static [(&'static str, T)]) -> Takes<T> {
    Takes {
        alone: None,
        words,
        value: None,
        output: false,
        separator: None,
    }
}

/// A value, `name`d in `--help`: `<folder>`.
pub(crate) const fn value<T>(name: Key, read: Reader<T>) -> Takes<T> {
    word_or(&[], name, read)
}

/// One of `words`, or else a value: `--profile unity`, or a file.
pub(crate) const fn word_or<T>(
    words: &'static [(&'static str, T)],
    name: Key,
    read: Reader<T>,
) -> Takes<T> {
    Takes {
        alone: None,
        words,
        value: Some((name, read)),
        output: false,
        separator: None,
    }
}

/// A list with `separator` between its items, `name`d in `--help`. Given more than once
/// it is one list: whoever writes `--look wire --look matte` wants both.
pub(crate) const fn list<T>(separator: &'static str, name: Key, read: Reader<T>) -> Takes<T> {
    Takes {
        alone: None,
        words: &[],
        value: Some((name, read)),
        output: false,
        separator: Some(separator),
    }
}

/// A file the run writes its account of itself to. One an earlier run left there is
/// taken away even when the line is refused, so nobody reads it as this run's.
pub(crate) const fn output(name: Key) -> Takes<PathBuf> {
    Takes {
        alone: None,
        words: &[],
        value: Some((name, super::values::path)),
        output: true,
        separator: None,
    }
}

impl<T: Clone> Takes<T> {
    pub(crate) fn spec(&self, name: &'static str, help: Key) -> Spec {
        let words = self.words.iter().map(|(word, _)| (*word).to_owned());
        let value = self.value.map(|(name, _)| format!("<{}>", tr(name)));
        Spec {
            name,
            takes: self
                .alone
                .is_none()
                .then(|| words.chain(value).collect::<Vec<_>>().join("|")),
            output: self.output,
            separator: self.separator,
            help,
        }
    }

    /// What `given` means for the option called `name`.
    pub(crate) fn read(&self, name: &str, given: &OsStr) -> Result<T, String> {
        if let Some(alone) = &self.alone {
            return Ok(alone.clone());
        }
        let text = given.to_string_lossy();
        let text = text.trim();
        let meant = self
            .words
            .iter()
            .find(|(word, _)| text.eq_ignore_ascii_case(word));
        match (meant, self.value) {
            (Some((_, meaning)), _) => Ok(meaning.clone()),
            (None, Some((_, read))) => read(name, given),
            (None, None) => Err(bad_choice(
                name,
                self.words.iter().map(|(word, _)| *word),
                text,
            )),
        }
    }
}

/// Why `given` is none of the `words` that `name` takes.
pub(crate) fn bad_choice<'a>(
    name: &str,
    words: impl IntoIterator<Item = &'a str>,
    given: &str,
) -> String {
    k::UsageBadChoice {
        option: name.to_owned(),
        choices: words.into_iter().collect::<Vec<_>>().join("|"),
        value: given.to_owned(),
    }
    .text()
}

/// An option as the parser and `--help` see it, whatever it is read into.
pub(crate) struct Spec {
    pub(crate) name: &'static str,
    /// What it takes, as `--help` writes it (`<folder>`, `rebuild|flat`), or `None`
    /// when that is nothing.
    pub(crate) takes: Option<String>,
    /// Whether it names a file the run writes its account of itself to.
    pub(crate) output: bool,
    /// What parts the items of a list that goes on when the option is given again.
    separator: Option<&'static str>,
    pub(crate) help: Key,
}

/// A group of options, as [`options!`] makes one.
pub(crate) trait Options {
    /// What `--help` heads the group with.
    fn heading(&self) -> Key;

    /// Every option of the group, in the order `--help` lists them.
    fn specs(&self) -> Vec<Spec>;

    /// Take `given` for the option called `name`, which is one of [`Self::specs`].
    fn set(&mut self, name: &str, given: &OsStr) -> Result<(), String>;
}

/// A group of options: a struct with a field for each, one entry an option.
///
/// ```ignore
/// options! {
///     /// What the group is.
///     pub(crate) struct Group(k::HELP_GROUP) {
///         /// What the option is, for whoever reads the code.
///         field: Type = "--name", what_it_takes, k::HELP_OPTION_NAME;
///     }
/// }
/// ```
///
/// A field is of the type its option is read into, and holds that type's default
/// when the option is left out; or an `Option` of it, where being left out is a case
/// of its own.
macro_rules! options {
    (
        $(#[$about:meta])*
        $visible:vis struct $group:ident($heading:expr) {
            $(
                $(#[$doc:meta])*
                $field:ident: $type:ty = $name:literal, $takes:expr, $help:expr;
            )*
        }
    ) => {
        $(#[$about])*
        #[derive(Debug, Clone, Default)]
        $visible struct $group {
            $($(#[$doc])* $visible $field: $type,)*
        }

        impl $crate::args::options::Options for $group {
            fn heading(&self) -> review_localization::Key {
                $heading
            }

            fn specs(&self) -> Vec<$crate::args::options::Spec> {
                vec![$($takes.spec($name, $help),)*]
            }

            // The group is made anew rather than written to, since a field that is
            // written to counts as used: made anew, one that nothing reads is
            // unused, and an unused field does not build.
            #[allow(clippy::needless_update, reason = "a group can be a single option")]
            fn set(&mut self, name: &str, given: &std::ffi::OsStr) -> Result<(), String> {
                *self = match name {
                    $($name => {
                        let $field = $takes.read($name, given)?.into();
                        Self { $field, ..std::mem::take(self) }
                    })*
                    _ => unreachable!("only an option of the group is set on it"),
                };
                Ok(())
            }
        }
    };
}
pub(crate) use options;

/// What a line gave, beside the values its options were read into.
#[derive(Debug)]
pub(crate) struct Line {
    /// What is no option: the models, for most commands.
    pub(crate) words: Vec<PathBuf>,
    /// The options it gave a value, or switched on.
    given: Vec<&'static str>,
}

impl Line {
    /// Whether it gave `option`, which it did not when the value was empty.
    pub(crate) fn gives(&self, option: &str) -> bool {
        self.given.contains(&option)
    }

    /// Refuse the first of `needs` that the line gave for nothing: an option, what it
    /// has nothing to act on without, and whether that is there. An option that is
    /// taken and then does nothing reads as one that does not work.
    pub(crate) fn has_use_for(&self, needs: &[(&str, &str, bool)]) -> Result<(), String> {
        let idle = needs
            .iter()
            .find(|(option, _, there)| !there && self.gives(option));
        idle.map_or(Ok(()), |(option, needed, _)| {
            Err(does_nothing(option, needed))
        })
    }
}

/// What is said of an option that does nothing here, for want of `needed`.
pub(crate) fn does_nothing(option: &str, needed: &str) -> String {
    k::UsageIdle {
        option: option.to_owned(),
        needed: needed.to_owned(),
    }
    .text()
}

/// What an option needs when either of two will do.
pub(crate) fn either(one: &str, other: &str) -> String {
    k::UsageEither {
        one: one.to_owned(),
        other: other.to_owned(),
    }
    .text()
}

/// Read `args` into `groups`, the last one of an option winning unless it is a [`list`].
/// `unknown` says what is wrong with an option none of the groups has.
pub(crate) fn read(
    args: impl IntoIterator<Item = OsString>,
    groups: &mut [&mut dyn Options],
    unknown: &dyn Fn(&str) -> String,
) -> Result<Line, String> {
    let mut line = Line {
        words: Vec::new(),
        given: Vec::new(),
    };
    // What each list was given so far.
    let mut lists: Vec<(&'static str, OsString)> = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let shown = arg.to_string_lossy();
        if shown == "--" {
            line.words.extend(
                args.by_ref()
                    .filter(|arg| !arg.is_empty())
                    .map(PathBuf::from),
            );
            break;
        }
        if !shown.starts_with('-') {
            if !arg.is_empty() {
                line.words.push(PathBuf::from(arg));
            }
            continue;
        }
        let (name, inline) = match split_inline(&arg) {
            Some((name, value)) => (name, Some(value)),
            None => (shown.into_owned(), None),
        };
        let found = groups.iter_mut().find_map(|group| {
            let spec = group.specs().into_iter().find(|spec| spec.name == name)?;
            Some((group, spec))
        });
        let Some((group, spec)) = found else {
            return Err(unknown(&name));
        };
        let given = match (spec.takes.is_some(), inline) {
            (false, Some(_)) => return Err(k::usage_takes_no_value(name)),
            (false, None) => OsString::new(),
            (true, Some(value)) => value,
            // The next argument, unless it is another option: `--out --recurse` is
            // a value someone forgot, not a folder called "--recurse" (that one is
            // written `--out=--recurse`).
            (true, None) => match args.next() {
                Some(value) if !value.to_string_lossy().starts_with("--") => value,
                _ => return Err(k::usage_needs_value(name)),
            },
        };
        // An empty value is the option left out.
        if spec.takes.is_some() && given.to_string_lossy().trim().is_empty() {
            continue;
        }
        line.given.push(spec.name);
        let Some(separator) = spec.separator else {
            group.set(spec.name, &given)?;
            continue;
        };
        match lists.iter_mut().find(|(name, _)| *name == spec.name) {
            Some((_, list)) => {
                list.push(separator);
                list.push(given);
                group.set(spec.name, list)?;
            }
            None => {
                group.set(spec.name, &given)?;
                lists.push((spec.name, given));
            }
        }
    }
    Ok(line)
}

/// The file a command line names with `option` (`--report`, `--results`), read
/// leniently - for a line that was refused, so a file an earlier run left at that
/// path can still be taken away. The last one before any `--` wins, and an empty
/// value is the option left out, as when the line is accepted.
pub(crate) fn named_file(args: &[OsString], option: &str) -> Option<PathBuf> {
    let mut found = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--" {
            break;
        }
        let value = match split_inline(arg) {
            Some((name, value)) if name == option => Some(value),
            Some(_) => continue,
            None if arg == option => args
                .next()
                .filter(|value| !value.to_string_lossy().starts_with("--"))
                .cloned(),
            None => continue,
        };
        found = value
            .filter(|value| !value.to_string_lossy().trim().is_empty())
            .map(PathBuf::from)
            .or(found);
    }
    found
}

/// `--name=value` split at its first `=`, or `None` when there is none.
///
/// Split on the argument as the OS handed it over, not on a lossy reading of
/// it: a value is often a path, and one that is not valid Unicode must arrive
/// exactly as it does after a space (`--out <path>`), not with its odd bytes
/// replaced. The name is the option's, plain ASCII when it is one at all.
fn split_inline(arg: &OsStr) -> Option<(String, OsString)> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        let wide: Vec<u16> = arg.encode_wide().collect();
        let at = wide.iter().position(|&unit| unit == u16::from(b'='))?;
        Some((
            String::from_utf16_lossy(&wide[..at]),
            OsString::from_wide(&wide[at + 1..]),
        ))
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let bytes = arg.as_bytes();
        let at = bytes.iter().position(|&byte| byte == b'=')?;
        Some((
            String::from_utf8_lossy(&bytes[..at]).into_owned(),
            OsStr::from_bytes(&bytes[at + 1..]).to_os_string(),
        ))
    }
    #[cfg(not(any(windows, unix)))]
    {
        let text = arg.to_string_lossy();
        let (name, value) = text.split_once('=')?;
        Some((name.to_owned(), OsString::from(value)))
    }
}
