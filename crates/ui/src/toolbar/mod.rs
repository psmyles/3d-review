//! The top toolbar: the application menu and the view tools at its left end, the
//! workspace buttons in the middle, and the viewport's own tools at its right end,
//! closed by Help. Emits panel-open intents by mutating [`UiState`] in place, and
//! the menu's commands as a [`MenuIntent`].
//!
//! [`layout`] decides which groups are on the bar and which of them are folded
//! into one button; this module draws them.

mod layout;

use review_audit::DiagnosticView;
use review_localization::Key;
use review_render::{ActiveMaterial, ShadingMode, UvShadingMode};

use self::layout::{Group, Slot};
use crate::assets::{
    AppIcon, ICON_AUD_ISSUES, ICON_AUD_OVERDRAW, ICON_AUD_QUAD_OVERDRAW, ICON_AUD_TEXEL_DENSITY,
    ICON_AUD_TRIANGLE_DENSITY, ICON_AUD_UV_STRETCH, ICON_AXIS_GIZMO, ICON_BACKFACE, ICON_BBOX,
    ICON_BUFFERS, ICON_COLLIDERS, ICON_EYE_OPEN, ICON_GRID, ICON_HELP, ICON_MENU, ICON_NODE_BONE,
    ICON_NORMALS_FACE, ICON_NORMALS_VERTEX, ICON_OUTLINER, ICON_PIVOT, ICON_SELECT,
    ICON_SHADING_SHADED, ICON_SHADING_TEXTURE, ICON_SHADING_UNLIT, ICON_SHADING_WIRE,
    ICON_SHADING_WIRE_ONLY, ICON_SKIN_WEIGHTS, ICON_UV, ICON_UV_ISLANDS, ICON_UV_SEAM,
    ICON_UV_SHADED, ICON_UV_WIRE, ICON_VERTEX_COLORS, ICON_VIEW_ORTHO, ICON_VIEW_PERSPECTIVE,
};
use crate::docs::Page;
use crate::keyboard::shortcut;
use crate::keys;
use crate::labels;
use crate::state::{
    MenuIntent, OptionPanel, TextureChannelView, UiOutput, UiState, ViewControl,
    ViewProjectionMode, ViewportTool, WorkspaceMode,
};
use crate::theme::{color, size};
use crate::widgets::{
    Tip, bar_group_scope, compact_combo, folded_tile_button, icon_group_width, icon_toggle_button,
    key_name, option_toggle, segment_button, tip, toolbar_group_shell, view_toggle,
};

/// Background frame shared by the toolbar (and matched by the status bar). Zero
/// inner margin: the bar's groups are placed by rect math below, from the
/// theme's size tokens (egui points, used raw), so the frame adds no spacing of
/// its own for that math to work around.
pub(crate) fn toolbar_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(color::CHROME_BG)
        .stroke(egui::Stroke::NONE)
        .inner_margin(egui::Margin::same(0))
}

pub(crate) fn draw(root: &mut egui::Ui, state: &mut UiState, output: &mut UiOutput) {
    let overlay_margin = size::OVERLAY_MARGIN;
    let group_spacing = size::TOOLBAR_GROUP_SPACING;
    let group_height = size::TOOLBAR_GROUP_HEIGHT;

    egui::Panel::top("app_toolbar")
        .exact_size(size::TOOLBAR_HEIGHT)
        .frame(toolbar_frame())
        .show(root, |ui| {
            let bar_rect = ui.max_rect();
            ui.painter().line_segment(
                [
                    egui::pos2(bar_rect.left(), bar_rect.bottom() - size::HAIRLINE_NUDGE),
                    egui::pos2(bar_rect.right(), bar_rect.bottom() - size::HAIRLINE_NUDGE),
                ],
                egui::Stroke::new(size::HAIRLINE, color::DIVIDER),
            );
            let row_rect = egui::Rect::from_min_size(
                egui::pos2(
                    bar_rect.left() + overlay_margin,
                    bar_rect.top() + overlay_margin,
                ),
                egui::vec2(
                    (bar_rect.width() - overlay_margin * 2.0).max(0.0),
                    group_height,
                ),
            );
            let layout = layout::arrange(state, row_rect.width());

            // Aud's count grows this group rightwards into room kept for it, so the
            // buttons never move under the pointer.
            let modes_rect = egui::Rect::from_min_size(
                egui::pos2(row_rect.left() + layout.modes_left, row_rect.top()),
                egui::vec2(layout::modes_width() + aud_bubble_room(state), group_height),
            );
            let left_rect = row_rect.with_max_x(modes_rect.left() - group_spacing);
            let right_rect = row_rect.with_min_x(modes_rect.right() + group_spacing);

            draw_cluster(
                ui,
                left_rect,
                egui::Layout::left_to_right(egui::Align::Center),
                layout.left,
                state,
                output,
            );
            bar_group_scope(ui, modes_rect, group_height, |ui| {
                toolbar_group_shell(ui, modes_rect.width(), |ui| {
                    segmented_mode_control(ui, state);
                });
            });
            draw_cluster(
                ui,
                right_rect,
                egui::Layout::right_to_left(egui::Align::Center),
                layout.right,
                state,
                output,
            );
        });
}

/// Draw the groups at one end of the bar in `rect`, in `direction` from that end.
fn draw_cluster(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    direction: egui::Layout,
    cluster: Vec<Slot>,
    state: &mut UiState,
    output: &mut UiOutput,
) {
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(rect).layout(direction),
        |ui| {
            ui.set_height(size::TOOLBAR_GROUP_HEIGHT);
            ui.spacing_mut().item_spacing.x = size::TOOLBAR_GROUP_SPACING;
            for Slot { group, folded } in cluster {
                match folded {
                    Some(face) => draw_folded_group(ui, state, output, group, face),
                    // A dropdown draws a box of its own.
                    None if group == Group::UvSet => draw_tiles(ui, state, output, group),
                    None => draw_group(ui, state, output, group),
                }
            }
        },
    );
}

/// A group's box with its tiles side by side.
fn draw_group(ui: &mut egui::Ui, state: &mut UiState, output: &mut UiOutput, group: Group) {
    toolbar_group_shell(ui, group.width(state.mode, state), |ui| {
        draw_tiles(ui, state, output, group);
    });
}

/// A group folded into one button, which opens the group underneath itself. The
/// tiles there are the ones a wider window has on the bar, so they work the same
/// way, right-click included, and the row stays open until a click outside it.
fn draw_folded_group(
    ui: &mut egui::Ui,
    state: &mut UiState,
    output: &mut UiOutput,
    group: Group,
    face: FoldedFace,
) {
    let popup_id = egui::Id::new(("toolbar_folded_group", group));
    let open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    toolbar_group_shell(ui, icon_group_width(1), |ui| {
        let button = folded_tile_button(
            ui,
            face.icon,
            face.lit || open,
            Tip::new(face.title)
                .describe(face.description)
                .folded()
                .page(face.page),
        );
        egui::Popup::menu(&button)
            .id(popup_id)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| draw_group(ui, state, output, group));
    });
}

/// The tiles of one group, laid out in the order they read.
fn draw_tiles(ui: &mut egui::Ui, state: &mut UiState, output: &mut UiOutput, group: Group) {
    match group {
        Group::Menu => menu_tile(ui, state, output),
        Group::Wireframe => wireframe_tile(ui, state),
        Group::Shading => shading_tiles(ui, state),
        Group::Material => material_tiles(ui, state),
        Group::Geometry => geometry_tiles(ui, state),
        Group::Views => diagnostic_view_tiles(ui, state),
        Group::UvShading => uv_shading_tiles(ui, state),
        Group::TextureChannels => texture_channel_segments(ui, state),
        Group::Tool => tool_tile(ui, state),
        Group::SidePanels => side_panels_tile(ui, state),
        Group::Projection => projection_tile(ui, state),
        Group::Display => display_tiles(ui, state),
        Group::UvSet => uv_set_picker(ui, state),
        Group::Help => help_tile(ui, state),
    }
}

/// The one button a folded group shows.
struct FoldedFace {
    /// What is picked in a group that is one choice; a fixed icon for a group of
    /// separate switches.
    icon: &'static AppIcon,
    /// Whether any of the group's tiles would be lit, so a narrow window still says
    /// that something in there is on.
    lit: bool,
    title: Key,
    description: Key,
    page: Page,
}

/// What `group` shows while it is folded. `None` for the groups that never fold.
fn folded_face(group: Group, state: &UiState) -> Option<FoldedFace> {
    let on = |flag: bool, control: ViewControl| flag && state.overridden(control).is_none();
    match group {
        Group::Shading => {
            let tile = ShadingTile::of(state.shading_mode);
            Some(FoldedFace {
                icon: tile.icon,
                lit: on(true, tile.control)
                    || on(state.debug.render_backfaces, ViewControl::Backfaces),
                title: keys::ui_toolbar::FOLDED_SHADING,
                description: keys::ui_toolbar::FOLDED_SHADING_DESCRIPTION,
                page: Page::Shading,
            })
        }
        Group::Material => Some(FoldedFace {
            icon: material_icon(state.debug.active_material),
            lit: on(
                state.shows_material(state.debug.active_material),
                ViewControl::SurfacePaint,
            ),
            title: keys::ui_toolbar::FOLDED_MATERIAL,
            description: keys::ui_toolbar::FOLDED_MATERIAL_DESCRIPTION,
            page: Page::PanelsMaterialMode,
        }),
        Group::Geometry => Some(FoldedFace {
            icon: &ICON_NORMALS_FACE,
            lit: on(state.debug.face_normals, ViewControl::FaceNormals)
                || on(state.debug.vertex_normals, ViewControl::VertexNormals)
                || on(state.debug.uv_seams, ViewControl::UvSeams),
            title: keys::ui_toolbar::FOLDED_GEOMETRY,
            description: keys::ui_toolbar::FOLDED_GEOMETRY_DESCRIPTION,
            page: Page::Overlays,
        }),
        Group::Views => {
            let shown = state.shown_diagnostic();
            Some(FoldedFace {
                icon: diagnostic_view_icon(shown.or_else(|| diagnostic_views(state.mode).next())?),
                lit: shown.is_some(),
                title: keys::ui_toolbar::FOLDED_VIEWS,
                description: keys::ui_toolbar::FOLDED_VIEWS_DESCRIPTION,
                page: Page::AudViews,
            })
        }
        Group::Display => Some(FoldedFace {
            icon: &ICON_EYE_OPEN,
            lit: state.show_axis_gizmo
                || on(state.debug.show_bounding_box, ViewControl::BoundingBox)
                || on(state.debug.show_pivot, ViewControl::Pivot)
                || on(state.show_grid, ViewControl::Grid)
                || (state.has_bones && on(state.debug.show_skeleton, ViewControl::Skeleton))
                || (state.has_colliders && on(state.show_colliders, ViewControl::Colliders)),
            title: keys::ui_toolbar::FOLDED_DISPLAY,
            description: keys::ui_toolbar::FOLDED_DISPLAY_DESCRIPTION,
            page: Page::Viewport,
        }),
        Group::Menu
        | Group::Wireframe
        | Group::UvShading
        | Group::TextureChannels
        | Group::Tool
        | Group::SidePanels
        | Group::Projection
        | Group::UvSet
        | Group::Help => None,
    }
}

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
fn menu_tile(ui: &mut egui::Ui, state: &mut UiState, output: &mut UiOutput) {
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

/// Show Wireframe, alone in a group: the independent wireframe-overlay toggle,
/// with its options panel. A group of its own rather than a tile in the shading
/// group, because it is not a shading mode — it draws over whichever one is
/// selected, and sitting beside the radio made it read as a fourth choice.
fn wireframe_tile(ui: &mut egui::Ui, state: &mut UiState) {
    let overridden = state.override_reason(ViewControl::WireframeOverlay);
    option_toggle(
        ui,
        &ICON_SHADING_WIRE,
        &mut state.debug.wireframe_overlay,
        &mut state.panels_open,
        OptionPanel::Wireframe,
        Tip::new(keys::ui_toolbar::SHOW_WIREFRAME)
            .describe(keys::ui_toolbar::SHOW_WIREFRAME_DESCRIPTION)
            .shortcut(shortcut::WIREFRAME_OVERLAY)
            .page(Page::Shading),
        overridden,
    );
}

/// What the tile picking a shading mode shows and says.
struct ShadingTile {
    control: ViewControl,
    icon: &'static AppIcon,
    title: Key,
    description: Key,
    /// The key that picks it too.
    key: &'static str,
}

impl ShadingTile {
    fn of(mode: ShadingMode) -> Self {
        match mode {
            ShadingMode::Wireframe => Self {
                control: ViewControl::WireframeShading,
                icon: &ICON_SHADING_WIRE_ONLY,
                title: keys::ui_toolbar::WIREFRAME_ONLY,
                description: keys::ui_toolbar::WIREFRAME_ONLY_DESCRIPTION,
                key: shortcut::WIREFRAME_ONLY,
            },
            ShadingMode::Unlit => Self {
                control: ViewControl::UnlitShading,
                icon: &ICON_SHADING_UNLIT,
                title: keys::ui_toolbar::UNLIT,
                description: keys::ui_toolbar::UNLIT_DESCRIPTION,
                key: shortcut::UNLIT,
            },
            // Shaded mode is environment-lit PBR; its IBL on/off + environment
            // options live on the dedicated IBL button in the status bar.
            ShadingMode::Shaded => Self {
                control: ViewControl::ShadedShading,
                icon: &ICON_SHADING_SHADED,
                title: keys::ui_toolbar::SHADED,
                description: keys::ui_toolbar::SHADED_DESCRIPTION,
                key: shortcut::SHADED,
            },
        }
    }
}

/// Shading group: the mutually-exclusive shading modes (wireframe-only / unlit /
/// shaded), then the independent "Backface Rendering" toggle, which can be on
/// regardless of which shading mode is selected. A flat view leaves Unlit and
/// Shaded looking the same, and an overdraw view all three, so those grey out
/// (`state::view_rules`).
fn shading_tiles(ui: &mut egui::Ui, state: &mut UiState) {
    // 1-3. Shading mode — radio selection; exactly one is active.
    for mode in [
        ShadingMode::Wireframe,
        ShadingMode::Unlit,
        ShadingMode::Shaded,
    ] {
        let tile = ShadingTile::of(mode);
        if view_toggle(
            ui,
            tile.icon,
            state.shading_mode == mode,
            Tip::new(tile.title)
                .describe(tile.description)
                .shortcut(tile.key)
                .page(Page::Shading),
            state.override_reason(tile.control),
        )
        .clicked()
        {
            state.shading_mode = mode;
        }
    }

    // 4. Backface Rendering — independent toggle; off (default) culls back
    // faces, on draws the mesh double-sided.
    if view_toggle(
        ui,
        &ICON_BACKFACE,
        state.debug.render_backfaces,
        Tip::new(keys::ui_toolbar::BACKFACE_RENDERING)
            .describe(keys::ui_toolbar::BACKFACE_RENDERING_DESCRIPTION)
            .page(Page::Shading),
        state.override_reason(ViewControl::Backfaces),
    )
    .clicked()
    {
        state.debug.render_backfaces = !state.debug.render_backfaces;
    }
}

/// UV-shading group (UV mode only): a radio selection of how the 2D UV view
/// shades the layout — wire-only, solid-shaded islands, or a unique color per
/// island. Exactly one is active; the UV edges are drawn in every mode.
fn uv_shading_tiles(ui: &mut egui::Ui, state: &mut UiState) {
    let wire = state.uv_shading_mode == UvShadingMode::Wire;
    let shaded = state.uv_shading_mode == UvShadingMode::Shaded;
    let islands = state.uv_shading_mode == UvShadingMode::Islands;

    if icon_toggle_button(
        ui,
        &ICON_UV_WIRE,
        wire,
        Tip::new(keys::ui_toolbar::UV_WIRE)
            .describe(keys::ui_toolbar::UV_WIRE_DESCRIPTION)
            .page(Page::Uv),
    )
    .clicked()
    {
        state.uv_shading_mode = UvShadingMode::Wire;
    }
    if icon_toggle_button(
        ui,
        &ICON_UV_SHADED,
        shaded,
        Tip::new(keys::ui_toolbar::UV_SHADED)
            .describe(keys::ui_toolbar::UV_SHADED_DESCRIPTION)
            .page(Page::Uv),
    )
    .clicked()
    {
        state.uv_shading_mode = UvShadingMode::Shaded;
    }
    if icon_toggle_button(
        ui,
        &ICON_UV_ISLANDS,
        islands,
        Tip::new(keys::ui_toolbar::UV_ISLANDS)
            .describe(keys::ui_toolbar::UV_ISLANDS_DESCRIPTION)
            .page(Page::Uv),
    )
    .clicked()
    {
        state.uv_shading_mode = UvShadingMode::Islands;
    }
}

/// The icon of the tile that shows `material`.
fn material_icon(material: ActiveMaterial) -> &'static AppIcon {
    match material {
        ActiveMaterial::Source => &ICON_SHADING_TEXTURE,
        ActiveMaterial::UvChecker => &ICON_UV,
        ActiveMaterial::VertexColors => &ICON_VERTEX_COLORS,
        ActiveMaterial::Buffers => &ICON_BUFFERS,
        ActiveMaterial::SkinWeights => &ICON_SKIN_WEIGHTS,
    }
}

/// Active-material group: a radio selection of which material the filled faces
/// show — source material, UV checker, vertex colors, a buffer-inspection view,
/// or (for a skinned model only) the skin-weight heat map. The UV-checker,
/// vertex-color and buffers buttons each retain their right-click options panel.
///
/// In Aud and Opt it is one choice with the diagnostic views that follow it:
/// those paint the surface too, so only one of the two groups can be what is on
/// screen. A tile is lit only while it is the one painting the model
/// ([`UiState::shows_material`]), and picking it ends any diagnostic view.
fn material_tiles(ui: &mut egui::Ui, state: &mut UiState) {
    // Wireframe Only draws no surface for any of them to paint.
    let overridden = state.override_reason(ViewControl::SurfacePaint);
    let source = state.shows_material(ActiveMaterial::Source);
    let buffers_active = state.shows_material(ActiveMaterial::Buffers);

    let source_material = view_toggle(
        ui,
        material_icon(ActiveMaterial::Source),
        source,
        Tip::new(keys::ui_toolbar::SOURCE_MATERIAL)
            .describe(keys::ui_toolbar::SOURCE_MATERIAL_DESCRIPTION)
            .cycles()
            .with_options()
            .page(Page::PanelsMaterialMode),
        overridden.clone(),
    );
    if source_material.clicked() {
        // First click activates the source-material shading; clicking again
        // while already active cycles Source -> Standard -> Unique -> Source.
        if source {
            state.debug.material_mode = state.debug.material_mode.next();
        } else {
            pick_material(state, ActiveMaterial::Source);
        }
    }
    if source_material.secondary_clicked() {
        state.panels_open.toggle(OptionPanel::MaterialMode);
    }

    let uv = view_toggle(
        ui,
        material_icon(ActiveMaterial::UvChecker),
        state.shows_material(ActiveMaterial::UvChecker),
        Tip::new(keys::ui_toolbar::UV_CHECKER)
            .describe(keys::ui_toolbar::UV_CHECKER_DESCRIPTION)
            .with_options()
            .page(Page::PanelsUvChecker),
        overridden.clone(),
    );
    if uv.clicked() {
        pick_material(state, ActiveMaterial::UvChecker);
    }
    if uv.secondary_clicked() {
        state.panels_open.toggle(OptionPanel::UvChecker);
    }

    let vertex_colors = view_toggle(
        ui,
        material_icon(ActiveMaterial::VertexColors),
        state.shows_material(ActiveMaterial::VertexColors),
        Tip::new(keys::ui_toolbar::VERTEX_COLORS)
            .describe(keys::ui_toolbar::VERTEX_COLORS_DESCRIPTION)
            .with_options()
            .page(Page::PanelsVertexColors),
        overridden.clone(),
    );
    if vertex_colors.clicked() {
        pick_material(state, ActiveMaterial::VertexColors);
    }
    if vertex_colors.secondary_clicked() {
        state.panels_open.toggle(OptionPanel::VertexColors);
    }

    let buffers = view_toggle(
        ui,
        material_icon(ActiveMaterial::Buffers),
        buffers_active,
        Tip::new(keys::ui_toolbar::BUFFERS)
            .describe(keys::ui_toolbar::BUFFERS_DESCRIPTION)
            .cycles()
            .with_options()
            .page(Page::PanelsBuffers),
        overridden.clone(),
    );
    if buffers.clicked() {
        // First click activates the buffer-inspection view; clicking again
        // while already active cycles through the individual buffers.
        if buffers_active {
            state.debug.buffer_view = state.debug.buffer_view.next();
        } else {
            pick_material(state, ActiveMaterial::Buffers);
        }
    }
    if buffers.secondary_clicked() {
        state.panels_open.toggle(OptionPanel::BufferView);
    }

    // Skin weights — offered only for a model that actually carries them, the
    // same rule as the skeleton toggle. No options panel: the ramp is fixed
    // and what it paints is chosen in the Outliner.
    if state.has_skin
        && view_toggle(
            ui,
            material_icon(ActiveMaterial::SkinWeights),
            state.shows_material(ActiveMaterial::SkinWeights),
            Tip::new(keys::ui_toolbar::SKIN_WEIGHTS)
                .describe(keys::ui_toolbar::SKIN_WEIGHTS_DESCRIPTION)
                .page(Page::PanelsMaterialMode),
            overridden,
        )
        .clicked()
    {
        pick_material(state, ActiveMaterial::SkinWeights);
    }
}

/// Make `material` the one painting the model, ending a diagnostic view where
/// the two groups are one choice. Elsewhere the views' setting is left alone: it
/// is Aud's and Opt's, and the 3D workspace does not show it.
fn pick_material(state: &mut UiState, material: ActiveMaterial) {
    state.debug.active_material = material;
    if state.mode.shows_diagnostic_views() {
        state.aud.view = None;
    }
}

/// Geometry-debug group: the face- and vertex-normal line overlays and the UV-seam
/// edges. Independent toggles — any combination can be active — and each retains its
/// own options panel.
fn geometry_tiles(ui: &mut egui::Ui, state: &mut UiState) {
    let face_overridden = state.override_reason(ViewControl::FaceNormals);
    let vertex_overridden = state.override_reason(ViewControl::VertexNormals);
    let seams_overridden = state.override_reason(ViewControl::UvSeams);
    option_toggle(
        ui,
        &ICON_NORMALS_FACE,
        &mut state.debug.face_normals,
        &mut state.panels_open,
        OptionPanel::FaceNormals,
        Tip::new(keys::ui_toolbar::FACE_NORMALS)
            .describe(keys::ui_toolbar::FACE_NORMALS_DESCRIPTION)
            .page(Page::PanelsFaceNormals),
        face_overridden,
    );
    option_toggle(
        ui,
        &ICON_NORMALS_VERTEX,
        &mut state.debug.vertex_normals,
        &mut state.panels_open,
        OptionPanel::VertexNormals,
        Tip::new(keys::ui_toolbar::VERTEX_NORMALS)
            .describe(keys::ui_toolbar::VERTEX_NORMALS_DESCRIPTION)
            .page(Page::PanelsVertexNormals),
        vertex_overridden,
    );
    option_toggle(
        ui,
        &ICON_UV_SEAM,
        &mut state.debug.uv_seams,
        &mut state.panels_open,
        OptionPanel::UvSeams,
        Tip::new(keys::ui_toolbar::UV_SEAMS)
            .describe(keys::ui_toolbar::UV_SEAMS_DESCRIPTION)
            .page(Page::PanelsUvSeams),
        seams_overridden,
    );
}

/// View group: the bounding box (with its options panel), the object pivot marker,
/// the axis gizmo, and the floor grid, with the skeleton after the bounding box
/// for a rigged model and the colliders at the end for one with collision
/// meshes. The bounding box and pivot draw in the 3D scene; the gizmo and grid
/// are independent display toggles.
fn display_tiles(ui: &mut egui::Ui, state: &mut UiState) {
    let box_overridden = state.override_reason(ViewControl::BoundingBox);
    let skeleton_overridden = state.override_reason(ViewControl::Skeleton);
    let colliders_overridden = state.override_reason(ViewControl::Colliders);
    option_toggle(
        ui,
        &ICON_BBOX,
        &mut state.debug.show_bounding_box,
        &mut state.panels_open,
        OptionPanel::BoundingBox,
        Tip::new(keys::ui_toolbar::BOUNDING_BOX)
            .describe(keys::ui_toolbar::BOUNDING_BOX_DESCRIPTION)
            .page(Page::PanelsBoundingBox),
        box_overridden,
    );

    // Skeleton overlay — hidden entirely for a model with no bones, rather
    // than shown disabled: an unrigged mesh has nothing to say about it.
    if state.has_bones {
        option_toggle(
            ui,
            &ICON_NODE_BONE,
            &mut state.debug.show_skeleton,
            &mut state.panels_open,
            OptionPanel::Skeleton,
            Tip::new(keys::ui_toolbar::SKELETON)
                .describe(keys::ui_toolbar::SKELETON_DESCRIPTION)
                .page(Page::PanelsSkeleton),
            skeleton_overridden,
        );
    }

    // Pivot marker — a plain on/off toggle (no options), sitting between the
    // bounding box and the axis gizmo.
    view_toggle(
        ui,
        &ICON_PIVOT,
        state.debug.show_pivot,
        Tip::new(keys::ui_toolbar::PIVOT)
            .describe(keys::ui_toolbar::PIVOT_DESCRIPTION)
            .page(Page::Overlays),
        state.override_reason(ViewControl::Pivot),
    )
    .clicked()
    .then(|| state.debug.show_pivot = !state.debug.show_pivot);

    icon_toggle_button(
        ui,
        &ICON_AXIS_GIZMO,
        state.show_axis_gizmo,
        Tip::new(keys::ui_toolbar::AXIS_GIZMO)
            .describe(keys::ui_toolbar::AXIS_GIZMO_DESCRIPTION)
            .page(Page::Viewport),
    )
    .clicked()
    .then(|| state.show_axis_gizmo = !state.show_axis_gizmo);

    view_toggle(
        ui,
        &ICON_GRID,
        state.show_grid,
        Tip::new(keys::ui_toolbar::GRID)
            .describe(keys::ui_toolbar::GRID_DESCRIPTION)
            .shortcut(shortcut::GRID)
            .page(Page::Viewport),
        state.override_reason(ViewControl::Grid),
    )
    .clicked()
    .then(|| state.show_grid = !state.show_grid);

    // Collision meshes — like the skeleton, hidden entirely for a model with
    // none. The menu's Preferences > Colliders opens the same options panel,
    // because the names that make this tile appear have to be reachable
    // while it is not there.
    if state.has_colliders {
        option_toggle(
            ui,
            &ICON_COLLIDERS,
            &mut state.show_colliders,
            &mut state.panels_open,
            OptionPanel::Colliders,
            Tip::new(keys::ui_toolbar::COLLIDERS)
                .describe(keys::ui_toolbar::COLLIDERS_DESCRIPTION)
                .page(Page::PanelsColliders),
            colliders_overridden,
        );
    }
}

/// Side-panel toggle group (every workspace): one button opening the Outliner (left) and
/// the Inspector (right) together. They are two halves of one workflow — the
/// Outliner picks a row, the Inspector describes it — so they share a toggle, and
/// it shows highlighted while they're open.
fn side_panels_tile(ui: &mut egui::Ui, state: &mut UiState) {
    if icon_toggle_button(
        ui,
        &ICON_OUTLINER,
        state.side_panels_open,
        Tip::new(keys::ui_toolbar::SIDE_PANELS)
            .describe(keys::ui_toolbar::SIDE_PANELS_DESCRIPTION)
            .page(Page::OutlinerInspector),
    )
    .clicked()
    {
        state.side_panels_open = !state.side_panels_open;
    }
}

/// The viewport tool toggle: View (camera only) or Select (clicking picks).
///
/// Innermost of the right-hand cluster, nearest the centre, because it is the
/// one tile there that changes what the *mouse* does rather than what is drawn -
/// and it is reached often enough to want the shorter travel.
fn tool_tile(ui: &mut egui::Ui, state: &mut UiState) {
    if icon_toggle_button(
        ui,
        &ICON_SELECT,
        state.tool == ViewportTool::Select,
        Tip::new(keys::ui_toolbar::SELECT_TOOL)
            .describe(keys::ui_toolbar::SELECT_TOOL_DESCRIPTION)
            .shortcut(shortcut::SELECT_TOOL)
            .page(Page::Selection),
    )
    .clicked()
    {
        state.tool = state.tool.toggled();
    }
}

/// The diagnostic views `mode` has on its toolbar, in the order of their tiles. Opt
/// has no Issues view: it has no findings to show.
fn diagnostic_views(mode: WorkspaceMode) -> impl Iterator<Item = DiagnosticView> {
    [
        DiagnosticView::Issues,
        DiagnosticView::TexelDensity,
        DiagnosticView::TriangleDensity,
        DiagnosticView::UvStretch,
        DiagnosticView::Overdraw,
        DiagnosticView::QuadOverdraw,
    ]
    .into_iter()
    .filter(move |view| *view != DiagnosticView::Issues || mode != WorkspaceMode::Opt)
}

/// The icon of the tile that shows `view`.
fn diagnostic_view_icon(view: DiagnosticView) -> &'static AppIcon {
    match view {
        DiagnosticView::Issues => &ICON_AUD_ISSUES,
        DiagnosticView::TexelDensity => &ICON_AUD_TEXEL_DENSITY,
        DiagnosticView::TriangleDensity => &ICON_AUD_TRIANGLE_DENSITY,
        DiagnosticView::UvStretch => &ICON_AUD_UV_STRETCH,
        DiagnosticView::Overdraw => &ICON_AUD_OVERDRAW,
        DiagnosticView::QuadOverdraw => &ICON_AUD_QUAD_OVERDRAW,
    }
}

/// The diagnostic views: the two density heat maps and the two overdraw counts,
/// plus — in Aud — the focused finding's offenders over neutral clay. Picking a
/// finding switches to the view that shows it best; these switch by hand. The
/// views' settings are the matching checks' own, in the profile.
///
/// Opt shows the same views, on both meshes it compares, so a LOD's density and
/// overdraw read against the source's. It has no findings to show, so there the
/// Issues tile is left out. One setting serves both workspaces, as every other
/// viewport control on this bar does.
///
/// The group is one choice with the material group before it: both paint the
/// surface, so a view lights here only while it is what is on screen
/// ([`UiState::shown_diagnostic`]), and a material tile is how a view is left.
fn diagnostic_view_tiles(ui: &mut egui::Ui, state: &mut UiState) {
    // A density map paints the surface, which Wireframe Only does not draw; the
    // overdraw views replace the whole view, and Issues still draws its edges
    // and dots, so those stay live.
    let surface_overridden = state.override_reason(ViewControl::SurfacePaint);
    for view in diagnostic_views(state.mode) {
        let (title, description) = crate::audit_labels::view(view);
        // The overdraw views need a blendable half-float target; disabled,
        // with the reason, on an adapter without one (invariant 4).
        let supported = state.aud.view_supported(view, &state.capabilities);
        let overridden = matches!(
            view,
            DiagnosticView::TexelDensity
                | DiagnosticView::TriangleDensity
                | DiagnosticView::UvStretch
        )
        .then(|| surface_overridden.clone())
        .flatten();
        let tile = ui
            .add_enabled_ui(supported, |ui| {
                view_toggle(
                    ui,
                    diagnostic_view_icon(view),
                    state.shown_diagnostic() == Some(view),
                    Tip::new(title).describe(description).page(Page::AudViews),
                    overridden,
                )
            })
            .inner;
        if !supported {
            tip_disabled(tile.response, title, keys::ui_audit::VIEW_UNSUPPORTED);
        } else if tile.clicked() {
            state.aud.view = Some(view);
        }
    }
}

/// The tooltip a capability-disabled tile shows: its name, and why it is off.
fn tip_disabled(
    response: egui::Response,
    title: review_localization::Key,
    reason: review_localization::Key,
) {
    response.on_disabled_hover_ui(|ui| crate::widgets::tip_body(ui, title, reason));
}

/// Help, alone in a group at the far right of the bar.
///
/// Its own group rather than sharing the side panels' one: every other tile on
/// the bar changes what you are looking at, and Help changes nothing - it is the
/// way *out* of the viewer, so it reads better as the thing past the end of the
/// tools than as one of them. Being last also gives it a fixed home, which is
/// what a control you reach for when you are lost needs most.
///
/// Left-click only: `F1` and each panel's own `?` are the context-sensitive ways
/// in, so there is nothing for a right-click to open here.
fn help_tile(ui: &mut egui::Ui, state: &mut UiState) {
    if icon_toggle_button(
        ui,
        &ICON_HELP,
        state.help.open,
        Tip::new(keys::ui_toolbar::HELP)
            .describe(keys::ui_toolbar::HELP_DESCRIPTION)
            .page(Page::Index),
    )
    .clicked()
    {
        if state.help.open {
            state.help.open = false;
        } else {
            state.help.open_contents();
        }
    }
}

/// The projection toggle: left-click switches between the perspective and
/// orthographic cameras, right-click opens the Camera options (field of view and
/// gesture speeds). It is the one tile about the camera, so its tooltip is where
/// the two ways of moving it that no button stands for are told.
fn projection_tile(ui: &mut egui::Ui, state: &mut UiState) {
    let (icon, tooltip) = match state.projection_mode {
        ViewProjectionMode::Perspective => (
            &ICON_VIEW_PERSPECTIVE,
            Tip::new(keys::ui_toolbar::PERSPECTIVE)
                .describe(keys::ui_toolbar::PERSPECTIVE_DESCRIPTION),
        ),
        ViewProjectionMode::Orthographic => (
            &ICON_VIEW_ORTHO,
            Tip::new(keys::ui_toolbar::ORTHOGRAPHIC)
                .describe(keys::ui_toolbar::ORTHOGRAPHIC_DESCRIPTION),
        ),
    };

    let projection = icon_toggle_button(
        ui,
        icon,
        false,
        tooltip
            .note(keys::ui_toolbar::camera_frame(key_name(shortcut::FRAME)))
            .note(keys::ui_toolbar::CAMERA_FLY)
            .with_options()
            .page(Page::PanelsCamera),
    );
    if projection.clicked() {
        state.projection_mode = match state.projection_mode {
            ViewProjectionMode::Perspective => ViewProjectionMode::Orthographic,
            ViewProjectionMode::Orthographic => ViewProjectionMode::Perspective,
        };
    }
    if projection.secondary_clicked() {
        state.panels_open.toggle(OptionPanel::Camera);
    }
}

/// The UV-set dropdown shown on the right of the toolbar in UV mode: lists the
/// model's UV sets in source-file order and selects which one the UV view draws.
/// Hidden when the model carries no UV sets.
fn uv_set_picker(ui: &mut egui::Ui, state: &mut UiState) {
    if state.uv_sets.is_empty() {
        return;
    }
    // Keep the selected channel in range (a reload may have shrunk the set list).
    let count = state.uv_sets.len() as u32;
    if state.uv_view_channel >= count {
        state.uv_view_channel = 0;
    }

    // Route through the shared combo helper so the closed button and its popup
    // read identically to the option-panel dropdowns (fill, rounding, padding,
    // font, and the no-blue-fill selection treatment).
    let width = size::TOOLBAR_UV_DROPDOWN_WIDTH;
    let labels = state.uv_sets.clone();
    let selected = labels[state.uv_view_channel as usize].clone();
    compact_combo(ui, "uv_set_picker", width, selected, |ui| {
        for (channel, label) in labels.iter().enumerate() {
            ui.selectable_value(&mut state.uv_view_channel, channel as u32, label);
        }
    });
}

/// What the Aud segment's pill shows, if anything: the count of failing Error
/// and Warning checks in the worst one's colour, or a quiet "..." while a re-run
/// replaces a count already shown. A first run with nothing shown yet shows
/// nothing, so the segment does not widen only to shrink back at zero.
fn aud_bubble(state: &UiState) -> Option<(Option<review_audit::Severity>, String)> {
    let summary = state.aud.report.as_ref().map(|report| &report.summary);
    let count = summary.map_or(0, review_audit::AuditSummary::attention_count);
    if count == 0 {
        return None;
    }
    if state.aud.running {
        return Some((
            None,
            review_localization::tr(crate::keys::ui_audit::BUBBLE_RUNNING_TEXT).into_owned(),
        ));
    }
    let worst = summary.and_then(review_audit::AuditSummary::attention_worst);
    Some((worst, count.to_string()))
}

/// How much wider the Aud segment is this frame: its pill's room while it has
/// one, nothing otherwise.
fn aud_bubble_room(state: &UiState) -> f32 {
    if aud_bubble(state).is_some() {
        size::AUD_BUBBLE_ROOM
    } else {
        0.0
    }
}

fn segmented_mode_control(ui: &mut egui::Ui, state: &mut UiState) {
    for workspace in WorkspaceMode::ALL {
        match workspace {
            WorkspaceMode::Aud => aud_segment(ui, state),
            _ => mode_segment(ui, &mut state.mode, workspace),
        }
    }
}

/// The Aud segment: its label, and beside it a pill counting the checks the
/// model fails at Warning or Error, in the worst one's colour. Shown from every
/// workspace, since the audit runs on every load; hidden at zero, when the
/// segment is as wide as its neighbours (see [`aud_bubble`]).
fn aud_segment(ui: &mut egui::Ui, state: &mut UiState) {
    let width = size::MODE_SEGMENT_WIDTH + aud_bubble_room(state);
    let selected = state.mode == WorkspaceMode::Aud;
    let label = review_localization::tr(labels::workspace(WorkspaceMode::Aud));
    let summary = state.aud.report.as_ref().map(|report| &report.summary);
    let bubble = aud_bubble(state);

    // The label shifts left to share the segment with the pill when there is
    // one, and sits centred like its neighbours when there is not.
    let response = segment_button(ui, "", selected, width);
    let rect = response.rect;
    let painter = ui.painter();
    let text_color = if selected {
        color::TEXT_PRIMARY
    } else {
        color::TEXT_SEGMENT_IDLE
    };
    let label_center = match bubble {
        Some(_) => egui::pos2(
            rect.left() + size::MODE_SEGMENT_WIDTH * 0.5 + size::AUD_BUBBLE_PAD_X,
            rect.center().y,
        ),
        None => rect.center(),
    };
    painter.text(
        label_center,
        egui::Align2::CENTER_CENTER,
        label.as_ref(),
        egui::FontId::proportional(crate::theme::font::MODE_SEGMENT),
        text_color,
    );
    if let Some((worst, text)) = &bubble {
        let font = egui::FontId::proportional(size::AUD_BUBBLE_FONT);
        let galley = painter.layout_no_wrap(text.clone(), font, color::AUDIT_BUBBLE_TEXT);
        let pill_width =
            (galley.size().x + size::AUD_BUBBLE_PAD_X * 2.0).max(size::AUD_BUBBLE_MIN_WIDTH);
        let pill = egui::Rect::from_center_size(
            egui::pos2(
                rect.right() - size::AUD_BUBBLE_PAD_X - pill_width * 0.5,
                rect.center().y,
            ),
            egui::vec2(pill_width, size::AUD_BUBBLE_HEIGHT),
        );
        let fill = match worst {
            Some(severity) => crate::panels::outliner::severity_color(*severity),
            None => color::TEXT_MUTED,
        };
        painter.rect_filled(pill, size::AUD_BUBBLE_HEIGHT * 0.5, fill);
        painter.galley(
            pill.center() - galley.size() * 0.5,
            galley,
            color::AUDIT_BUBBLE_TEXT,
        );
    }

    let errors = summary.map_or(0, |summary| {
        summary.failed[review_audit::Severity::Error.index()]
    });
    let warnings = summary.map_or(0, |summary| {
        summary.failed[review_audit::Severity::Warning.index()]
    });
    let title: egui::WidgetText = if state.aud.running {
        keys::ui_audit::BUBBLE_RUNNING.into()
    } else if summary.is_some() {
        keys::ui_audit::Bubble {
            errors: f64::from(errors),
            warnings: f64::from(warnings),
        }
        .text()
        .into()
    } else {
        labels::workspace_tip(WorkspaceMode::Aud).0.into()
    };
    if tip(response, workspace_tooltip(WorkspaceMode::Aud, title)).clicked() {
        state.mode = WorkspaceMode::Aud;
    }
}

fn mode_segment(ui: &mut egui::Ui, mode: &mut WorkspaceMode, value: WorkspaceMode) {
    let width = size::MODE_SEGMENT_WIDTH;
    let label = review_localization::tr(labels::workspace(value));
    let response = segment_button(ui, label.as_ref(), *mode == value, width);
    let title = labels::workspace_tip(value).0;
    if tip(response, workspace_tooltip(value, title)).clicked() {
        *mode = value;
    }
}

/// What a workspace's button says it is for, under `title`.
fn workspace_tooltip(mode: WorkspaceMode, title: impl Into<egui::WidgetText>) -> Tip {
    Tip::new(title)
        .describe(labels::workspace_tip(mode).1)
        .primary_shortcut(mode.number().to_string())
        .page(crate::workspace_help_page(mode))
}

/// The channels the viewed texture has to show. `A` is one of them only when the
/// image carries alpha, which a decoded source with 2 (grey and alpha) or 4 (RGBA)
/// channels does.
fn texture_channels(state: &UiState) -> impl Iterator<Item = TextureChannelView> + use<> {
    let has_alpha = state
        .texture_pool
        .get(state.texture_view.selected)
        .is_some_and(|entry| matches!(entry.image.source_channels, 2 | 4));
    TextureChannelView::ALL
        .into_iter()
        .filter(move |channel| *channel != TextureChannelView::A || has_alpha)
}

/// Channel radio group (RGB / R / G / B / A) shown on the left of the toolbar in
/// Texture mode: selects which channel of the viewed texture the Tex viewport
/// displays. Exactly one is active.
fn texture_channel_segments(ui: &mut egui::Ui, state: &mut UiState) {
    // An image without the channel that was picked for the last one shows its full
    // color, rather than leaving a segment that is not there selected.
    if !texture_channels(state).any(|channel| channel == state.texture_view.channel) {
        state.texture_view.channel = TextureChannelView::Rgb;
    }
    for channel in texture_channels(state) {
        let selected = state.texture_view.channel == channel;
        let label = review_localization::tr(channel.label());
        let width = size::TEXTURE_CHANNEL_SEGMENT_WIDTH;
        if segment_button(ui, label.as_ref(), selected, width).clicked() {
            state.texture_view.channel = channel;
        }
    }
}
