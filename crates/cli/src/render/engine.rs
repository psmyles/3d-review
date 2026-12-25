//! The render engine as this program runs it: found, started, given its job and
//! listened to (`review_batch::render`).

use std::io::{BufRead, BufReader, Lines, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Command, Stdio};

use review_batch::console;
use review_batch::render::{Event, Job, VERSION};
use review_localization::tr;

use crate::keys::cli as k;

/// The engine, by the one name every build gives it.
const ENGINE: &str = "review3d-render";

/// The render engine beside this binary, if there is one.
///
/// Beside the binary itself, wherever it was started from: the Mac app and the
/// Linux install put a link to it on the PATH, and macOS gives `current_exe` as
/// the link.
pub(super) fn find() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let program = std::fs::canonicalize(&program).unwrap_or(program);
    let name = format!("{ENGINE}{}", std::env::consts::EXE_SUFFIX);
    let path = program.with_file_name(name);
    path.is_file().then_some(path)
}

/// The engine at work on a job.
pub(super) struct Engine {
    child: Child,
    lines: Lines<BufReader<ChildStdout>>,
    /// An event looked at and not yet taken.
    ahead: Option<Event>,
}

impl Engine {
    /// Start `program` on `job`, or say why it won't.
    pub(super) fn start(program: PathBuf, job: &Job) -> Result<Self, String> {
        let failed = |error: std::io::Error| {
            k::RenderEngineFailed {
                engine: program.display().to_string(),
                error: error.to_string(),
            }
            .text()
        };
        let mut child = Command::new(&program)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(failed)?;
        let (mut stdin, stdout) = (
            child.stdin.take().expect("its standard input is a pipe"),
            child.stdout.take().expect("its standard output is a pipe"),
        );
        // An engine that ends without reading it is heard of below, by its silence.
        let _ = serde_json::to_writer(&mut stdin, job).map(|()| stdin.flush());
        drop(stdin);
        let mut engine = Self {
            child,
            lines: BufReader::new(stdout).lines(),
            ahead: None,
        };
        match engine.next() {
            Some(Event::Started { version: VERSION }) => Ok(engine),
            _ => Err(tr(k::RENDER_ENGINE_OF_ANOTHER_VERSION).into_owned()),
        }
    }

    /// What it says next, or `None` once it has ended. Anything else on its output is
    /// some library's, and goes where its log goes.
    pub(super) fn next(&mut self) -> Option<Event> {
        if let Some(event) = self.ahead.take() {
            return Some(event);
        }
        loop {
            let line = self.lines.next()?.ok()?;
            match serde_json::from_str(&line) {
                Ok(event) => return Some(event),
                Err(_) => console::warn(&line),
            }
        }
    }

    /// The next event, left there to be taken.
    pub(super) fn peek(&mut self) -> Option<&Event> {
        self.ahead = self.next();
        self.ahead.as_ref()
    }
}

impl Drop for Engine {
    /// It ends by itself once it has nobody to tell, so it is only waited for.
    fn drop(&mut self) {
        let _ = self.child.wait();
    }
}
