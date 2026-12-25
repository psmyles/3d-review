//! `--help`: what the tables of commands and options say, laid out for a terminal.

use review_localization::{Key, tr};

use super::options::Spec;
use super::{Entry, HELP, VERSION};
use crate::keys::cli as k;

/// The widest line. A terminal is 80 columns or more, and one that is exactly as
/// wide as the line wraps it, leaving an empty line after it.
const WIDTH: usize = 79;

/// The widest a name can be and still have its explanation beside it. A wider one
/// has it on the lines below.
const NAME: usize = 24;

/// `--help` for `command`, or the program's own when there is none.
pub(crate) fn help(command: Option<&Entry>, commands: &[Entry]) -> String {
    let show_help = (HELP.to_owned(), tr(k::HELP_OPTION_HELP).into_owned());
    let mut page = Page::default();
    match command {
        None => {
            page.text(&tr(k::HELP_ABOUT));
            page.heading(&tr(k::HELP_USAGE));
            page.lines.push(format!("  {}", tr(k::HELP_USAGE_MAIN)));
            page.heading(&tr(k::HELP_COMMANDS));
            let commands = commands
                .iter()
                .map(|command| (command.word.to_owned(), tr(command.summary).into_owned()));
            page.tables(vec![(None, commands.collect())]);
            page.lines.push(String::new());
            page.text(&tr(k::HELP_MORE));
            let version = (VERSION.to_owned(), tr(k::HELP_OPTION_VERSION).into_owned());
            page.tables(vec![(Some(k::HELP_OPTIONS), vec![show_help, version])]);
        }
        Some(command) => {
            page.text(&tr(command.summary));
            page.heading(&tr(k::HELP_USAGE));
            for usage in command.usage {
                page.lines.push(format!("  {}", tr(*usage)));
            }
            if let Some(words) = command.words {
                page.lines.push(String::new());
                page.text(&tr(words));
            }
            let mut tables: Vec<(Option<Key>, Vec<Row>)> = (command.groups)()
                .into_iter()
                .map(|(heading, specs)| (Some(heading), specs.iter().map(row).collect()))
                .collect();
            if let Some((_, last)) = tables.last_mut() {
                last.push(show_help);
            }
            let more = (command.tables)().into_iter();
            tables.extend(more.map(|(heading, rows)| (Some(heading), rows)));
            page.tables(tables);
        }
    }
    page.lines.join("\n")
}

/// A name, and what it is.
pub(crate) type Row = (String, String);

/// Rows, and what they are headed with.
pub(crate) type Table = (Key, Vec<Row>);

/// An option as `--help` lists it: `--out <folder>`, `--hierarchy rebuild|flat`.
fn row(spec: &Spec) -> Row {
    let name = match &spec.takes {
        Some(takes) => format!("{} {takes}", spec.name),
        None => spec.name.to_owned(),
    };
    (name, tr(spec.help).into_owned())
}

#[derive(Default)]
struct Page {
    lines: Vec<String>,
}

impl Page {
    fn text(&mut self, text: &str) {
        self.lines.extend(wrapped(text, WIDTH));
    }

    /// A heading, with an empty line before it.
    fn heading(&mut self, text: &str) {
        self.lines.push(String::new());
        self.text(text);
    }

    /// Lists of names and what they are, each under its heading, the explanations
    /// lined up across all of them.
    fn tables(&mut self, tables: Vec<(Option<Key>, Vec<Row>)>) {
        let name = tables
            .iter()
            .flat_map(|(_, rows)| rows)
            .map(|(name, _)| name.chars().count())
            .filter(|&width| width <= NAME)
            .max()
            .unwrap_or(0);
        let indent = name + 4;
        for (heading, rows) in tables {
            if let Some(heading) = heading {
                self.heading(&tr(heading));
            }
            for (left, right) in rows {
                let mut right = wrapped(&right, WIDTH - indent).into_iter();
                if left.chars().count() <= name {
                    let first = right.next().unwrap_or_default();
                    self.lines.push(format!("  {left:<name$}  {first}"));
                } else {
                    self.lines.push(format!("  {left}"));
                }
                self.lines
                    .extend(right.map(|line| format!("{:indent$}{line}", "")));
            }
        }
    }
}

/// `text` in lines of at most `width` characters, broken between words.
fn wrapped(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().expect("there is always a line");
        let after = line.chars().count() + 1 + word.chars().count();
        if line.is_empty() {
            line.push_str(word);
        } else if after <= width {
            line.push(' ');
            line.push_str(word);
        } else {
            lines.push(word.to_owned());
        }
    }
    lines
}
