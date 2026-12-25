//! `review3d-render`: the render engine behind `review3d-cli render`, which draws
//! models, their `_LOD<n>` levels or an Opt stack's output to PNG without a window,
//! through the viewer's own renderer.
//!
//! It takes no command line. The CLI reads the options, finds the models, settles what
//! is written where, and hands over one job; this program answers with what comes of it
//! (`review_batch::render`, the whole of what the two say to each other). The GPU is
//! `review-render`'s `Gpu::headless`, which draws every frame exactly as the viewer
//! does into a texture it then reads back, so nothing here opens a window, takes focus
//! or reads input.
//!
//! * [`subjects`] - what a job asks of a file, loaded: the rows of a sheet;
//! * [`animation`] - each in its pose, with what is drawn over it;
//! * [`look`] - what each look sets;
//! * [`capture`] - one view of one subject, as pixels;
//! * [`sheet`] - the views laid out with labels;
//! * [`compare`] and [`inspect`] - how far one subject is from another, in the pixels
//!   and in the vertices;
//! * [`draw`] - the run that puts them together.

#![forbid(unsafe_code)]

mod animation;
mod answer;
mod capture;
mod compare;
mod draw;
mod inspect;
mod look;
mod sheet;
mod subjects;

use std::io::IsTerminal;
use std::process::ExitCode;

use review_batch::render::{Event, Job, VERSION};
use serde_json::Value;

/// The typed message keys, generated from `snapshot.ftl` by this crate's build
/// script.
mod keys {
    include!(concat!(env!("OUT_DIR"), "/keys.rs"));
}

/// Warnings and errors, to standard error. Without a logger the `log` facade drops
/// everything, and with it the only account of why a frame came out wrong: sokol's
/// validation failures (`rhi/sokol_log.rs`) and, in a debug build on Linux, the
/// Vulkan validation layer's.
struct StderrLog;

impl log::Log for StderrLog {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Warn
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            eprintln!("{}: {}", record.level(), record.args());
        }
    }

    fn flush(&self) {}
}

static STDERR_LOG: StderrLog = StderrLog;

fn main() -> ExitCode {
    if log::set_logger(&STDERR_LOG).is_ok() {
        log::set_max_level(log::LevelFilter::Warn);
    }
    review_localization::init(sys_locale::get_locale().as_deref());
    // Someone started it by hand, and would wait for it as it waits for them.
    if std::env::args_os().len() > 1 || std::io::stdin().is_terminal() {
        return by_hand();
    }
    let Some(sent) = serde_json::from_reader::<_, Value>(std::io::stdin().lock()).ok() else {
        return by_hand();
    };
    answer::send(&Event::Started { version: VERSION });
    // A job of another version is the other program's to explain: it knows its own.
    if sent["version"] == VERSION {
        match serde_json::from_value::<Job>(sent) {
            Ok(job) => draw::run(&job),
            Err(error) => answer::send(&Event::Stopped(error.to_string())),
        }
    }
    ExitCode::SUCCESS
}

/// Say what runs this program, for someone who tried to.
fn by_hand() -> ExitCode {
    review_batch::console::warn(&review_localization::tr(keys::snapshot::BY_HAND));
    ExitCode::from(2)
}
