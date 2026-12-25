//! The engine's side of the conversation `review_batch::render` describes.

use std::io::Write;

use review_batch::render::Event;

/// Tell the CLI `event`.
///
/// With nobody left to tell - the CLI was stopped, and its end of the pipe went with
/// it - there is nothing to go on for, and nobody to say so to.
pub fn send(event: &Event) {
    let line = serde_json::to_string(event).expect("an event is plain data");
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
        std::process::exit(1);
    }
}
