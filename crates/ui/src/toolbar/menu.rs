//! The application menu behind the toolbar's first button: File, Preferences, Debug
//! and Help. The Mac's menu bar has the same entries (`review-shell-macos`).

use crate::assets::ICON_MENU;
use crate::docs::Page;
use crate::keys;
use crate::state::{MenuIntent, UiOutput, UiState};
use crate::widgets::{Tip, icon_toggle_button, tip};

/// The fixed id of the menu's popup, so the menu tile can ask whether it is open
/// before the tile itself — whose response the popup would otherwise be keyed
/// on — has been laid out.
const MENU_POPUP_ID: &str = "toolbar_menu";

/// The application menu, alone in a group at the far left of the bar.
///
/// Its own group, and first, for the same reason Help is alone and last: its
/// entries act on the application - the file, the settings, the process - rather
/// than on what is being looked at, so it reads as the thing before the tools
/// rather than one of them.
///
/// Four submenus, File / Preferences / Debug / Help, built from egui's own `menu_button`
/// (which becomes a submenu inside a menu). What reaches outside the chrome - a
/// dialog, the loaded model, the settings file, the network, the process -
/// travels to `app` as a [`MenuIntent`]; what the chrome can do itself (open the
/// About box, the manual or the log, hand a link to the browser) it does in place.
pub(super) fn tile(ui: &mut egui::Ui, state: &mut UiState, output: &mut UiOutput) {
    let popup_id = egui::Id::new(MENU_POPUP_ID);
    let open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    let button = icon_toggle_button(
        ui,
        &ICON_MENU,
        open,
        Tip::new(keys::ui_toolbar::MENU)
            .describe(keys::ui_toolbar::MENU_DESCRIPTION)
            .page(Page::Menu),
    );
    egui::Popup::menu(&button).id(popup_id).show(|ui| {
        ui.menu_button(keys::ui_toolbar::MENU_FILE, |ui| {
            file_menu(ui, state, output);
        });
        ui.menu_button(keys::ui_toolbar::MENU_PREFERENCES, |ui| {
            preferences_menu(ui, state, output);
        });
        ui.menu_button(keys::ui_toolbar::MENU_DEBUG, |ui| {
            debug_menu(ui, state, output);
        });
        ui.menu_button(keys::ui_toolbar::MENU_HELP, |ui| {
            help_menu(ui, state, output);
        });
    });
}

/// File: open, add animations, open recent, close, exit.
fn file_menu(ui: &mut egui::Ui, state: &UiState, output: &mut UiOutput) {
    let modifier = crate::primary_modifier().into_owned();
    let open_file = egui::Button::new(keys::ui_toolbar::MENU_OPEN_FILE)
        .shortcut_text(keys::ui_toolbar::menu_open_file_shortcut(modifier.clone()));
    if ui.add(open_file).clicked() {
        output.menu = Some(MenuIntent::OpenFile);
    }
    // Something to add them to only once a model is loaded, which is exactly when
    // `bounds` is `Some`.
    let add_animations = ui.add_enabled(
        state.bounds.is_some(),
        egui::Button::new(keys::ui_toolbar::MENU_ADD_ANIMATIONS),
    );
    if tip(
        add_animations,
        Tip::new(keys::ui_toolbar::MENU_ADD_ANIMATIONS)
            .describe(keys::ui_toolbar::MENU_ADD_ANIMATIONS_DESCRIPTION)
            .page(Page::Animation),
    )
    .clicked()
    {
        output.menu = Some(MenuIntent::AddAnimations);
    }
    // Greyed out rather than hidden while there is no history, so the menu keeps
    // its shape.
    ui.add_enabled_ui(!state.recent_files.is_empty(), |ui| {
        ui.menu_button(keys::ui_toolbar::MENU_OPEN_RECENT, |ui| {
            recent_files_menu(ui, state, output);
        });
    });
    let export = ui.add_enabled(
        state.bounds.is_some(),
        egui::Button::new(keys::ui_toolbar::MENU_EXPORT),
    );
    if tip(
        export,
        Tip::new(keys::ui_toolbar::MENU_EXPORT)
            .describe(keys::ui_toolbar::MENU_EXPORT_DESCRIPTION)
            .page(Page::OptExport),
    )
    .clicked()
    {
        output.menu = Some(MenuIntent::Export);
    }
    // Nothing to close until a model is loaded; `bounds` is `None` exactly then.
    let close_file = egui::Button::new(keys::ui_toolbar::MENU_CLOSE_FILE)
        .shortcut_text(keys::ui_toolbar::menu_close_file_shortcut(modifier.clone()));
    if ui.add_enabled(state.bounds.is_some(), close_file).clicked() {
        output.menu = Some(MenuIntent::CloseFile);
    }
    ui.separator();
    let exit = egui::Button::new(keys::ui_toolbar::MENU_EXIT)
        .shortcut_text(keys::ui_toolbar::menu_exit_shortcut(modifier));
    if ui.add(exit).clicked() {
        output.menu = Some(MenuIntent::Exit);
    }
}

/// File > Open Recent: one entry per recent model, most recent first, named by
/// its file name with the full path on hover (two files of one name in different
/// folders are otherwise indistinguishable), then the command that empties it.
fn recent_files_menu(ui: &mut egui::Ui, state: &UiState, output: &mut UiOutput) {
    for (index, path) in state.recent_files.iter().enumerate() {
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        if ui
            .button(name)
            .on_hover_text(path.display().to_string())
            .clicked()
        {
            output.menu = Some(MenuIntent::OpenRecent(index));
        }
    }
    ui.separator();
    if ui
        .button(keys::ui_toolbar::MENU_CLEAR_RECENT_FILES)
        .clicked()
    {
        output.menu = Some(MenuIntent::ClearRecentFiles);
    }
}

/// Preferences: the Remember Settings and Reload Changed Files switches, and
/// the Colliders options, which say what the viewer treats as a collision mesh.
fn preferences_menu(ui: &mut egui::Ui, state: &mut UiState, output: &mut UiOutput) {
    // A copy, not the field: flipping it is `app`'s job, because flipping it is
    // also what writes the settings file.
    let mut remember = state.remember_settings;
    let remember_response = ui.checkbox(&mut remember, keys::ui_toolbar::MENU_REMEMBER_SETTINGS);
    if tip(
        remember_response,
        Tip::new(keys::ui_toolbar::MENU_REMEMBER_SETTINGS)
            .describe(keys::ui_toolbar::MENU_REMEMBER_SETTINGS_DESCRIPTION)
            .page(Page::Menu),
    )
    .clicked()
    {
        output.menu = Some(MenuIntent::ToggleRememberSettings);
    }

    let mut reload = state.reload_changed_files;
    let reload_response = ui.checkbox(&mut reload, keys::ui_toolbar::MENU_RELOAD_CHANGED_FILES);
    if tip(
        reload_response,
        Tip::new(keys::ui_toolbar::MENU_RELOAD_CHANGED_FILES)
            .describe(keys::ui_toolbar::MENU_RELOAD_CHANGED_FILES_DESCRIPTION)
            .page(Page::Menu),
    )
    .clicked()
    {
        output.menu = Some(MenuIntent::ToggleReloadChangedFiles);
    }

    ui.separator();
    // The Colliders options, whatever is loaded: the toolbar's tile that also
    // opens them only appears once a part's name matches one of their names,
    // so a model whose collision meshes go by others needs this way in.
    let colliders = ui.button(keys::ui_toolbar::MENU_COLLIDERS);
    if tip(
        colliders,
        Tip::new(keys::ui_toolbar::MENU_COLLIDERS)
            .describe(keys::ui_toolbar::MENU_COLLIDERS_DESCRIPTION)
            .page(Page::PanelsColliders),
    )
    .clicked()
    {
        state.show_collider_options();
    }
}

/// Debug: the log, and the Tracy Profiler switch. Things for finding out what
/// the viewer is doing, rather than for setting it up.
fn debug_menu(ui: &mut egui::Ui, state: &mut UiState, output: &mut UiOutput) {
    // Opens the window in place, like About: nothing outside the chrome changes.
    // `app` sees it open on the next frame and starts handing it lines.
    let view_log = ui.button(keys::ui_toolbar::MENU_VIEW_LOG);
    if tip(
        view_log,
        Tip::new(keys::ui_toolbar::MENU_VIEW_LOG)
            .describe(keys::ui_toolbar::MENU_VIEW_LOG_DESCRIPTION)
            .page(Page::Menu),
    )
    .clicked()
    {
        state.log.open = true;
    }

    // A copy, not the field, as with Remember Settings: the switch lives in the
    // settings file, and flipping it is `app`'s job.
    let mut tracy = state.tracy_profiler;
    let tracy_response = ui.checkbox(&mut tracy, keys::ui_toolbar::MENU_TRACY_PROFILER);
    if tip(
        tracy_response,
        Tip::new(keys::ui_toolbar::MENU_TRACY_PROFILER)
            .describe(keys::ui_toolbar::MENU_TRACY_PROFILER_DESCRIPTION)
            .page(Page::Menu),
    )
    .clicked()
    {
        output.menu = Some(MenuIntent::ToggleTracyProfiler);
    }
}

/// Help: about, the manual, updates (where the viewer doesn't update itself), and
/// the two project links.
fn help_menu(ui: &mut egui::Ui, state: &mut UiState, output: &mut UiOutput) {
    if ui.button(keys::ui_toolbar::MENU_ABOUT).clicked() {
        state.about.open = true;
    }
    if ui.button(keys::ui_toolbar::MENU_DOCUMENTATION).clicked() {
        state.help.open_contents();
    }
    ui.separator();
    // On Windows the viewer updates itself in the background (`review-update`), so
    // asking by hand has nothing to add; elsewhere it's still the way to hear of a
    // new release.
    if !cfg!(windows)
        && ui
            .button(keys::ui_toolbar::MENU_CHECK_FOR_UPDATES)
            .clicked()
    {
        output.menu = Some(MenuIntent::CheckForUpdates);
    }
    // Both links go to the browser through egui's own `open_url`, which
    // `egui-winit` hands to the OS.
    if ui.button(keys::ui_toolbar::MENU_REPORT_ISSUE).clicked() {
        ui.ctx()
            .open_url(egui::OpenUrl::new_tab(state.about.info.new_issue_url()));
    }
    if ui.button(keys::ui_toolbar::MENU_CREDITS).clicked() {
        ui.ctx()
            .open_url(egui::OpenUrl::new_tab(state.about.info.credits_url()));
    }
}
