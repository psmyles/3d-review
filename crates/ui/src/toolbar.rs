//! The top toolbar: the application menu, the wireframe overlay, the shading-mode
//! group, debug-view group, Aud's and Opt's diagnostic views, the workspace segments, and the
//! gizmo/grid/projection group, with the side-panels toggle and then Help closing
//! out the right-hand end. Emits panel-open intents by mutating [`UiState`] in
//! place, and the menu's commands as a [`MenuIntent`].

use review_render::{ActiveMaterial, ShadingMode, UvShadingMode};

use crate::assets::{
    ICON_AXIS_GIZMO, ICON_BACKFACE, ICON_BBOX, ICON_BUFFERS, ICON_COLLIDERS, ICON_GRID, ICON_HELP,
    ICON_MENU, ICON_NODE_BONE, ICON_NORMALS_FACE, ICON_NORMALS_VERTEX, ICON_OUTLINER, ICON_PIVOT,
    ICON_SELECT, ICON_SHADING_SHADED, ICON_SHADING_TEXTURE, ICON_SHADING_UNLIT, ICON_SHADING_WIRE,
    ICON_SHADING_WIRE_ONLY, ICON_SKIN_WEIGHTS, ICON_UV, ICON_UV_ISLANDS, ICON_UV_SEAM,
    ICON_UV_SHADED, ICON_UV_WIRE, ICON_VERTEX_COLORS, ICON_VIEW_ORTHO, ICON_VIEW_PERSPECTIVE,
};
use crate::docs::Page;
use crate::keys;
use crate::labels;
use crate::state::{
    MenuIntent, OptionPanel, TextureChannelView, UiOutput, UiState, ViewControl,
    ViewProjectionMode, ViewportTool, WorkspaceMode,
};
use crate::theme::{color, size};
use crate::widgets::{
    Tip, compact_combo, icon_toggle_button, icon_toggle_button_with_options, option_toggle,
    segment_button, tip, toolbar_group_shell, view_toggle,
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
    let toolbar_height = size::TOOLBAR_HEIGHT;
    let overlay_margin = size::OVERLAY_MARGIN;
    let group_spacing = size::TOOLBAR_GROUP_SPACING;
    let group_height = size::TOOLBAR_GROUP_HEIGHT;
    let left_width = match state.mode {
        WorkspaceMode::Aud => size::TOOLBAR_LEFT_AUD_WIDTH,
        WorkspaceMode::Opt => size::TOOLBAR_LEFT_OPT_WIDTH,
        _ => size::TOOLBAR_LEFT_WIDTH,
    };
    let right_width = size::TOOLBAR_RIGHT_WIDTH;
    let shading_group_width = size::TOOLBAR_SHADING_GROUP_WIDTH;
    let material_group_width = size::TOOLBAR_MATERIAL_GROUP_WIDTH;
    let single_icon_group_width = size::TOOLBAR_SINGLE_ICON_GROUP_WIDTH;
    let triple_icon_group_width = size::TOOLBAR_TRIPLE_ICON_GROUP_WIDTH;
    let quad_icon_group_width = size::TOOLBAR_QUAD_ICON_GROUP_WIDTH;
    let quint_icon_group_width = size::TOOLBAR_QUINT_ICON_GROUP_WIDTH;
    let mode_group_width = size::TOOLBAR_MODE_GROUP_WIDTH;

    egui::Panel::top("app_toolbar")
        .exact_size(toolbar_height)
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
            let left_rect = egui::Rect::from_min_size(
                row_rect.left_top(),
                egui::vec2(left_width.min(row_rect.width()), group_height),
            );
            // The mode group's left edge is placed for its count-less width, so
            // the count grows it rightwards and the four plain segments never
            // move under the pointer.
            let mode_left = mode_group_left(row_rect.left(), row_rect.width());
            let mode_rect = egui::Rect::from_min_size(
                egui::pos2(mode_left, row_rect.top()),
                egui::vec2(mode_group_width + aud_bubble_room(state), group_height),
            );
            let right_rect = egui::Rect::from_min_size(
                egui::pos2(
                    row_rect.right() - right_width.min(row_rect.width()),
                    row_rect.top(),
                ),
                egui::vec2(right_width.min(row_rect.width()), group_height),
            );

            // The menu anchors the left end of the bar in every workspace: its
            // commands are about the application, not the view. After it, the
            // shading / material / normal tool groups operate on the 3D scene, so
            // they are shown only in the 3D workspace. Aud's and Opt's diagnostic
            // views follow them: they too change how the model is drawn. UV mode swaps in the UV-shading
            // group + UV-set picker; Texture mode swaps in the channel group (its
            // image is picked in the Outliner's Textures tab).
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(left_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    ui.set_height(group_height);
                    ui.spacing_mut().item_spacing.x = group_spacing;
                    draw_menu_group(ui, state, output, single_icon_group_width);
                    match state.mode {
                        WorkspaceMode::ThreeD | WorkspaceMode::Opt | WorkspaceMode::Aud => {
                            draw_wireframe_group(ui, state, single_icon_group_width);
                            draw_shading_group(ui, state, shading_group_width);
                            // One tile wider when the model carries skin weights,
                            // so the extra radio has room.
                            let material_width = if state.has_skin {
                                quint_icon_group_width
                            } else {
                                material_group_width
                            };
                            draw_material_group(ui, state, material_width);
                            draw_geometry_debug_group(ui, state, triple_icon_group_width);
                            // Opt's group is one tile narrower: it has no Issues.
                            match state.mode {
                                WorkspaceMode::Aud => {
                                    draw_diagnostic_view_group(ui, state, quint_icon_group_width);
                                }
                                WorkspaceMode::Opt => {
                                    draw_diagnostic_view_group(ui, state, quad_icon_group_width);
                                }
                                _ => {}
                            }
                        }
                        WorkspaceMode::Uv => {
                            draw_uv_shading_group(ui, state, triple_icon_group_width);
                        }
                        WorkspaceMode::Texture => draw_texture_channel_group(ui, state),
                    }
                },
            );

            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(mode_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    ui.set_height(group_height);
                    toolbar_group_shell(ui, mode_rect.width(), |ui| {
                        segmented_mode_control(ui, state);
                    });
                },
            );

            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(right_rect)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
                |ui| {
                    ui.set_height(group_height);
                    ui.spacing_mut().item_spacing.x = group_spacing;
                    match state.mode {
                        WorkspaceMode::ThreeD | WorkspaceMode::Opt | WorkspaceMode::Aud => {
                            // The skeleton toggle only exists for a rigged model and
                            // the colliders toggle for one with collision meshes, so
                            // the group is a tile narrower for each it goes without.
                            let view_group_width = match usize::from(state.has_bones)
                                + usize::from(state.has_colliders)
                            {
                                0 => quad_icon_group_width,
                                1 => quint_icon_group_width,
                                _ => size::TOOLBAR_SEXT_ICON_GROUP_WIDTH,
                            };
                            // Laid out right to left, so the first call is the
                            // rightmost tile: Help anchors the end of the bar.
                            draw_help_group(ui, state, single_icon_group_width);
                            draw_view_group(ui, state, view_group_width);
                            draw_projection_group(ui, state, single_icon_group_width);
                            draw_side_panels_group(ui, state, single_icon_group_width);
                            draw_tool_group(ui, state, single_icon_group_width);
                        }
                        // The 2D workspaces keep Help and the side panels — the
                        // Outliner and Inspector are in every workspace — and UV
                        // adds the set it lays out. Tex picks its image from the
                        // Outliner's Textures tab.
                        WorkspaceMode::Uv => {
                            draw_help_group(ui, state, single_icon_group_width);
                            draw_side_panels_group(ui, state, single_icon_group_width);
                            draw_uv_set_picker(ui, state);
                        }
                        WorkspaceMode::Texture => {
                            draw_help_group(ui, state, single_icon_group_width);
                            draw_side_panels_group(ui, state, single_icon_group_width);
                        }
                    }
                },
            );
        });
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
fn draw_menu_group(ui: &mut egui::Ui, state: &mut UiState, output: &mut UiOutput, width: f32) {
    let popup_id = egui::Id::new(MENU_POPUP_ID);
    let open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    toolbar_group_shell(ui, width, |ui| {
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
    // Nothing to close until a model is loaded; `bounds` is `None` exactly then.
    let close_file = egui::Button::new(keys::ui_toolbar::MENU_CLOSE_FILE)
        .shortcut_text(keys::ui_toolbar::menu_close_file_shortcut(modifier));
    if ui.add_enabled(state.bounds.is_some(), close_file).clicked() {
        output.menu = Some(MenuIntent::CloseFile);
    }
    ui.separator();
    if ui.button(keys::ui_toolbar::MENU_EXIT).clicked() {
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
        state.panels_open.set(OptionPanel::Colliders, true);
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
fn draw_wireframe_group(ui: &mut egui::Ui, state: &mut UiState, width: f32) {
    let overridden = state.override_reason(ViewControl::WireframeOverlay);
    toolbar_group_shell(ui, width, |ui| {
        option_toggle(
            ui,
            &ICON_SHADING_WIRE,
            &mut state.debug.wireframe_overlay,
            &mut state.panels_open,
            OptionPanel::Wireframe,
            Tip::new(keys::ui_toolbar::SHOW_WIREFRAME)
                .describe(keys::ui_toolbar::SHOW_WIREFRAME_DESCRIPTION)
                .with_options()
                .page(Page::Shading),
            overridden,
        );
    });
}

/// Shading group: the mutually-exclusive shading modes (wireframe-only / unlit /
/// shaded), then the independent "Backface Rendering" toggle, which can be on
/// regardless of which shading mode is selected. A flat view leaves Unlit and
/// Shaded looking the same, and an overdraw view all three, so those grey out
/// (`state::view_rules`).
fn draw_shading_group(ui: &mut egui::Ui, state: &mut UiState, width: f32) {
    toolbar_group_shell(ui, width, |ui| {
        // 1-3. Shading mode — radio selection; exactly one is active.
        for (mode, control, icon, title, description) in [
            (
                ShadingMode::Wireframe,
                ViewControl::WireframeShading,
                &ICON_SHADING_WIRE_ONLY,
                keys::ui_toolbar::WIREFRAME_ONLY,
                keys::ui_toolbar::WIREFRAME_ONLY_DESCRIPTION,
            ),
            (
                ShadingMode::Unlit,
                ViewControl::UnlitShading,
                &ICON_SHADING_UNLIT,
                keys::ui_toolbar::UNLIT,
                keys::ui_toolbar::UNLIT_DESCRIPTION,
            ),
            // Shaded mode is environment-lit PBR; its IBL on/off + environment
            // options live on the dedicated IBL button in the status bar.
            (
                ShadingMode::Shaded,
                ViewControl::ShadedShading,
                &ICON_SHADING_SHADED,
                keys::ui_toolbar::SHADED,
                keys::ui_toolbar::SHADED_DESCRIPTION,
            ),
        ] {
            if view_toggle(
                ui,
                icon,
                state.shading_mode == mode,
                Tip::new(title).describe(description).page(Page::Shading),
                false,
                state.override_reason(control),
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
            false,
            state.override_reason(ViewControl::Backfaces),
        )
        .clicked()
        {
            state.debug.render_backfaces = !state.debug.render_backfaces;
        }
    });
}

/// UV-shading group (UV mode only): a radio selection of how the 2D UV view
/// shades the layout — wire-only, solid-shaded islands, or a unique color per
/// island. Exactly one is active; the UV edges are drawn in every mode.
fn draw_uv_shading_group(ui: &mut egui::Ui, state: &mut UiState, width: f32) {
    toolbar_group_shell(ui, width, |ui| {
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
    });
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
fn draw_material_group(ui: &mut egui::Ui, state: &mut UiState, width: f32) {
    // Wireframe Only draws no surface for any of them to paint.
    let overridden = state.override_reason(ViewControl::SurfacePaint);
    toolbar_group_shell(ui, width, |ui| {
        let source = state.shows_material(ActiveMaterial::Source);
        let buffers_active = state.shows_material(ActiveMaterial::Buffers);

        let source_material = view_toggle(
            ui,
            &ICON_SHADING_TEXTURE,
            source,
            Tip::new(keys::ui_toolbar::SOURCE_MATERIAL)
                .describe(keys::ui_toolbar::SOURCE_MATERIAL_DESCRIPTION)
                .cycles()
                .with_options()
                .page(Page::PanelsMaterialMode),
            true,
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
            &ICON_UV,
            state.shows_material(ActiveMaterial::UvChecker),
            Tip::new(keys::ui_toolbar::UV_CHECKER)
                .describe(keys::ui_toolbar::UV_CHECKER_DESCRIPTION)
                .with_options()
                .page(Page::PanelsUvChecker),
            true,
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
            &ICON_VERTEX_COLORS,
            state.shows_material(ActiveMaterial::VertexColors),
            Tip::new(keys::ui_toolbar::VERTEX_COLORS)
                .describe(keys::ui_toolbar::VERTEX_COLORS_DESCRIPTION)
                .with_options()
                .page(Page::PanelsVertexColors),
            true,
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
            &ICON_BUFFERS,
            buffers_active,
            Tip::new(keys::ui_toolbar::BUFFERS)
                .describe(keys::ui_toolbar::BUFFERS_DESCRIPTION)
                .cycles()
                .with_options()
                .page(Page::PanelsBuffers),
            true,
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
                &ICON_SKIN_WEIGHTS,
                state.shows_material(ActiveMaterial::SkinWeights),
                Tip::new(keys::ui_toolbar::SKIN_WEIGHTS)
                    .describe(keys::ui_toolbar::SKIN_WEIGHTS_DESCRIPTION)
                    .page(Page::PanelsMaterialMode),
                false,
                overridden,
            )
            .clicked()
        {
            pick_material(state, ActiveMaterial::SkinWeights);
        }
    });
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
fn draw_geometry_debug_group(ui: &mut egui::Ui, state: &mut UiState, width: f32) {
    let face_overridden = state.override_reason(ViewControl::FaceNormals);
    let vertex_overridden = state.override_reason(ViewControl::VertexNormals);
    let seams_overridden = state.override_reason(ViewControl::UvSeams);
    toolbar_group_shell(ui, width, |ui| {
        option_toggle(
            ui,
            &ICON_NORMALS_FACE,
            &mut state.debug.face_normals,
            &mut state.panels_open,
            OptionPanel::FaceNormals,
            Tip::new(keys::ui_toolbar::FACE_NORMALS)
                .describe(keys::ui_toolbar::FACE_NORMALS_DESCRIPTION)
                .with_options()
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
                .with_options()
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
                .with_options()
                .page(Page::PanelsUvSeams),
            seams_overridden,
        );
    });
}

/// View group: the bounding box (with its options panel), the object pivot marker,
/// the axis gizmo, and the floor grid, with the skeleton after the bounding box
/// for a rigged model and the colliders at the end for one with collision
/// meshes. The bounding box and pivot draw in the 3D scene; the gizmo and grid
/// are independent display toggles.
fn draw_view_group(ui: &mut egui::Ui, state: &mut UiState, width: f32) {
    let box_overridden = state.override_reason(ViewControl::BoundingBox);
    let skeleton_overridden = state.override_reason(ViewControl::Skeleton);
    let colliders_overridden = state.override_reason(ViewControl::Colliders);
    toolbar_group_shell(ui, width, |ui| {
        option_toggle(
            ui,
            &ICON_BBOX,
            &mut state.debug.show_bounding_box,
            &mut state.panels_open,
            OptionPanel::BoundingBox,
            Tip::new(keys::ui_toolbar::BOUNDING_BOX)
                .describe(keys::ui_toolbar::BOUNDING_BOX_DESCRIPTION)
                .with_options()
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
                    .with_options()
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
            false,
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
                .page(Page::Viewport),
            false,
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
                    .with_options()
                    .page(Page::PanelsColliders),
                colliders_overridden,
            );
        }
    });
}

/// Side-panel toggle group (every workspace): one button opening the Outliner (left) and
/// the Inspector (right) together. They are two halves of one workflow — the
/// Outliner picks a row, the Inspector describes it — so they share a toggle, and
/// it shows highlighted while they're open.
fn draw_side_panels_group(ui: &mut egui::Ui, state: &mut UiState, width: f32) {
    toolbar_group_shell(ui, width, |ui| {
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
    });
}

/// The viewport tool toggle: View (camera only) or Select (clicking picks).
///
/// Innermost of the right-hand cluster, nearest the centre, because it is the
/// one tile there that changes what the *mouse* does rather than what is drawn -
/// and it is reached often enough to want the shorter travel. `Q` toggles the
/// same thing.
fn draw_tool_group(ui: &mut egui::Ui, state: &mut UiState, width: f32) {
    toolbar_group_shell(ui, width, |ui| {
        if icon_toggle_button(
            ui,
            &ICON_SELECT,
            state.tool == ViewportTool::Select,
            Tip::new(keys::ui_toolbar::SELECT_TOOL)
                .describe(keys::ui_toolbar::select_tool_description(
                    review_localization::tr(keys::ui_toolbar::SELECT_TOOL_KEY).into_owned(),
                ))
                .page(Page::Selection),
        )
        .clicked()
        {
            state.tool = state.tool.toggled();
        }
    });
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
fn draw_diagnostic_view_group(ui: &mut egui::Ui, state: &mut UiState, width: f32) {
    use review_audit::DiagnosticView;
    let opt = state.mode == WorkspaceMode::Opt;
    // A density map paints the surface, which Wireframe Only does not draw; the
    // overdraw views replace the whole view, and Issues still draws its edges
    // and dots, so those stay live.
    let surface_overridden = state.override_reason(ViewControl::SurfacePaint);
    toolbar_group_shell(ui, width, |ui| {
        for (view, icon) in [
            (DiagnosticView::Issues, &crate::assets::ICON_AUD_ISSUES),
            (
                DiagnosticView::TexelDensity,
                &crate::assets::ICON_AUD_TEXEL_DENSITY,
            ),
            (
                DiagnosticView::TriangleDensity,
                &crate::assets::ICON_AUD_TRIANGLE_DENSITY,
            ),
            (
                DiagnosticView::UvStretch,
                &crate::assets::ICON_AUD_UV_STRETCH,
            ),
            (DiagnosticView::Overdraw, &crate::assets::ICON_AUD_OVERDRAW),
            (
                DiagnosticView::QuadOverdraw,
                &crate::assets::ICON_AUD_QUAD_OVERDRAW,
            ),
        ] {
            if opt && view == DiagnosticView::Issues {
                continue;
            }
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
                        icon,
                        state.shown_diagnostic() == Some(view),
                        Tip::new(title).describe(description).page(Page::AudViews),
                        false,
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
    });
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
fn draw_help_group(ui: &mut egui::Ui, state: &mut UiState, width: f32) {
    toolbar_group_shell(ui, width, |ui| {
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
    });
}

/// The projection toggle: left-click switches between the perspective and
/// orthographic cameras, right-click opens the Camera options (field of view and
/// gesture speeds).
fn draw_projection_group(ui: &mut egui::Ui, state: &mut UiState, width: f32) {
    toolbar_group_shell(ui, width, |ui| {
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

        let projection = icon_toggle_button_with_options(
            ui,
            icon,
            false,
            tooltip.with_options().page(Page::PanelsCamera),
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
    });
}

/// The UV-set dropdown shown on the right of the toolbar in UV mode: lists the
/// model's UV sets in source-file order and selects which one the UV view draws.
/// Hidden when the model carries no UV sets.
fn draw_uv_set_picker(ui: &mut egui::Ui, state: &mut UiState) {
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

/// Where the workspace-mode group's left edge goes on a bar whose usable row
/// starts at `row_left` and is `row_width` wide: centred for its count-less
/// width, but never so far left that it would reach the left cluster at its
/// widest - in Aud, where the view group follows the 3D tools. The room is kept
/// in every workspace, so the segments do not jump when Aud is picked; it only
/// moves the group off centre on a narrow window.
pub fn mode_group_left(row_left: f32, row_width: f32) -> f32 {
    let centred = row_left + (row_width - size::TOOLBAR_MODE_GROUP_WIDTH) * 0.5;
    let clear_of_left_cluster =
        row_left + size::TOOLBAR_LEFT_AUD_WIDTH + size::TOOLBAR_GROUP_SPACING;
    centred.max(clear_of_left_cluster)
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
    for workspace in [
        WorkspaceMode::ThreeD,
        WorkspaceMode::Uv,
        WorkspaceMode::Texture,
        WorkspaceMode::Opt,
    ] {
        mode_segment(ui, &mut state.mode, workspace);
    }
    aud_segment(ui, state);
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
    let tooltip = if state.aud.running {
        Tip::new(crate::keys::ui_audit::BUBBLE_RUNNING)
    } else {
        Tip::new(
            crate::keys::ui_audit::Bubble {
                errors: f64::from(errors),
                warnings: f64::from(warnings),
            }
            .text(),
        )
        .describe(crate::keys::ui_audit::BUBBLE_DESCRIPTION)
    };
    if tip(response, tooltip.page(Page::AudIndex)).clicked() {
        state.mode = WorkspaceMode::Aud;
    }
}

fn mode_segment(ui: &mut egui::Ui, mode: &mut WorkspaceMode, value: WorkspaceMode) {
    let width = size::MODE_SEGMENT_WIDTH;
    let label = review_localization::tr(labels::workspace(value));
    if segment_button(ui, label.as_ref(), *mode == value, width).clicked() {
        *mode = value;
    }
}

/// Channel radio group (RGB / R / G / B / A) shown on the left of the toolbar in
/// Texture mode: selects which channel of the viewed texture the Tex viewport
/// displays. Exactly one is active. The `A` segment is shown only when the viewed
/// image actually carries an alpha channel; an opaque (RGB / greyscale) source
/// hides it, and the group shrinks to the remaining segments.
fn draw_texture_channel_group(ui: &mut egui::Ui, state: &mut UiState) {
    // Alpha exists when the decoded source had 2 (grey+a) or 4 (RGBA) channels.
    let has_alpha = state
        .texture_pool
        .get(state.texture_view.selected)
        .map(|entry| matches!(entry.image.source_channels, 2 | 4))
        .unwrap_or(false);
    // If alpha was the active channel but the new image has none, fall back to
    // the full-RGB view so the now-hidden A segment isn't left selected.
    if !has_alpha && state.texture_view.channel == TextureChannelView::A {
        state.texture_view.channel = TextureChannelView::Rgb;
    }

    let segment_w = size::TEXTURE_CHANNEL_SEGMENT_WIDTH;
    let padding = size::TOOLBAR_GROUP_PADDING;
    let gap = size::TOOLBAR_ICON_GAP;
    let count = if has_alpha { 5.0 } else { 4.0 };
    // Size the shell to exactly the visible segments (matching its own
    // padding/gap), so dropping A tightens the group instead of leaving a gap.
    let width = padding * 2.0 + count * segment_w + (count - 1.0) * gap;
    toolbar_group_shell(ui, width, |ui| {
        for channel in TextureChannelView::ALL {
            if channel == TextureChannelView::A && !has_alpha {
                continue;
            }
            let selected = state.texture_view.channel == channel;
            let label = review_localization::tr(channel.label());
            if segment_button(ui, label.as_ref(), selected, segment_w).clicked() {
                state.texture_view.channel = channel;
            }
        }
    });
}
