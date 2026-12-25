//! What the 3D views are drawn with: the interface's settings as one
//! [`SceneLook`], decided here and nowhere else.
//!
//! Most of it copies a panel's values across. The rest is what a view on screen
//! does to them: an Aud finding is shown on neutral clay, a heat map takes the
//! surface over from the material, Opt's UV layout puts the checker on the model.
//! [`super::view_rules`], next door, says which controls that leaves without
//! effect; both ask [`UiState::shown_diagnostic`], so a tile is never dimmed for a
//! view that is not on screen.

use egui::Color32;
use review_audit::{DiagnosticView, RuleId};
use review_render::{
    ActiveMaterial, BoundingBoxScope, BufferView, HeatMap, IndexedColor, MaterialMode,
    OverdrawView, SceneDebugOptions, SceneLook, UV_STRETCH_LIMIT,
};

use super::{BoundsScope, UiState, WorkspaceMode};
use crate::opt_state::OptLayout;
use crate::theme;

/// The toolbar's own switches: which material paints the model, and which overlays
/// are up. How each of them is drawn is its options panel's to say.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DebugToggles {
    pub active_material: ActiveMaterial,
    /// How the source material is shown; cycled by clicking its tile again.
    pub material_mode: MaterialMode,
    /// Which buffer the Buffers material shows; cycled the same way.
    pub buffer_view: BufferView,
    pub wireframe_overlay: bool,
    pub face_normals: bool,
    pub vertex_normals: bool,
    pub uv_seams: bool,
    pub show_bounding_box: bool,
    pub show_pivot: bool,
    pub show_skeleton: bool,
    pub render_backfaces: bool,
}

impl UiState {
    /// The look the 3D views are drawn with now.
    ///
    /// Every field is written out, with no `..` to fall back on: a setting added to
    /// the renderer does not compile until the interface says where it comes from.
    pub fn scene_look(&self) -> SceneLook {
        let toggles = self.debug;
        let heat_map = self.heat_map();
        let mut active_material = toggles.active_material;
        let mut material_mode = toggles.material_mode;
        let mut uv_channel = self.uv_checker.uv_channel;
        if self.shown_diagnostic() == Some(DiagnosticView::Issues) {
            // Neutral clay, so a highlighted finding's severity colours are the only
            // colour on the model. The view is a tile of its own, one choice with
            // the material tiles (none of which is lit while it is), so overriding
            // the material contradicts nothing on the toolbar.
            active_material = ActiveMaterial::Source;
            material_mode = MaterialMode::Standard;
        } else if heat_map.is_active() {
            active_material = ActiveMaterial::Source;
        } else if self.mode == WorkspaceMode::Opt && self.opt.layout == OptLayout::Uv {
            // The processed mesh under the checker, in the set the layout beside it
            // lays out.
            active_material = ActiveMaterial::UvChecker;
            uv_channel = self.opt.shown_uv_set(uv_channel);
        }
        SceneLook {
            debug: SceneDebugOptions {
                shading_mode: self.shading_mode,
                wireframe_overlay: toggles.wireframe_overlay,
                active_material,
                buffer_view: toggles.buffer_view,
                material_mode,
                uv_checker_texture: self.uv_checker.texture,
                vertex_color_mode: self.vertex_colors.mode,
                indexed_color: IndexedColor {
                    channel: self.vertex_colors.index_channel.min(3),
                    srgb: self.vertex_colors.index_srgb,
                },
                uv_checker_tiling: self.uv_checker.tiling(),
                uv_channel,
                show_grid: self.show_grid,
                show_bounding_box: toggles.show_bounding_box,
                show_pivot: toggles.show_pivot,
                show_skeleton: toggles.show_skeleton,
                skeleton_joint_scale: self.skeleton.scale,
                skeleton_color: theme::color32_to_rgba(self.skeleton.color),
                hover_color: faded(
                    theme::color::HOVER_HIGHLIGHT,
                    theme::color::HOVER_FILL_OPACITY,
                ),
                // The skeleton bakes its tints into vertex colours, so the hover one
                // goes over opaque - the overlay's own fill alpha is applied on top.
                skeleton_hover_color: theme::color32_to_rgba(theme::color::HOVER_HIGHLIGHT),
                // The viewport's selection colour, so a bone highlights in the same
                // hue as a selected mesh part.
                skeleton_selected_color: theme::color32_to_rgba(theme::color::SELECTION_OUTLINE),
                face_normals: toggles.face_normals,
                vertex_normals: toggles.vertex_normals,
                face_normal_length: self.face_normals.length,
                vertex_normal_length: self.vertex_normals.length,
                face_normal_color: theme::color32_to_rgba(self.face_normals.color),
                vertex_normal_color: theme::color32_to_rgba(self.vertex_normals.color),
                uv_seams: toggles.uv_seams,
                uv_seam_color: theme::color32_to_rgba(self.uv_seams.color),
                uv_seam_channel: self.uv_seams.uv_channel,
                wireframe_color: theme::color32_to_rgba(self.wireframe.color),
                wireframe_width: self.wireframe.width,
                wire_mesh_color: theme::color32_to_rgba(self.colliders.color),
                bounding_box_color: theme::color32_to_rgba(self.bounding_box.color),
                bounding_box_scope: match self.bounding_box.scope {
                    BoundsScope::AllMeshes => BoundingBoxScope::AllMeshes,
                    BoundsScope::OnlySelection => BoundingBoxScope::OnlySelection,
                    BoundsScope::VisibleOnly => BoundingBoxScope::VisibleOnly,
                },
                render_backfaces: toggles.render_backfaces,
                heat_map,
                overdraw: match self.shown_diagnostic() {
                    Some(DiagnosticView::Overdraw) => OverdrawView::Layered,
                    Some(DiagnosticView::QuadOverdraw) => OverdrawView::Quad,
                    _ => OverdrawView::None,
                },
            },
            projection: self.projection_mode.into(),
            environment: self.environment,
            gtao: self.gtao,
            tonemap: self.tonemap,
            anti_aliasing: self.anti_aliasing,
            background: self.viewport_background,
            transparent_background: false,
            palette: self.vertex_colors.palette.clone(),
        }
    }

    /// The heat map on screen, measured with the parameters of the check it
    /// mirrors, so the map and the findings say the same thing.
    fn heat_map(&self) -> HeatMap {
        let number = |rule: RuleId, key: &str, fallback: f64| {
            self.aud.profile.rule(rule).number(key).unwrap_or(fallback) as f32
        };
        match self.shown_diagnostic() {
            Some(DiagnosticView::TexelDensity) => HeatMap::TexelDensity {
                texture_size: number(RuleId::TexelDensity, "texture_size", 1024.0),
                target: number(RuleId::TexelDensity, "target", 1024.0),
                tolerance: number(RuleId::TexelDensity, "tolerance", 2.0),
            },
            Some(DiagnosticView::TriangleDensity) => HeatMap::TriangleDensity {
                min_pixel_area: number(RuleId::TriangleLod, "min_pixel_area", 10.0),
                screen_height: number(RuleId::TriangleLod, "screen_height", 1080.0),
            },
            Some(DiagnosticView::UvStretch) => HeatMap::UvStretch {
                limit: UV_STRETCH_LIMIT,
            },
            _ => HeatMap::None,
        }
    }
}

/// `color` as the renderer takes it, at `opacity`.
fn faded(color: Color32, opacity: f32) -> [f32; 4] {
    let [r, g, b, _] = theme::color32_to_rgba(color);
    [r, g, b, opacity]
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use review_audit::ParamValue;
    use review_render::ShadingMode;

    use super::*;

    /// The interface's defaults and the renderer's are one look: what a host with no
    /// interface draws is what a freshly opened viewer shows.
    #[test]
    fn a_fresh_viewer_draws_the_default_look() {
        assert_eq!(UiState::default().scene_look(), SceneLook::default());
    }

    /// A state whose own material and mode are neither of the ones a view puts in
    /// their place.
    fn painted(mode: WorkspaceMode, view: Option<DiagnosticView>) -> UiState {
        let mut state = UiState {
            mode,
            ..UiState::default()
        };
        state.debug.active_material = ActiveMaterial::VertexColors;
        state.debug.material_mode = MaterialMode::Unique;
        state.uv_checker.uv_channel = 1;
        state.capabilities.overdraw = true;
        state.aud.view = view;
        state
    }

    #[test]
    fn a_finding_is_shown_on_clay_and_only_in_its_workspace() {
        let state = painted(WorkspaceMode::Aud, Some(DiagnosticView::Issues));
        let look = state.scene_look().debug;
        assert_eq!(look.active_material, ActiveMaterial::Source);
        assert_eq!(look.material_mode, MaterialMode::Standard);
        assert_eq!(look.heat_map, HeatMap::None);

        for mode in [WorkspaceMode::ThreeD, WorkspaceMode::Opt] {
            let look = painted(mode, Some(DiagnosticView::Issues))
                .scene_look()
                .debug;
            assert_eq!(
                look.active_material,
                ActiveMaterial::VertexColors,
                "{mode:?}"
            );
            assert_eq!(look.material_mode, MaterialMode::Unique, "{mode:?}");
        }
    }

    /// The map takes the surface over and measures with the profile the checks use,
    /// edits and all.
    #[test]
    fn a_heat_map_replaces_the_material_and_follows_the_profile() {
        let mut state = painted(WorkspaceMode::Aud, Some(DiagnosticView::TexelDensity));
        let mut profile = (*state.aud.profile).clone();
        let rule = profile
            .rules
            .get_mut(&RuleId::TexelDensity)
            .expect("every profile has the check");
        rule.params
            .insert("texture_size".into(), ParamValue::Number(2048.0));
        rule.params
            .insert("target".into(), ParamValue::Number(512.0));
        rule.params
            .insert("tolerance".into(), ParamValue::Number(4.0));
        state.aud.profile = Arc::new(profile);

        let look = state.scene_look().debug;
        assert_eq!(look.active_material, ActiveMaterial::Source);
        assert_eq!(
            look.heat_map,
            HeatMap::TexelDensity {
                texture_size: 2048.0,
                target: 512.0,
                tolerance: 4.0,
            }
        );

        state.aud.view = Some(DiagnosticView::UvStretch);
        assert_eq!(
            state.scene_look().debug.heat_map,
            HeatMap::UvStretch {
                limit: UV_STRETCH_LIMIT
            }
        );
    }

    /// Wireframe Only draws no surface for a map to colour, so there is none.
    #[test]
    fn wireframe_only_has_no_heat_map() {
        let mut state = painted(WorkspaceMode::Aud, Some(DiagnosticView::TriangleDensity));
        assert!(state.scene_look().debug.heat_map.is_active());
        state.shading_mode = ShadingMode::Wireframe;
        assert_eq!(state.scene_look().debug.heat_map, HeatMap::None);
    }

    /// Invariant 4: whatever the state says, a device that cannot count overdraw is
    /// not asked to.
    #[test]
    fn overdraw_is_drawn_only_where_the_device_can() {
        for (view, drawn) in [
            (DiagnosticView::Overdraw, OverdrawView::Layered),
            (DiagnosticView::QuadOverdraw, OverdrawView::Quad),
        ] {
            let mut state = painted(WorkspaceMode::Opt, Some(view));
            assert_eq!(state.scene_look().debug.overdraw, drawn);
            state.capabilities.overdraw = false;
            assert_eq!(state.scene_look().debug.overdraw, OverdrawView::None);
        }
    }

    /// Opt's UV layout shows the checker on the model in the set laid out beside it,
    /// unless a heat map is up, which is a picture of its own.
    #[test]
    fn opts_uv_layout_puts_the_checker_on_the_model() {
        let mut state = painted(WorkspaceMode::Opt, None);
        state.opt.layout = OptLayout::Uv;
        state.opt.uv_set = Some(2);
        let look = state.scene_look().debug;
        assert_eq!(look.active_material, ActiveMaterial::UvChecker);
        assert_eq!(look.uv_channel, 2);

        state.aud.view = Some(DiagnosticView::UvStretch);
        let look = state.scene_look().debug;
        assert_eq!(look.active_material, ActiveMaterial::Source);
        assert!(look.heat_map.is_active());

        // The other layouts show the material that was picked.
        state.aud.view = None;
        state.opt.layout = OptLayout::Split;
        let look = state.scene_look().debug;
        assert_eq!(look.active_material, ActiveMaterial::VertexColors);
        assert_eq!(look.uv_channel, 1);
    }
}
