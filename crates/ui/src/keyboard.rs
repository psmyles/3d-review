//! The viewer's shortcut keys, and whose the keyboard is: the interface's, or the
//! shortcuts'.

/// The keys that work alone, by what they do. `app` acts on these and the tooltips
/// name them, so a button cannot promise a key that does something else.
pub mod shortcut {
    /// Show Wireframe, over any shading.
    pub const WIREFRAME_OVERLAY: &str = "`";
    pub const WIREFRAME_ONLY: &str = "1";
    pub const UNLIT: &str = "2";
    pub const SHADED: &str = "3";
    pub const GRID: &str = "g";
    pub const MODEL_STATS: &str = "i";
    pub const SELECT_TOOL: &str = "q";
    /// Which mesh is the solid one in Opt's overlay.
    pub const SWAP_SIDES: &str = "x";
    /// Bring the model, or the selected part, into view.
    pub const FRAME: &str = "f";
    /// The view the model opened with.
    pub const RESET_VIEW: &str = "r";
    pub const PREVIOUS_FRAME: &str = ",";
    pub const NEXT_FRAME: &str = ".";
}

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
