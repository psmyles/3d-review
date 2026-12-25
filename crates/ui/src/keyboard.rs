//! Whose the keyboard is: the interface's, or the viewer's shortcuts'.

/// What the interface is using the keyboard for, which `app` asks before it
/// treats a key as a shortcut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyboardUse {
    /// Nothing: every key is a shortcut.
    Free,
    /// A control has the focus (`Tab` moves it), or a menu is open. `Space` and
    /// `Enter` press the control and `Esc` lets go of it, or closes the menu; no
    /// other key does anything there, so it is still a shortcut.
    Control,
    /// A text field is being typed into, or a box is waiting for its answer: no
    /// key is a shortcut.
    Taken,
}

/// What the interface drawn on `ctx` is using the keyboard for, as of its last
/// pass.
pub fn keyboard_use(ctx: &egui::Context) -> KeyboardUse {
    if ctx.text_edit_focused() || ctx.memory(|memory| memory.top_modal_layer()).is_some() {
        KeyboardUse::Taken
    } else if ctx.egui_wants_keyboard_input() || egui::Popup::is_any_open(ctx) {
        KeyboardUse::Control
    } else {
        KeyboardUse::Free
    }
}
