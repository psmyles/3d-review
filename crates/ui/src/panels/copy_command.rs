//! The button that puts a `review3d-cli` command on the clipboard: the Opt list or
//! the audit profile on screen, run on this model from a terminal.

use review_localization::Key;

use crate::docs::Page;
use crate::keys;
use crate::theme::size;
use crate::widgets::{Tip, tip, tip_when_disabled, wide_button};

/// What a click would do, each with the tooltip that says so.
pub(super) enum CopyCommand {
    /// Copy the command.
    Now(Key),
    /// Ask where to save what the command reads, then copy it. The label ends in
    /// three dots, as every button's does that opens a dialog.
    AfterSaving(Key),
    /// Nothing: there is no command to give yet.
    NotYet(Key),
}

/// The button, over the full width. Returns whether it was clicked.
pub(super) fn button(ui: &mut egui::Ui, copy: CopyCommand) -> bool {
    let (label, description, enabled) = match copy {
        CopyCommand::Now(description) => (keys::common::COPY_COMMAND, description, true),
        CopyCommand::AfterSaving(description) => {
            (keys::common::COPY_COMMAND_ASKS, description, true)
        }
        CopyCommand::NotYet(description) => (keys::common::COPY_COMMAND, description, false),
    };
    let explained = || {
        Tip::new(keys::common::COPY_COMMAND)
            .describe(description)
            .page(Page::CommandLine)
    };
    ui.add_space(size::PANEL_ROW_GAP);
    let button = ui.add_enabled(enabled, wide_button(label, ui.available_width()));
    tip_when_disabled(tip(button, explained()), explained()).clicked()
}
