//! The macOS shell leaves: Launch Services opens (D14), the menu bar (D15), and
//! putting the bundled `review3d-cli` on the PATH.
//!
//! Its own crate rather than a module of `review-app` for the same reason
//! `import` and `render`'s `rhi/backend/` are separate: the open hook needs
//! `unsafe` — adding a method to winit's application delegate is `class_addMethod`
//! and nothing else — and invariant 9 keeps `crates/app` at
//! `#![forbid(unsafe_code)]`. Confining it here means the shell's one `unsafe` site
//! is named and bounded, exactly like the GPU's and the importers'.
//!
//! Nothing here knows what a model, a camera or a frame is. `app` hands over a
//! callback and gets back paths and a [`MenuCommand`], and hands the menu bar the
//! few plain values it shows ([`MenuState`]); that is the whole interface, and it
//! is why this crate depends on neither `winit` nor any crate of ours. The CLI
//! install is the same shape: `app` asks, and gets back a path or a typed
//! [`CliInstallError`] it words itself.
//!
//! Every item is a no-op stub off macOS, so `app` calls them unconditionally and
//! carries no `cfg` of its own.

#[cfg(target_os = "macos")]
mod cli_install;
#[cfg(target_os = "macos")]
mod menubar;
#[cfg(target_os = "macos")]
mod openfiles;

use std::path::PathBuf;

/// A menu item `app` performs itself, as opposed to the predefined ones AppKit
/// handles through its own responder chain.
///
/// Named for the *command*, not the menu item: these are the entries of the
/// toolbar's own menu (`review-ui`'s `MenuIntent`, plus the few it acts on in
/// place), and the menu bar is a second door onto them rather than a second
/// implementation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuCommand {
    /// App → About: the viewer's own About box.
    About,
    /// App → Remember Settings.
    ToggleRememberSettings,
    /// App → Reload Changed Files.
    ToggleReloadChangedFiles,
    /// App → Colliders…: the options window the toolbar's Preferences opens.
    Colliders,
    /// App → Install Command Line Tool…: link `review3d-cli` onto the PATH. The one
    /// entry with no toolbar counterpart — Setup does this on Windows, and only the
    /// macOS .dmg has no installer to do it (see [`install_cli`]).
    InstallCommandLineTool,
    /// File → Open… (⌘O)
    Open,
    /// File → Add Animations…
    AddAnimations,
    /// File → Open Recent → the model at this index of the list last handed to
    /// [`MenuBar::sync`].
    OpenRecent(usize),
    /// File → Open Recent → Clear Recent Files.
    ClearRecentFiles,
    /// File → Export…: the Opt workspace's export, from every workspace.
    Export,
    /// File → Close File (⌘N): back to the empty start state.
    CloseFile,
    /// Workspace → the one on this number key (⌘1 to ⌘5).
    Workspace(usize),
    /// Debug → View Log.
    ViewLog,
    /// Debug → Tracy Profiler.
    ToggleTracyProfiler,
    /// Help → Documentation: the manual's contents page.
    Documentation,
    /// Help → Check for Updates.
    CheckForUpdates,
    /// Help → Report an Issue.
    ReportIssue,
    /// Help → Credits.
    Credits,
}

/// The app state the menu bar shows: its check items, the workspace on screen and the
/// Open Recent list.
///
/// Borrowed plain values, handed over by [`MenuBar::sync`], so this crate still
/// knows nothing of where they live.
#[derive(Debug, Clone, Copy)]
pub struct MenuState<'a> {
    pub remember_settings: bool,
    pub reload_changed_files: bool,
    pub tracy_profiler: bool,
    /// The number key of the workspace on screen.
    pub workspace: usize,
    /// Whether a model is open: what acts on one is greyed out until then.
    pub model_open: bool,
    pub recent_files: &'a [PathBuf],
}

/// The installed menu bar. Opaque on purpose — `app` keeps it alive and hands it
/// the state to show, and dropping it takes the menu bar down with it.
///
/// Holding muda's items inside rather than handing them out is what keeps muda
/// from becoming a dependency of `app`.
pub struct MenuBar {
    #[cfg(target_os = "macos")]
    inner: menubar::Installed,
}

impl MenuBar {
    /// Bring the check marks and the Open Recent list in line with `state`.
    ///
    /// Cheap when nothing changed — a read of each check mark and a list compare —
    /// so `app` calls it after every batch of events rather than tracking which
    /// ones could have changed it.
    pub fn sync(&mut self, state: MenuState<'_>) {
        #[cfg(target_os = "macos")]
        self.inner.sync(state);
        #[cfg(not(target_os = "macos"))]
        let _ = state;
    }
}

/// Build and install the application menu bar, routing the viewer's own items to
/// `on_command`. `product` is the name the application menu and its items carry, and
/// `workspaces` the names of the workspaces, in the order of their number keys.
///
/// Must run on the main thread, once the event loop is *running* — winit's
/// `StartCause::Init`. Earlier is too early: winit's `applicationDidFinishLaunching:`
/// installs its own default menu, over whatever was there. `None` means the menu could not be built, which leaves the app running
/// without one rather than failing to start.
///
/// Off macOS this is `None` and nothing is built: Windows has no application menu
/// bar and never wanted one — the toolbar's menu is the only one there.
#[cfg(target_os = "macos")]
pub fn install_menu_bar(
    product: &str,
    workspaces: [String; 5],
    on_command: impl Fn(MenuCommand) + Send + Sync + 'static,
) -> Option<MenuBar> {
    menubar::install(product, workspaces, on_command).map(|inner| MenuBar { inner })
}

/// The non-macOS stub. See the macOS arm.
#[cfg(not(target_os = "macos"))]
pub fn install_menu_bar(
    product: &str,
    workspaces: [String; 5],
    on_command: impl Fn(MenuCommand) + Send + Sync + 'static,
) -> Option<MenuBar> {
    let _ = (product, workspaces, on_command);
    None
}

/// What the bundled command-line tool is called, inside the bundle and on the PATH.
pub const CLI_NAME: &str = "review3d-cli";

/// Where [`install_cli`] puts the link: on the default PATH of every macOS shell,
/// and on Apple silicon not Homebrew's folder, so it collides with nothing.
pub const CLI_LINK: &str = "/usr/local/bin/review3d-cli";

/// What the CLI was called before, each once linked beside [`CLI_LINK`] under its own
/// name: `review-cli` up to 0.8.0, and `3d-review-cli` in 0.9.0's pre-release builds.
/// [`install_cli`] removes such a link when it points into an app bundle, since it
/// dangles after an update.
pub const RETIRED_CLI_NAMES: &[&str] = &["review-cli", "3d-review-cli"];

/// Why [`install_cli`] did not put the CLI on the PATH. Typed, so `app` words it
/// from the catalog; only [`CliInstallError::Failed`] carries a diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliInstallError {
    /// This is not a packaged build — no `.app` with a `review3d-cli` inside it.
    NotBundled,
    /// The app is running from the disk image or a quarantined (translocated)
    /// copy, so a link into it would stop working.
    NotInApplications,
    /// [`CLI_LINK`] exists and is not a link — some other program's file.
    Occupied,
    /// The user dismissed the administrator password prompt.
    Cancelled,
    /// Anything else; the detail is a diagnostic, not catalog text.
    Failed(String),
}

/// Whether to suggest installing the CLI: this is a packaged build and no
/// `review3d-cli` is reachable from a shell (including a link a moved app left
/// dangling). Only touches the filesystem, so it is cheap enough for startup.
///
/// Always `false` off macOS, where Setup's PATH task is how it gets there.
#[cfg(target_os = "macos")]
pub fn cli_install_offered() -> bool {
    cli_install::offered()
}

/// The non-macOS stub. See the macOS arm.
#[cfg(not(target_os = "macos"))]
pub fn cli_install_offered() -> bool {
    false
}

/// Link [`CLI_LINK`] to the `review3d-cli` inside the running bundle, asking for an
/// administrator password — with `prompt` as the reason the system's dialog
/// gives — when the folder is not writable. Returns the CLI the link points at.
///
/// **Blocks** while the password prompt is up, so call it from a worker thread.
/// Reinstalling over an earlier link is fine; a real file there is refused. A link
/// under one of the [`RETIRED_CLI_NAMES`] into an app bundle is removed in the same
/// step.
#[cfg(target_os = "macos")]
pub fn install_cli(prompt: &str) -> Result<PathBuf, CliInstallError> {
    cli_install::install(prompt)
}

/// The non-macOS stub. See the macOS arm.
#[cfg(not(target_os = "macos"))]
pub fn install_cli(prompt: &str) -> Result<PathBuf, CliInstallError> {
    let _ = prompt;
    Err(CliInstallError::NotBundled)
}

/// Teach winit's application delegate to answer `application:openURLs:`, so a
/// Finder double-click, an `open(1)` and a drop on the Dock icon all reach
/// `on_open` (D14).
///
/// Returns `false` if the hook could not be installed, which leaves the app working
/// exactly as it did before — openable from the command line, deaf to Finder.
///
/// Call after the event loop is built (the delegate has to exist) and before it
/// runs. Opens that arrive *before* the first window — a launch-by-open delivers the
/// event between `applicationWillFinishLaunching:` and `applicationDidFinishLaunching:`
/// — are held until [`take_pending_opens`] drains them.
///
/// Off macOS this is `false` and installs nothing: a double-clicked file arrives as
/// `argv[1]` there, which `main` already reads.
#[cfg(target_os = "macos")]
pub fn install_open_handler(on_open: impl Fn(PathBuf) + 'static) -> bool {
    openfiles::install(on_open)
}

/// The non-macOS stub. See the macOS arm.
#[cfg(not(target_os = "macos"))]
pub fn install_open_handler(on_open: impl Fn(PathBuf) + 'static) -> bool {
    let _ = on_open;
    false
}

/// The first window now exists: take the opens that arrived before it did, and route
/// everything after this straight to the callback.
///
/// Called once, from where the window is created, so a launch-by-open comes up
/// *showing* the file rather than coming up empty and loading it a frame later.
#[cfg(target_os = "macos")]
pub fn take_pending_opens() -> Vec<PathBuf> {
    openfiles::take_pending()
}

/// The non-macOS stub. See the macOS arm.
#[cfg(not(target_os = "macos"))]
pub fn take_pending_opens() -> Vec<PathBuf> {
    Vec::new()
}
