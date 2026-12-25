//! The macOS menu bar (`docs/ARCHITECTURE.md`, Platform decisions D15).
//!
//! A Mac app without a menu bar reads as broken and, more concretely, cannot be
//! quit: ⌘Q belongs to the menu, not the window, so without one there is no way out
//! but Force Quit. This builds the menu bar the viewer's own toolbar menu implies,
//! with each entry where a Mac puts it rather than where the toolbar does: About and
//! what the toolbar's Preferences holds go in the application menu (with Install
//! Command Line Tool, which has no toolbar counterpart: Setup does it on Windows),
//! the toolbar's Exit *is* Quit, and Help is AppKit's Help menu (which is what gives
//! it the search field). Every item that is *ours* routes back through the caller's
//! callback as a [`MenuCommand`], into the handler the toolbar's entry already
//! reaches.
//!
//! The rest are `muda` **predefined** items, which is deliberate: those map onto
//! AppKit's own responder-chain selectors (`terminate:`, `hide:`,
//! `performMiniaturize:` …), so they behave exactly as macOS users expect, need no
//! routing of ours, and cannot desynchronise from app state because they never touch
//! it. What *can* desynchronise — the check marks, the Open Recent list and what is
//! greyed out while no model is open — is brought back in line by
//! [`Installed::sync`].
//!
//! **Accelerators here intercept keys before winit ever sees them.** That is why only
//! Open, Close File, Close Window and the workspaces carry one, and why each carries exactly
//! the chord `shortcuts.rs` binds: a menu accelerator that disagreed with the keyboard
//! handler would silently shadow it, and the shortcut would look broken with no way to
//! tell why. (Close Window's ⌘W raises the window's close request rather than reaching
//! `shortcuts.rs`, which ends in the same exit.) The other
//! file-command chords (⌘Z / ⌘⇧Z / ⌘Y) get no menu item precisely so they keep
//! reaching winit — there is no Edit menu to put them in that would not also have to
//! mirror the undo stack's state. Documentation deliberately carries no F1 either:
//! F1 opens the page for whatever the pointer is over, which a menu cannot know.

use std::path::{Path, PathBuf};

use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};

use crate::{MenuCommand, MenuState};

/// The menu's typed message keys, generated from the `menu-` half of the English
/// catalog by this crate's build script (invariant 12).
mod keys {
    include!(concat!(env!("OUT_DIR"), "/keys.rs"));
}

// Menu-item ids. Only the items the viewer performs itself need one; the predefined
// items are AppKit's.
const ID_ABOUT: &str = "review.about";
const ID_REMEMBER_SETTINGS: &str = "review.remember-settings";
const ID_RELOAD_CHANGED_FILES: &str = "review.reload-changed-files";
const ID_COLLIDERS: &str = "review.colliders";
const ID_INSTALL_CLI: &str = "review.install-cli";
const ID_OPEN: &str = "review.open";
const ID_ADD_ANIMATIONS: &str = "review.add-animations";
const ID_EXPORT: &str = "review.export";
const ID_CLOSE_FILE: &str = "review.close-file";
const ID_CLEAR_RECENT: &str = "review.clear-recent";
const ID_VIEW_LOG: &str = "review.view-log";
const ID_TRACY_PROFILER: &str = "review.tracy-profiler";
const ID_DOCUMENTATION: &str = "review.documentation";
const ID_CHECK_FOR_UPDATES: &str = "review.check-for-updates";
const ID_REPORT_ISSUE: &str = "review.report-issue";
const ID_CREDITS: &str = "review.credits";
/// An Open Recent entry's id is this plus its index in the list.
const ID_RECENT_PREFIX: &str = "review.recent.";
/// A Workspace item's id is this plus the number of its key.
const ID_WORKSPACE_PREFIX: &str = "review.workspace.";

/// The keys of the workspaces, in the order of their buttons on the toolbar.
const WORKSPACE_KEYS: [Code; 5] = [
    Code::Digit1,
    Code::Digit2,
    Code::Digit3,
    Code::Digit4,
    Code::Digit5,
];

/// The installed menu bar, and the items whose state follows the app's.
pub(crate) struct Installed {
    _menu: Menu,
    remember_settings: CheckMenuItem,
    reload_changed_files: CheckMenuItem,
    tracy_profiler: CheckMenuItem,
    /// By the number of their keys, from 1.
    workspaces: Vec<(usize, CheckMenuItem)>,
    /// The items that act on the open model.
    model_items: [MenuItem; 3],
    open_recent: Submenu,
    /// The list Open Recent was last built from; `None` until the first sync, so
    /// that one always builds it.
    recent_shown: Option<Vec<PathBuf>>,
}

impl Installed {
    /// See [`crate::MenuBar::sync`].
    pub(crate) fn sync(&mut self, state: MenuState<'_>) {
        // Compared against the mark itself rather than a cached value: AppKit
        // flips a check item's mark the moment it is clicked, before the command
        // has reached `app`, so only the item knows what it is showing.
        sync_check(&self.remember_settings, state.remember_settings);
        sync_check(&self.reload_changed_files, state.reload_changed_files);
        sync_check(&self.tracy_profiler, state.tracy_profiler);
        for (number, workspace) in &self.workspaces {
            sync_check(workspace, *number == state.workspace);
        }
        for item in &self.model_items {
            if item.is_enabled() != state.model_open {
                item.set_enabled(state.model_open);
            }
        }
        if self.recent_shown.as_deref() != Some(state.recent_files) {
            self.rebuild_open_recent(state.recent_files);
            self.recent_shown = Some(state.recent_files.to_vec());
        }
    }

    /// Open Recent: one entry per recent model, most recent first, named by its
    /// file name, then the command that empties it — the toolbar's list, item for
    /// item. Greyed out rather than hidden while there is no history, so the File
    /// menu keeps its shape.
    fn rebuild_open_recent(&self, recent_files: &[PathBuf]) {
        while self.open_recent.remove_at(0).is_some() {}
        for (index, path) in recent_files.iter().enumerate() {
            let item = MenuItem::with_id(
                format!("{ID_RECENT_PREFIX}{index}"),
                file_name(path),
                true,
                None,
            );
            let _ = self.open_recent.append(&item);
        }
        let _ = self.open_recent.append_items(&[
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id(
                ID_CLEAR_RECENT,
                review_localization::tr(keys::menu::CLEAR_RECENT_FILES),
                true,
                None,
            ),
        ]);
        self.open_recent.set_enabled(!recent_files.is_empty());
    }
}

/// See [`crate::install_menu_bar`].
pub(crate) fn install(
    product: &str,
    workspaces: [String; 5],
    on_command: impl Fn(MenuCommand) + Send + Sync + 'static,
) -> Option<Installed> {
    // All start unticked; the first `sync` sets them from the app's state.
    let remember_settings = CheckMenuItem::with_id(
        ID_REMEMBER_SETTINGS,
        review_localization::tr(keys::menu::REMEMBER_SETTINGS),
        true,
        false,
        None,
    );
    let reload_changed_files = CheckMenuItem::with_id(
        ID_RELOAD_CHANGED_FILES,
        review_localization::tr(keys::menu::RELOAD_CHANGED_FILES),
        true,
        false,
        None,
    );
    let tracy_profiler = CheckMenuItem::with_id(
        ID_TRACY_PROFILER,
        review_localization::tr(keys::menu::TRACY_PROFILER),
        true,
        false,
        None,
    );
    let workspaces: Vec<(usize, CheckMenuItem)> = workspaces
        .into_iter()
        .zip(WORKSPACE_KEYS)
        .enumerate()
        .map(|(index, (name, key))| {
            let number = index + 1;
            let id = format!("{ID_WORKSPACE_PREFIX}{number}");
            let item = CheckMenuItem::with_id(id, name, true, false, accelerator(key));
            (number, item)
        })
        .collect();
    // Greyed out until a `sync` finds a model open.
    let add_animations = MenuItem::with_id(
        ID_ADD_ANIMATIONS,
        review_localization::tr(keys::menu::ADD_ANIMATIONS),
        false,
        None,
    );
    let export = MenuItem::with_id(
        ID_EXPORT,
        review_localization::tr(keys::menu::EXPORT),
        false,
        None,
    );
    let close_file = MenuItem::with_id(
        ID_CLOSE_FILE,
        review_localization::tr(keys::menu::CLOSE_FILE),
        false,
        accelerator(Code::KeyN),
    );
    // Filled by the first `sync`.
    let open_recent = Submenu::new(review_localization::tr(keys::menu::OPEN_RECENT), false);

    // About opens the viewer's own About box rather than AppKit's standard panel,
    // so there is one About whichever menu it is reached from — and it is the one
    // that also says what the viewer is drawing with.
    let app_menu = Submenu::with_items(
        product,
        true,
        &[
            &item(ID_ABOUT, &keys::menu::about(product)),
            &PredefinedMenuItem::separator(),
            &remember_settings,
            &reload_changed_files,
            &item(
                ID_COLLIDERS,
                &review_localization::tr(keys::menu::COLLIDERS),
            ),
            &PredefinedMenuItem::separator(),
            // Here rather than in the toolbar's menu: only the macOS .dmg has no
            // installer to put the CLI on the PATH.
            &item(
                ID_INSTALL_CLI,
                &review_localization::tr(keys::menu::INSTALL_COMMAND_LINE_TOOL),
            ),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::services(Some(&review_localization::tr(keys::menu::SERVICES))),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::hide(Some(&keys::menu::hide(product))),
            &PredefinedMenuItem::hide_others(Some(&review_localization::tr(
                keys::menu::HIDE_OTHERS,
            ))),
            &PredefinedMenuItem::show_all(Some(&review_localization::tr(keys::menu::SHOW_ALL))),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::quit(Some(&keys::menu::quit(product))),
        ],
    )
    .ok()?;

    let file_menu = Submenu::with_items(
        review_localization::tr(keys::menu::FILE).as_ref(),
        true,
        &[
            &MenuItem::with_id(
                ID_OPEN,
                review_localization::tr(keys::menu::OPEN),
                true,
                accelerator(Code::KeyO),
            ),
            &add_animations,
            &open_recent,
            &export,
            &close_file,
            &PredefinedMenuItem::separator(),
            // AppKit's `performClose:` with its own ⌘W: the window's close
            // request, which quits the viewer as its close button does.
            &PredefinedMenuItem::close_window(Some(&review_localization::tr(
                keys::menu::CLOSE_WINDOW,
            ))),
        ],
    )
    .ok()?;

    // The toolbar's five buttons, one of them ticked: the one on screen.
    let workspace_menu = Submenu::new(review_localization::tr(keys::menu::WORKSPACE), true);
    for (_, workspace) in &workspaces {
        workspace_menu.append(workspace).ok()?;
    }

    let debug_menu = Submenu::with_items(
        review_localization::tr(keys::menu::DEBUG).as_ref(),
        true,
        &[
            &item(ID_VIEW_LOG, &review_localization::tr(keys::menu::VIEW_LOG)),
            &tracy_profiler,
        ],
    )
    .ok()?;

    // No Full Screen item of ours: the viewer has no full-screen state of its own
    // for AppKit's `toggleFullScreen:` to get out of step with, and adding one here
    // would be inventing a feature rather than porting one. Minimize and Zoom are
    // both pure AppKit, as is everything AppKit itself adds to a registered Window
    // menu (Fill, Center, the tiling items, the window list).
    let window_menu = Submenu::with_items(
        review_localization::tr(keys::menu::WINDOW).as_ref(),
        true,
        &[
            &PredefinedMenuItem::minimize(Some(&review_localization::tr(keys::menu::MINIMIZE))),
            &PredefinedMenuItem::maximize(Some(&review_localization::tr(keys::menu::ZOOM))),
        ],
    )
    .ok()?;

    let help_menu = Submenu::with_items(
        review_localization::tr(keys::menu::HELP).as_ref(),
        true,
        &[
            &item(
                ID_DOCUMENTATION,
                &review_localization::tr(keys::menu::DOCUMENTATION),
            ),
            &PredefinedMenuItem::separator(),
            &item(
                ID_CHECK_FOR_UPDATES,
                &review_localization::tr(keys::menu::CHECK_FOR_UPDATES),
            ),
            &item(
                ID_REPORT_ISSUE,
                &review_localization::tr(keys::menu::REPORT_ISSUE),
            ),
            &item(ID_CREDITS, &review_localization::tr(keys::menu::CREDITS)),
        ],
    )
    .ok()?;

    let menu = Menu::with_items(&[
        &app_menu,
        &file_menu,
        &workspace_menu,
        &debug_menu,
        &window_menu,
        &help_menu,
    ])
    .ok()?;
    menu.init_for_nsapp();
    // Registered with AppKit, which is what makes the Window menu list the open
    // window and gives the Help menu its search field.
    window_menu.set_as_windows_menu_for_nsapp();
    help_menu.set_as_help_menu_for_nsapp();

    // muda delivers on its own channel; the callback hands each event to the event
    // loop so it is processed on the main thread with everything else, in order,
    // rather than racing the viewer's state.
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if let Some(command) = command_for(&event.id) {
            on_command(command);
        }
    }));

    Some(Installed {
        _menu: menu,
        remember_settings,
        reload_changed_files,
        tracy_profiler,
        workspaces,
        model_items: [add_animations, export, close_file],
        open_recent,
        recent_shown: None,
    })
}

/// The [`MenuCommand`] an item id stands for.
fn command_for(id: &MenuId) -> Option<MenuCommand> {
    let id = id.as_ref();
    if let Some(index) = id.strip_prefix(ID_RECENT_PREFIX) {
        return index.parse().ok().map(MenuCommand::OpenRecent);
    }
    if let Some(number) = id.strip_prefix(ID_WORKSPACE_PREFIX) {
        return number.parse().ok().map(MenuCommand::Workspace);
    }
    Some(match id {
        ID_ABOUT => MenuCommand::About,
        ID_REMEMBER_SETTINGS => MenuCommand::ToggleRememberSettings,
        ID_RELOAD_CHANGED_FILES => MenuCommand::ToggleReloadChangedFiles,
        ID_INSTALL_CLI => MenuCommand::InstallCommandLineTool,
        ID_OPEN => MenuCommand::Open,
        ID_ADD_ANIMATIONS => MenuCommand::AddAnimations,
        ID_EXPORT => MenuCommand::Export,
        ID_CLOSE_FILE => MenuCommand::CloseFile,
        ID_COLLIDERS => MenuCommand::Colliders,
        ID_CLEAR_RECENT => MenuCommand::ClearRecentFiles,
        ID_VIEW_LOG => MenuCommand::ViewLog,
        ID_TRACY_PROFILER => MenuCommand::ToggleTracyProfiler,
        ID_DOCUMENTATION => MenuCommand::Documentation,
        ID_CHECK_FOR_UPDATES => MenuCommand::CheckForUpdates,
        ID_REPORT_ISSUE => MenuCommand::ReportIssue,
        ID_CREDITS => MenuCommand::Credits,
        _ => return None,
    })
}

/// A plain, always-enabled item of ours with no accelerator.
fn item(id: &'static str, text: &str) -> MenuItem {
    MenuItem::with_id(id, text, true, None)
}

/// Set `check`'s mark to `checked` if it is not showing it already.
fn sync_check(check: &CheckMenuItem, checked: bool) {
    if check.is_checked() != checked {
        check.set_checked(checked);
    }
}

/// What Open Recent calls `path`: its file name, as the toolbar's list does.
fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// `key` chorded with the primary modifier — ⌘ here, the same key
/// `shortcuts.rs`'s `primary_held` tests for on this OS (D10).
fn accelerator(key: Code) -> Option<Accelerator> {
    Some(Accelerator::new(Some(Modifiers::META), key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_id_names_its_command() {
        let ids = [
            (ID_ABOUT, MenuCommand::About),
            (ID_REMEMBER_SETTINGS, MenuCommand::ToggleRememberSettings),
            (
                ID_RELOAD_CHANGED_FILES,
                MenuCommand::ToggleReloadChangedFiles,
            ),
            (ID_INSTALL_CLI, MenuCommand::InstallCommandLineTool),
            (ID_OPEN, MenuCommand::Open),
            (ID_ADD_ANIMATIONS, MenuCommand::AddAnimations),
            (ID_EXPORT, MenuCommand::Export),
            (ID_CLOSE_FILE, MenuCommand::CloseFile),
            (ID_COLLIDERS, MenuCommand::Colliders),
            (ID_CLEAR_RECENT, MenuCommand::ClearRecentFiles),
            (ID_VIEW_LOG, MenuCommand::ViewLog),
            (ID_TRACY_PROFILER, MenuCommand::ToggleTracyProfiler),
            (ID_DOCUMENTATION, MenuCommand::Documentation),
            (ID_CHECK_FOR_UPDATES, MenuCommand::CheckForUpdates),
            (ID_REPORT_ISSUE, MenuCommand::ReportIssue),
            (ID_CREDITS, MenuCommand::Credits),
        ];
        for (id, command) in ids {
            assert_eq!(command_for(&MenuId::new(id)), Some(command), "{id}");
        }
    }

    #[test]
    fn recent_and_workspace_ids_carry_their_number() {
        let id = MenuId::new(format!("{ID_RECENT_PREFIX}3"));
        assert_eq!(command_for(&id), Some(MenuCommand::OpenRecent(3)));
        let id = MenuId::new(format!("{ID_WORKSPACE_PREFIX}4"));
        assert_eq!(command_for(&id), Some(MenuCommand::Workspace(4)));
        assert_eq!(
            command_for(&MenuId::new(format!("{ID_RECENT_PREFIX}x"))),
            None
        );
        assert_eq!(command_for(&MenuId::new("unknown")), None);
    }
}
