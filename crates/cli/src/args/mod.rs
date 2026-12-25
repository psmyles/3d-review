//! The command line: what `review3d-cli` was asked to do, or why it cannot tell.
//!
//! A command is a type: its word, what `--help` says of it, its groups of options
//! and what it does ([`Command`]). One that works on models says only what is its
//! own ([`ModelCommand`]), and gets the models, the report, the progress bar and the
//! exit status with it ([`OverModels`]). [`COMMANDS`] lists them all, and parsing,
//! `--help` and what a wrong line is told are worked out from that table and from
//! each option's one entry ([`options!`]), so none of them can disagree.
//!
//! Parsing is all or nothing: a command line with one thing wrong in it runs
//! nothing (exit status 2), because a batch that starts on a misread option can
//! write a folder full of the wrong files.
//!
//! Two rules make it easy to drive from a tool that fills a command line in
//! from a form:
//!
//! * an empty value is the same as leaving the option out, so a setting nobody
//!   filled in can still be passed (`--preset ""`);
//! * a list is one value, separated by commas (`--lods 0.5,0.25`), which is how
//!   a multiple choice arrives.

pub(crate) mod help;
pub(crate) mod options;
pub(crate) mod values;

use std::ffi::OsString;
use std::path::PathBuf;

use review_batch::Common;
use review_batch::console::{self, BarMode};
use review_batch::inputs::Ending;
use review_batch::run::{self, Exit, Run};
use review_localization::{Key, tr};

use self::help::Table;
use self::options::{Line, Options, Spec, nothing, options, output, value, word};
use self::values::path;
use crate::audit::Check;
use crate::info::Info;
use crate::keys::cli as k;
use crate::optimize::Optimize;
use crate::render::Render;
use crate::rules::Rules;

/// The program's name, as a command line names it.
pub(crate) const PROGRAM: &str = "review3d-cli";

const HELP: &str = "--help";
const HELP_LETTER: &str = "-h";
const VERSION: &str = "--version";

/// Every command, in the order `--help` lists them.
const COMMANDS: &[Entry] = &[
    Entry::of::<OverModels<Optimize>>(),
    Entry::of::<OverModels<Check>>(),
    Entry::of::<OverModels<Info>>(),
    Entry::of::<OverModels<Render>>(),
    Entry::of::<Rules>(),
];

/// What a command went by before, beside its word now. The old one still runs it,
/// since what calls it (a script, Launcher's add-on) is updated on its own.
const OLD_WORDS: &[(&str, &str)] = &[("audit", OverModels::<Check>::WORD)];

/// A command, read off a line into the type that implements this.
pub(crate) trait Command: Default + 'static {
    /// The word that runs it.
    const WORD: &'static str;
    const SUMMARY: Key;
    /// How it is written, a line for each form it has.
    const USAGE: &'static [Key];
    /// What `--help` says of what is given beside the options.
    const WORDS: Option<Key> = None;

    /// Its groups of options, in the order `--help` lists them.
    fn groups(&mut self) -> Vec<&mut dyn Options>;

    /// What else `--help` lists, after the options.
    fn tables() -> Vec<Table> {
        Vec::new()
    }

    /// Take what the line gives beside the options, and say what is missing from it
    /// or does not go together.
    fn check(&mut self, line: Line) -> Result<(), String>;

    fn run(self) -> Exit;
}

/// What a command that works on models is, apart from what every such command is.
pub(crate) trait ModelCommand: Default + 'static {
    const WORD: &'static str;
    const SUMMARY: Key;
    const USAGE: &'static [Key];
    /// The line that says a model did not work, from the model and the problem.
    const FAILED: fn(String, String) -> String;
    /// What it takes behind a model's name, if anything.
    const ENDING: Option<Ending> = None;

    /// The options of its own.
    fn groups(&mut self) -> Vec<&mut dyn Options> {
        Vec::new()
    }

    /// What else `--help` lists, after the options.
    fn tables() -> Vec<Table> {
        Vec::new()
    }

    /// Whether one of its options names the models, so that the line need not.
    fn names_models(&self) -> bool {
        false
    }

    /// Say what is missing from its options, does not go together, or is given for
    /// nothing ([`Line::has_use_for`]). `models` is whether the line gives any, or a
    /// list of them.
    fn check(&self, _line: &Line, _models: bool) -> Result<(), String> {
        Ok(())
    }

    /// Do it: whether it came to what was asked, beyond every model having worked;
    /// or why no model could be worked on.
    fn run(&self, common: &Common, run: &mut Run) -> Result<bool, String>;
}

options! {
    /// What every command that works on models takes.
    pub(crate) struct ModelOptions(k::HELP_GROUP_MODELS) {
        /// A file listing more models and folders.
        files_from: Option<PathBuf> =
            "--files-from", value(k::HELP_VALUE_FILE, path), k::HELP_OPTION_FILES_FROM;
        recurse: bool = "--recurse", nothing(), k::HELP_OPTION_RECURSE;
        report: Option<PathBuf> =
            "--report", output(k::HELP_VALUE_FILE), k::HELP_OPTION_REPORT;
        progress_bar: BarMode =
            "--progress-bar",
            word(&[("auto", BarMode::Auto), ("on", BarMode::On), ("off", BarMode::Off)]),
            k::HELP_OPTION_PROGRESS_BAR;
    }
}

/// A command that works on models, with what every such command takes and does.
#[derive(Debug, Default)]
pub(crate) struct OverModels<C> {
    pub(crate) own: C,
    options: ModelOptions,
    /// The models and folders on the line.
    pub(crate) inputs: Vec<PathBuf>,
}

impl<C: ModelCommand> OverModels<C> {
    /// The command's own part, and what it shares with the others.
    fn split(self) -> (C, Common) {
        let common = Common {
            inputs: self.inputs,
            files_from: self.options.files_from,
            ending: C::ENDING,
            recurse: self.options.recurse,
            report: self.options.report,
            progress_bar: self.options.progress_bar,
        };
        (self.own, common)
    }
}

impl<C: ModelCommand> Command for OverModels<C> {
    const WORD: &'static str = C::WORD;
    const SUMMARY: Key = C::SUMMARY;
    const USAGE: &'static [Key] = C::USAGE;
    const WORDS: Option<Key> = Some(k::HELP_MODELS);

    fn groups(&mut self) -> Vec<&mut dyn Options> {
        let mut groups = self.own.groups();
        groups.push(&mut self.options);
        groups
    }

    fn tables() -> Vec<Table> {
        C::tables()
    }

    fn check(&mut self, line: Line) -> Result<(), String> {
        // A list that turns out to name none is a run with nothing to do rather than
        // a mistake, so naming the list is enough here.
        let models = !line.words.is_empty() || self.options.files_from.is_some();
        if !models && !self.own.names_models() {
            return Err(tr(k::USAGE_NO_MODELS).into_owned());
        }
        if let Some(ending) = C::ENDING {
            line.words
                .iter()
                .try_for_each(|input| ending.check(input))?;
        }
        self.own.check(&line, models)?;
        self.inputs = line.words;
        Ok(())
    }

    fn run(self) -> Exit {
        let (own, common) = self.split();
        let command = run::Command {
            word: C::WORD,
            failed: C::FAILED,
        };
        let mut run = Run::start(&common, crate::generator(), command);
        let worked = own.run(&common, &mut run).unwrap_or_else(|problem| {
            run.stop(problem);
            false
        });
        run.finish(worked)
    }
}

/// A command as the table holds it: what there is to know of its type without it.
pub(crate) struct Entry {
    word: &'static str,
    summary: Key,
    usage: &'static [Key],
    words: Option<Key>,
    groups: fn() -> Vec<(Key, Vec<Spec>)>,
    tables: fn() -> Vec<Table>,
    read: fn(Vec<OsString>) -> Result<Work, String>,
}

/// A command read off a line, ready to run.
type Work = Box<dyn FnOnce() -> Exit>;

impl Entry {
    const fn of<C: Command>() -> Self {
        Self {
            word: C::WORD,
            summary: C::SUMMARY,
            usage: C::USAGE,
            words: C::WORDS,
            groups: groups::<C>,
            tables: C::tables,
            read: |args| {
                let command = read::<C>(args)?;
                Ok(Box::new(move || command.run()))
            },
        }
    }

    fn takes(&self, option: &str) -> bool {
        (self.groups)()
            .iter()
            .any(|(_, specs)| specs.iter().any(|spec| spec.name == option))
    }
}

fn groups<C: Command>() -> Vec<(Key, Vec<Spec>)> {
    C::default()
        .groups()
        .iter()
        .map(|group| (group.heading(), group.specs()))
        .collect()
}

fn read<C: Command>(args: Vec<OsString>) -> Result<C, String> {
    let mut command = C::default();
    let line = options::read(args, &mut command.groups(), &|option| {
        no_such_option(option, C::WORD)
    })?;
    command.check(line)?;
    Ok(command)
}

/// What the command line asked for.
pub(crate) enum Parsed {
    Version,
    /// `--help`: the text.
    Help(String),
    Run(Work),
}

/// A command line `review3d-cli` cannot follow. Nothing has run.
#[derive(Debug)]
pub(crate) struct Refused {
    pub(crate) message: String,
    /// The command whose `--help` says what it takes.
    command: Option<&'static str>,
}

impl Refused {
    /// Where to read what the command takes.
    pub(crate) fn hint(&self) -> String {
        k::usage_hint(match self.command {
            Some(command) => format!("{PROGRAM} {command} {HELP}"),
            None => format!("{PROGRAM} {HELP}"),
        })
    }
}

/// Read the arguments after the program's name.
pub(crate) fn parse(args: &[OsString]) -> Result<Parsed, Refused> {
    let refused = |message| Refused {
        message,
        command: None,
    };
    let Some((first, rest)) = args.split_first() else {
        return Err(refused(k::usage_no_command(all_commands())));
    };
    let first = first.to_string_lossy();
    if [VERSION, HELP, HELP_LETTER].contains(&first.as_ref()) {
        return match rest.first() {
            Some(extra) => Err(refused(k::usage_unknown_option(
                extra.to_string_lossy().into_owned(),
            ))),
            None if first == VERSION => Ok(Parsed::Version),
            None => Ok(Parsed::Help(help::help(None, COMMANDS))),
        };
    }
    let renamed = OLD_WORDS.iter().find(|(old, _)| *old == first);
    let word = renamed.map_or(first.as_ref(), |(_, word)| *word);
    let Some(command) = COMMANDS.iter().find(|command| command.word == word) else {
        return Err(refused(if first.starts_with('-') {
            k::usage_unknown_option(first.into_owned())
        } else {
            k::UsageUnknownCommand {
                command: first.into_owned(),
                commands: all_commands(),
            }
            .text()
        }));
    };
    // A help request anywhere wins over everything else on the line, mistakes
    // included: it is what someone with a mistake on the line is looking for.
    let asks_for_help = rest
        .iter()
        .take_while(|arg| *arg != "--")
        .any(|arg| arg == HELP || arg == HELP_LETTER);
    if asks_for_help {
        return Ok(Parsed::Help(help::help(Some(command), COMMANDS)));
    }
    let work = (command.read)(rest.to_vec()).map_err(|message| Refused {
        message,
        command: Some(command.word),
    })?;
    Ok(Parsed::Run(match renamed {
        None => work,
        Some((old, word)) => Box::new(move || {
            let old = (*old).to_owned();
            let word = (*word).to_owned();
            console::warn(&k::OldCommand { old, word }.text());
            work()
        }),
    }))
}

/// The files `args` name for a run to write its account to, whatever else is wrong
/// with the line.
pub(crate) fn output_files(args: &[OsString]) -> Vec<PathBuf> {
    let specs = COMMANDS.iter().flat_map(|command| (command.groups)());
    let mut outputs: Vec<&str> = specs
        .flat_map(|(_, specs)| specs)
        .filter(|spec| spec.output)
        .map(|spec| spec.name)
        .collect();
    outputs.sort_unstable();
    outputs.dedup();
    outputs
        .into_iter()
        .filter_map(|option| options::named_file(args, option))
        .collect()
}

/// Whether `command` takes `option`.
pub(crate) fn takes(command: &str, option: &str) -> bool {
    COMMANDS
        .iter()
        .any(|entry| entry.word == command && entry.takes(option))
}

/// Why `command` does not take `option`: it is another command's, or nobody's.
pub(crate) fn no_such_option(option: &str, command: &str) -> String {
    let whose: Vec<&str> = COMMANDS
        .iter()
        .filter(|entry| entry.takes(option))
        .map(|entry| entry.word)
        .collect();
    if whose.is_empty() {
        return k::usage_unknown_option(option.to_owned());
    }
    k::UsageOptionElsewhere {
        option: option.to_owned(),
        commands: in_words(&whose),
        command: command.to_owned(),
    }
    .text()
}

fn all_commands() -> String {
    let words: Vec<&str> = COMMANDS.iter().map(|command| command.word).collect();
    in_words(&words)
}

/// `optimize, check and info`.
fn in_words(words: &[&str]) -> String {
    match words {
        [] => String::new(),
        [only] => (*only).to_owned(),
        [most @ .., last] => k::UsageList {
            most: most.join(", "),
            last: (*last).to_owned(),
        }
        .text(),
    }
}

/// Read `line`, the words after a command's own, as [`parse`] would.
#[cfg(test)]
pub(crate) fn read_line<C: Command>(line: &str) -> Result<C, String> {
    read(line.split_whitespace().map(OsString::from).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<OsString> {
        line.split_whitespace().map(OsString::from).collect()
    }

    /// `--help` as `line` asks for it.
    fn help(line: &str) -> String {
        match parse(&words(line)) {
            Ok(Parsed::Help(text)) => text,
            _ => panic!("{line} is no help request"),
        }
    }

    fn refusal(line: &str) -> String {
        match parse(&words(line)) {
            Err(refused) => refused.message,
            Ok(_) => panic!("{line:?} was accepted"),
        }
    }

    #[test]
    fn values_may_follow_an_equals_sign_and_the_last_one_wins() {
        let info: OverModels<Info> =
            read_line("a.fbx --report=first.json --progress-bar=on --report last.json --recurse")
                .expect("a line");
        assert_eq!(info.options.report, Some(PathBuf::from("last.json")));
        assert_eq!(info.options.progress_bar, BarMode::On);
        assert!(info.options.recurse);
    }

    #[test]
    fn an_empty_value_is_the_option_left_out() {
        let line = ["a.fbx", "--files-from", "list.txt", "--files-from", ""];
        let line = line.into_iter().chain(["--report", "", "--progress-bar= "]);
        let info: OverModels<Info> = read(line.map(OsString::from).collect()).expect("a line");
        assert_eq!(info.options.report, None);
        assert_eq!(info.options.progress_bar, BarMode::Auto);
        assert_eq!(
            info.options.files_from,
            Some(PathBuf::from("list.txt")),
            "the one that was given"
        );
    }

    #[test]
    fn a_list_of_files_stands_in_for_the_models() {
        let info: OverModels<Info> = read_line("--files-from list.txt").expect("a line");
        assert!(info.inputs.is_empty());
        assert_eq!(info.options.files_from, Some(PathBuf::from("list.txt")));
        let info: OverModels<Info> = read_line("a.fbx --files-from list.txt").expect("a line");
        assert_eq!(info.inputs, [PathBuf::from("a.fbx")]);
    }

    #[test]
    fn everything_after_a_double_dash_is_a_model() {
        let info: OverModels<Info> = read_line("-- --odd.fbx --help").expect("a line");
        assert_eq!(info.inputs, ["--odd.fbx", "--help"].map(PathBuf::from));
    }

    /// What a line gets wrong refuses it whole, whichever command it is for.
    #[test]
    fn what_the_command_line_gets_wrong_is_refused() {
        for line in [
            "",
            "optimise a.fbx",
            "--frobnicate",
            "--version extra",
            "optimize a.fbx --out",
            "optimize a.fbx --out --recurse",
            "optimize a.fbx --out out",
            "optimize a.fbx --lods 0.5",
            "optimize --out o --lods 0.5",
            "optimize a.fbx --out o --lods 2",
            "optimize a.fbx --out o --lods 0.5,x",
            "optimize a.fbx --out o --lods ,",
            "optimize a.fbx --out o --lods 0.9,0.8,0.7,0.6,0.5,0.4,0.3,0.2,0.1",
            "optimize a.fbx --out o --lods none",
            "optimize a.fbx --out o --reduce 0t",
            "optimize a.fbx --out o --reduce 1.5t",
            "optimize a.fbx --out o --reduce t",
            "optimize a.fbx --out o --lods 750t,-3t",
            "optimize a.fbx --out o --reduce 0",
            "optimize a.fbx --out o --reduce 0.5 --packaging both",
            "optimize a.fbx --out o --reduce 0.5 --recurse=yes",
            "optimize a.fbx --out o --reduce 0.5 --target-error 2",
            "optimize a.fbx --out o --reduce 0.5 --target-error x",
            "optimize a.fbx --out o --reduce 0.5 --simplifier fast",
            "optimize a.fbx --out o --reduce 0.5 --max-distance 0",
            "optimize a.fbx --out o --lods 0.5 --results r.json",
            "optimize a.fbx --out o --jobs list.txt",
            "check a.fbx --out o",
            "check a.fbx --fail-on errors",
            "check a.fbx --rules r.json --profile unity",
            "check --staged a.fbx",
            "check --staged --files-from list.txt",
            "check",
            "render a.fbx",
            "render --out o",
            "render a.fbx --out o --look shiny",
            "render a.fbx --out o --views iso;sideways",
            "render a.fbx --out o --views 30",
            "render a.fbx --out o --views 30,-20,1,0.5",
            "render a.fbx --out o --size 800",
            "render a.fbx --out o --size 9x9",
            "render a.fbx --out o --frame second",
            "render a.fbx --out o --chrome 1,2,3",
            "render a.fbx --out o --chrome 400,0,400,0",
            "render a.fbx --out o --background grey",
            "render a.fbx --out o --index c",
            "render a.fbx --out o --uv-density 0",
            "render a.fbx --out o --checker-square nan",
            "render a.fbx --out o --clip first",
            "render a.fbx --out o --curves",
            "render a.fbx --out o --clip 0 --curves --curve-style wavy",
            "render a.fbx --out o --colliders [x",
            "render a.fbx --out o --name a/b",
            "render a.fbx --no-render --compare",
            "render a.fbx#second --out o",
            "render a.fbx@ --out o",
            "info a.fbx --profile unity",
            "info --staged",
            "info a.fbx --rules r.json",
            "rules",
            "rules lint r.json",
            "rules check",
            "rules check a.json b.json",
            "rules check a.json --rules b.json",
            "rules explain a.fbx",
            "rules explain --rules r.json",
            "rules check r.json --report x.json",
            "rules check r.json --recurse",
            "rules catalog rules.json",
            "rules catalog --rules rules.json",
        ] {
            refusal(line);
        }
    }

    /// A line that names no command, or none there is, is told every command there
    /// is, and an option of another command whose it is.
    #[test]
    fn a_refusal_says_what_there_is() {
        for line in ["", "optimise a.fbx"] {
            let said = refusal(line);
            for command in COMMANDS {
                assert!(said.contains(command.word), "{line:?}: {said}");
            }
        }
        assert_eq!(
            refusal("optimize a.fbx --fail-on error"),
            "--fail-on is an option of check, not of optimize."
        );
        assert_eq!(
            refusal("rules check r.json --recurse"),
            "--recurse is an option of optimize, check, info and render, not of rules."
        );
        assert_eq!(
            refusal("check a.fbx --frobnicate"),
            "There is no option --frobnicate here."
        );
        assert!(
            refusal("optimize a.fbx --out o --reduce 0.5 --hierarchy deep")
                .contains("rebuild|flat, not \"deep\"")
        );
    }

    #[test]
    fn help_wins_and_names_its_command() {
        assert!(help("check --bogus --help").contains("--fail-on"));
        assert!(help("rules explain -h").contains("rules explain"));
        assert!(help("--help").contains("--version"));
        assert!(matches!(parse(&words("--version")), Ok(Parsed::Version)));
        assert_eq!(help("audit --help"), help("check --help"));
    }

    #[test]
    fn help_lists_each_commands_own_options() {
        let optimize = help("optimize --help");
        assert!(optimize.contains("--out <folder>"));
        assert!(optimize.contains("--if-exists fail|skip|replace"));
        assert!(optimize.contains("--lods none|<targets>"));
        assert!(!optimize.contains("--fail-on"));
        let check = help("check --help");
        assert!(check.contains("--profile unity|unreal|generic|<file>"));
        assert!(!check.contains("--out"));
        let render = help("render --help");
        assert!(render.contains("--look <looks>"));
        assert!(
            render.contains("--report <file>"),
            "as every command over models"
        );
        let rules = help("rules --help");
        assert!(rules.contains("--rules <rules.json>"));
        assert!(
            !rules.contains("--report"),
            "a rules command writes no report"
        );
        let main = help("--help");
        for command in COMMANDS {
            assert!(main.contains(&format!("\n  {}", command.word)), "{main}");
        }
    }

    /// The narrowest terminal there is any use planning for is 80 columns wide.
    #[test]
    fn no_line_of_help_is_wider_than_a_terminal() {
        let commands = COMMANDS.iter().map(Some).chain([None]);
        for command in commands {
            for line in help::help(command, COMMANDS).lines() {
                assert!(line.chars().count() < 80, "{line}");
            }
        }
    }

    /// Two options of one name would leave the second unreachable, and one called
    /// `--help` would never be read.
    #[test]
    fn a_commands_options_have_names_of_their_own() {
        for command in COMMANDS {
            let mut names: Vec<&str> = (command.groups)()
                .iter()
                .flat_map(|(_, specs)| specs.iter().map(|spec| spec.name))
                .collect();
            names.push(HELP);
            let count = names.len();
            names.sort_unstable();
            names.dedup();
            assert_eq!(names.len(), count, "{}: {names:?}", command.word);
            assert!(names.iter().all(|name| name.starts_with("--")));
        }
    }

    /// A value after `=` keeps the bytes it was given, as one after a space
    /// does: a path that is not valid Unicode used to arrive with U+FFFD in it.
    #[test]
    fn a_value_after_an_equals_sign_keeps_bytes_that_are_not_unicode() {
        #[cfg(windows)]
        let (inline, value) = {
            use std::os::windows::ffi::OsStringExt;
            let value: Vec<u16> = vec![u16::from(b'o'), 0xD800, u16::from(b'x')];
            let mut inline: Vec<u16> = "--report=".encode_utf16().collect();
            inline.extend(&value);
            (OsString::from_wide(&inline), OsString::from_wide(&value))
        };
        #[cfg(unix)]
        let (inline, value) = {
            use std::os::unix::ffi::OsStringExt;
            (
                OsString::from_vec(b"--report=o\xffx".to_vec()),
                OsString::from_vec(b"o\xffx".to_vec()),
            )
        };
        #[cfg(any(windows, unix))]
        {
            assert!(value.to_str().is_none(), "the value is not Unicode");
            let line = vec![OsString::from("a.fbx"), inline];
            let info: OverModels<Info> = read(line).expect("a line");
            assert_eq!(info.options.report, Some(PathBuf::from(value)));
        }
    }

    #[test]
    fn a_refused_line_still_names_the_files_it_would_have_written() {
        let files = |line: &str| output_files(&words(line));
        let paths = |names: &[&str]| -> Vec<PathBuf> { names.iter().map(PathBuf::from).collect() };
        assert_eq!(
            files("check a.fbx --report r.json --fail-on sometimes"),
            paths(&["r.json"])
        );
        assert_eq!(
            files("check --report=first.json --frobnicate --report=last.json --report="),
            paths(&["last.json"])
        );
        assert_eq!(
            files("check --staged a.fbx --results found.json --report r.json"),
            paths(&["r.json", "found.json"])
        );
        assert_eq!(files("check a.fbx --report --recurse"), paths(&[]));
        assert_eq!(files("info a.fbx -- --report r.json"), paths(&[]));
        assert_eq!(files("info a.fbx --reporting r.json"), paths(&[]));
    }
}
