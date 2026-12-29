//! The per-frame uniform blocks, built from the frame's inputs.
//!
//! Their `#[repr(C)]` definitions and the size assertions that pin them to the
//! shader live in [`super::gpu_types`] (invariant 11); this is only the filling
//! in.

use glam::Vec2;

use crate::ibl::PREFILTER_MAX_LOD;
use crate::selection::SelectionView;
use crate::{
    ActiveMaterial, CameraProjection, EnvironmentSettings, GtaoSettings, OrbitCamera,
    SceneDebugOptions, SceneFrame, ShadingMode, TonemapSettings, UvCamera, ViewportBackground,
};

use super::ao_accum::{AoPlan, temporal_pattern};
use super::gpu_types::{
    GridUniforms, GtaoMipUniforms, GtaoUniforms, LineUniforms, PostUniforms, SceneUniforms,
    buffer_view_value, shading_mode_value, skin_weight_value, vertex_color_value,
};

/// Whether this frame is one of the flat data-inspection views, which emit final
/// display pixels from the scene shader.
///
/// They bypass lighting, the composite's tone map and GTAO entirely — a value shown
/// through a tone curve is no longer the value — so the composite blits straight
/// through and the occlusion passes are skipped.
///
/// Never in Wireframe shading, which draws no surface for one to show: the frame is
/// lines and the skybox, and passing those straight through would leave them alone
/// untone-mapped, so a wireframe would look different for a material it does not
/// draw. `ui`'s `UiState::flat_view` is the same rule, for the chrome.
pub(super) fn flat_display(frame: &SceneFrame<'_>) -> bool {
    !matches!(frame.look.debug.shading_mode, ShadingMode::Wireframe)
        && (matches!(
            frame.look.debug.active_material,
            ActiveMaterial::Buffers | ActiveMaterial::SkinWeights
        ) || frame.look.debug.heat_map.is_active()
            || frame.look.debug.vertex_color_buffer())
}

/// Build the composite pass's [`PostUniforms`] from the live settings. With
/// `transparent` the background is left out entirely: the composite's alpha is
/// the scene's coverage and its color the surface's own (straight alpha).
pub(super) fn post_uniforms(
    background: ViewportBackground,
    transparent: bool,
    gtao_active: bool,
    tonemap: TonemapSettings,
    passthrough: bool,
) -> PostUniforms {
    let (top, bottom) = background.gradient_srgb();
    let opacity = if transparent { 0.0 } else { 1.0 };
    PostUniforms {
        gtao_enabled: u32::from(gtao_active),
        tonemap_enabled: u32::from(tonemap.enabled),
        tonemap_op: tonemap.operator.shader_index(),
        passthrough: u32::from(passthrough),
        bg_top: [top[0], top[1], top[2], opacity],
        bg_bottom: [bottom[0], bottom[1], bottom[2], 0.0],
    }
}

/// Build the per-frame [`SceneUniforms`] from the camera, projection, environment,
/// selection and debug options. The selection highlight rides in `selection_color`
/// (gamma-space rgb + the fill's opacity, zero while nothing is selected), read
/// only by `fs_selection`.
pub(super) fn scene_uniforms(
    camera: OrbitCamera,
    projection: CameraProjection,
    environment: EnvironmentSettings,
    selection: SelectionView,
    debug: SceneDebugOptions,
    deform: bool,
) -> SceneUniforms {
    let view_projection = camera.view_projection(projection);
    let selection_color = if selection.selection.is_active() {
        selection.highlight_color
    } else {
        [0.0; 4]
    };
    SceneUniforms {
        view_projection: view_projection.to_cols_array_2d(),
        inv_view_projection: view_projection.inverse().to_cols_array_2d(),
        render_options: [
            shading_mode_value(debug.shading_mode),
            if debug.active_material == ActiveMaterial::UvChecker {
                1.0
            } else {
                0.0
            },
            if debug.uv_checker_tiling.is_finite() && debug.uv_checker_tiling > 0.0 {
                debug.uv_checker_tiling
            } else {
                1.0
            },
            vertex_color_value(debug),
        ],
        // `w` enables the vertex-stage deform path (skinning + blend shapes).
        camera_position: camera
            .eye_for(projection)
            .extend(if deform { 1.0 } else { 0.0 })
            .to_array(),
        env_params: [
            if environment.ibl_enabled { 1.0 } else { 0.0 },
            environment.intensity.max(0.0),
            if environment.draws_skybox() { 1.0 } else { 0.0 },
            PREFILTER_MAX_LOD,
        ],
        projection_params: [
            if matches!(projection, CameraProjection::Orthographic) {
                1.0
            } else {
                0.0
            },
            environment.rotation_degrees.to_radians(),
            // `z` carries the active buffer-inspection view index (-1 when off).
            buffer_view_value(debug),
            // `w` flags the skin-weight heat map.
            skin_weight_value(debug),
        ],
        view: camera.view_matrix_for(projection).to_cols_array_2d(),
        selection_color,
    }
}

/// Width of every line overlay but the wireframe — the grids, the bounding box, the
/// normal and seam lines, the pivot, the skeleton's outlines and the UV view's lines —
/// in points. One point is one pixel at 100% and two on a Retina screen, so they keep
/// the same weight on every display, as the wireframe's own setting does.
pub(super) const OVERLAY_LINE_WIDTH: f32 = 1.0;
/// Width, in points, of the Aud workspace's offender edges.
pub(super) const AUDIT_EDGE_WIDTH: f32 = 2.5;
/// Size, in points, of the Aud workspace's offender dots.
pub(super) const AUDIT_DOT_WIDTH: f32 = 7.0;
/// Size, in points, of the marker at the current frame of each curve. The curve's
/// own width and its dots' size are the user's ([`crate::TrajectoryStyle`]).
pub(super) const TRAJECTORY_MARKER_WIDTH: f32 = 9.0;

/// The line programs' uniforms for one view: the wireframe at the user's width and
/// every other line at [`OVERLAY_LINE_WIDTH`], both against the view's target size.
#[derive(Clone, Copy)]
pub(super) struct LineWidths {
    pub(super) wireframe: LineUniforms,
    pub(super) overlay: LineUniforms,
    pub(super) grid: GridUniforms,
    /// The Aud workspace's offender edges: heavier than an overlay line, so they
    /// read over the wireframe.
    pub(super) audit_edge: LineUniforms,
    /// The Aud workspace's offender dots — zero-length lines, drawn as squares of
    /// this width.
    pub(super) audit_dot: LineUniforms,
    /// The animation curves, their frame dots and their current-frame markers.
    pub(super) trajectory: LineUniforms,
    pub(super) trajectory_dot: LineUniforms,
    pub(super) trajectory_marker: LineUniforms,
}

impl LineWidths {
    pub(super) fn new(
        scene: &SceneFrame<'_>,
        camera: OrbitCamera,
        target_size: (u32, u32),
    ) -> Self {
        // Without curves nothing is drawn with these; the defaults keep the
        // uniforms well-formed all the same.
        let style = scene
            .trajectories
            .map(|overlay| overlay.style)
            .unwrap_or_default();
        let overlay = line_uniforms(target_size, OVERLAY_LINE_WIDTH, scene.pixels_per_point);
        let trajectory = line_uniforms(target_size, style.width, scene.pixels_per_point);
        Self {
            wireframe: line_uniforms(
                target_size,
                scene.look.debug.wireframe_width,
                scene.pixels_per_point,
            ),
            overlay,
            grid: grid_uniforms(
                camera,
                scene.look.projection,
                &overlay,
                scene.pixels_per_point,
            ),
            audit_edge: line_uniforms(target_size, AUDIT_EDGE_WIDTH, scene.pixels_per_point),
            audit_dot: line_uniforms(target_size, AUDIT_DOT_WIDTH, scene.pixels_per_point),
            trajectory: LineUniforms {
                params: [
                    trajectory.params[0],
                    trajectory.params[1],
                    trajectory.params[2],
                    style.opacity.clamp(0.0, 1.0),
                ],
                ..trajectory
            },
            trajectory_dot: line_uniforms(target_size, style.dot_size, scene.pixels_per_point),
            trajectory_marker: line_uniforms(
                target_size,
                TRAJECTORY_MARKER_WIDTH,
                scene.pixels_per_point,
            ),
        }
    }
}

/// Build a line draw's [`LineUniforms`] for a target of `target_size` pixels, with
/// the line `width_points` wide on a display of `pixels_per_point`.
///
/// The target size is the one the pass renders into, not the window — the Opt split
/// draws each half into its own half-width target, and the quad's pixel offsets are
/// turned back into clip space against whichever it is.
pub(super) fn line_uniforms(
    target_size: (u32, u32),
    width_points: f32,
    pixels_per_point: f32,
) -> LineUniforms {
    let width = width_points * pixels_per_point;
    LineUniforms {
        params: [
            target_size.0.max(1) as f32,
            target_size.1.max(1) as f32,
            if width.is_finite() {
                width.max(0.0)
            } else {
                0.0
            },
            // Opaque: only the animation curves take the user's opacity.
            1.0,
        ],
        // Only the UV layout's edges have something under them to show.
        dense: [0.0; 4],
    }
}

/// How far off the floor grid fades out, in orbit distances (or eye heights, where the
/// camera has flown higher than that): far enough to reach the horizon to the eye.
const GRID_FADE_DISTANCES: f32 = 25.0;

/// Build the floor grid's [`GridUniforms`]; `line` is the overlays' own, for the target's
/// size and the line's width in pixels.
pub(super) fn grid_uniforms(
    camera: OrbitCamera,
    projection: CameraProjection,
    line: &LineUniforms,
    pixels_per_point: f32,
) -> GridUniforms {
    let [width, height, line_width, _] = line.params;
    // Where the rays through the middle, the right edge and the top edge differ is what
    // an ndc step does, so the camera's own rays stay the one definition of them.
    let (centre, forward) = camera.screen_ray(Vec2::ZERO, projection);
    let basis = |ndc: Vec2| {
        let (origin, direction) = camera.screen_ray(ndc, projection);
        match projection {
            CameraProjection::Perspective => direction / direction.dot(forward) - forward,
            CameraProjection::Orthographic => origin - centre,
        }
    };
    let reach = camera.distance.max(camera.eye_for(projection).y.abs());
    GridUniforms {
        right: basis(Vec2::X).extend(width).to_array(),
        up: basis(Vec2::Y).extend(height).to_array(),
        forward: forward.extend(line_width).to_array(),
        range: [
            reach * GRID_FADE_DISTANCES,
            pixels_per_point.max(0.1),
            0.0,
            0.0,
        ],
    }
}

/// Build the per-frame [`GtaoUniforms`]. The settings' `radius` is a multiplier over
/// the radius derived for this view ([`gtao_view_radius`]), which is what keeps the
/// occlusion looking the same on a 10 cm prop and a 10 km landscape.
///
/// `dims` is the occlusion target's size in pixels, and it rides in the two `w` slots
/// the D3D11 version left unused: sokol has no `GetDimensions`, so the shader cannot
/// ask. Leaving them zero does not fail — it silently makes the horizon search one
/// pixel wide, which is a scene with no ambient occlusion in it at all.
pub(super) fn build_gtao_uniforms(
    camera: OrbitCamera,
    projection: CameraProjection,
    gtao: GtaoSettings,
    dims: (u32, u32),
    plan: AoPlan,
) -> GtaoUniforms {
    let (rotation, offset) = temporal_pattern(plan.temporal_index);
    GtaoUniforms {
        proj: camera.projection_matrix(projection).to_cols_array_2d(),
        params: [
            gtao_view_radius(camera, gtao),
            gtao.intensity.max(0.0),
            gtao.thickness.clamp(0.0, 1.0),
            dims.0.max(1) as f32,
        ],
        config: [
            if matches!(projection, CameraProjection::Orthographic) {
                1.0
            } else {
                0.0
            },
            gtao.quality.slices_steps().0.max(1) as f32,
            gtao.quality.slices_steps().1.max(1) as f32,
            dims.1.max(1) as f32,
        ],
        temporal: [rotation, offset, plan.weight, 0.0],
    }
}

/// The AO radius in view units for this frame's camera. Shared with the depth
/// prefilter, whose falloff is scaled to the same radius.
///
/// Derived from what the viewport is *showing* rather than from the model's size —
/// see [`GtaoSettings::effective_radius`], which is where that choice is explained
/// and which the Ambient Occlusion panel reads too so the two can never disagree.
pub(super) fn gtao_view_radius(camera: OrbitCamera, gtao: GtaoSettings) -> f32 {
    gtao.effective_radius(camera.view_extent(), camera.scene_radius)
}

/// Build a depth-prefilter level's uniform: the size of the level being *read* (the
/// filter addresses its source's texels directly) and the AO radius its falloff is
/// scaled to.
pub(super) fn build_gtao_mip_uniforms(source_dims: (u32, u32), radius: f32) -> GtaoMipUniforms {
    GtaoMipUniforms {
        mip: [
            0.0,
            source_dims.0.max(1) as f32,
            source_dims.1.max(1) as f32,
            radius,
        ],
    }
}

/// Build the [`SceneUniforms`] for the 2D UV viewport: only the UV camera's
/// orthographic view-projection matters (the grid / wireframe / fill return their own
/// vertex colour, never reaching the IBL / shading / selection code).
/// `projection_params.x = 1.0` marks orthographic.
pub(super) fn uv_scene_uniforms(uv_camera: UvCamera) -> SceneUniforms {
    SceneUniforms {
        view_projection: uv_camera.view_projection().to_cols_array_2d(),
        inv_view_projection: [[0.0; 4]; 4],
        render_options: [0.0; 4],
        camera_position: [0.0; 4],
        env_params: [0.0; 4],
        projection_params: [1.0, 0.0, 0.0, 0.0],
        view: [[0.0; 4]; 4],
        selection_color: [0.0; 4],
    }
}

#[cfg(test)]
mod tests {
    use glam::{Mat4, Vec2, Vec3, Vec4};
    use review_model::ModelData;

    use super::*;
    use crate::{
        EnvironmentMap, HeatMap, SceneLook, Selection, TrajectoryOverlay, TrajectoryStyle,
        VertexColorMode,
    };

    /// A camera zoomed in so far that an orthographic view has to draw from further
    /// back than a perspective one.
    fn posed_camera() -> OrbitCamera {
        OrbitCamera {
            yaw: 0.7,
            pitch: 0.4,
            distance: 0.5,
            aspect_ratio: 1.6,
            ..OrbitCamera::default()
        }
    }

    fn scene_block(look: &SceneLook, projection: CameraProjection) -> SceneUniforms {
        scene_uniforms(
            posed_camera(),
            projection,
            look.environment,
            SelectionView::default(),
            look.debug,
            false,
        )
    }

    /// A view of values is shown as it is under every shading that draws a surface, and
    /// Wireframe draws none for it to show.
    #[test]
    fn a_view_of_values_is_flat_unless_there_is_no_surface() {
        let model = ModelData::default();
        type Edit = fn(&mut SceneDebugOptions);
        let views: [(&str, bool, Edit); 6] = [
            ("the model's own look", false, |_| {}),
            ("vertex colours", false, |debug| {
                debug.active_material = ActiveMaterial::VertexColors;
                debug.vertex_color_mode = VertexColorMode::Rgb;
            }),
            ("one colour channel", true, |debug| {
                debug.active_material = ActiveMaterial::VertexColors;
                debug.vertex_color_mode = VertexColorMode::Red;
            }),
            ("buffers", true, |debug| {
                debug.active_material = ActiveMaterial::Buffers;
            }),
            ("skin weights", true, |debug| {
                debug.active_material = ActiveMaterial::SkinWeights;
            }),
            ("a heat map", true, |debug| {
                debug.heat_map = HeatMap::UvStretch { limit: 2.0 };
            }),
        ];
        for (name, flat, edit) in views {
            let mut look = SceneLook::default();
            edit(&mut look.debug);
            for shading in [ShadingMode::Shaded, ShadingMode::Unlit] {
                look.debug.shading_mode = shading;
                let frame = SceneFrame::new(&model, 1, &look);
                assert_eq!(flat_display(&frame), flat, "{name} in {shading:?}");
            }
            look.debug.shading_mode = ShadingMode::Wireframe;
            assert!(!flat_display(&SceneFrame::new(&model, 1, &look)), "{name}");
        }
    }

    /// The composite reads the background's opacity from the top colour. Leaving the
    /// background out changes that and nothing else.
    #[test]
    fn a_background_left_out_keeps_its_colour_and_loses_its_opacity() {
        let post = |transparent| {
            post_uniforms(
                ViewportBackground::White,
                transparent,
                true,
                TonemapSettings::default(),
                false,
            )
        };
        let (drawn, left_out) = (post(false), post(true));
        assert_eq!((drawn.bg_top[3], left_out.bg_top[3]), (1.0, 0.0));
        assert_eq!(drawn.bg_top[..3], left_out.bg_top[..3]);
        assert_eq!(drawn.bg_bottom, left_out.bg_bottom);
        assert_eq!(drawn.gtao_enabled, left_out.gtao_enabled);
    }

    /// The skybox and the environment's reflections are found by going back from the
    /// screen, through the inverse and the eye.
    #[test]
    fn the_scene_block_agrees_with_itself_about_the_camera() {
        let [near, far] = [
            CameraProjection::Perspective,
            CameraProjection::Orthographic,
        ]
        .map(|projection| posed_camera().eye_for(projection));
        assert!(near.distance(far) > 0.1, "the two eyes are apart");
        for projection in [
            CameraProjection::Perspective,
            CameraProjection::Orthographic,
        ] {
            let block = scene_block(&SceneLook::default(), projection);
            let forward = Mat4::from_cols_array_2d(&block.view_projection);
            let back = Mat4::from_cols_array_2d(&block.inv_view_projection);
            assert!(
                (forward * back).abs_diff_eq(Mat4::IDENTITY, 1e-3),
                "{projection:?}"
            );
            let [x, y, z, _] = block.camera_position;
            let eye = Mat4::from_cols_array_2d(&block.view).transform_point3(Vec3::new(x, y, z));
            assert!(eye.abs_diff_eq(Vec3::ZERO, 1e-3), "{projection:?}: {eye}");
        }
        let flag = |projection| scene_block(&SceneLook::default(), projection).projection_params[0];
        assert_eq!(flag(CameraProjection::Perspective), 0.0);
        assert_eq!(flag(CameraProjection::Orthographic), 1.0);
    }

    /// What a setting switches off reaches the shader as off, whatever else it says.
    #[test]
    fn the_scene_block_carries_only_what_is_on() {
        let mut look = SceneLook {
            environment: EnvironmentSettings {
                map: EnvironmentMap::default(),
                ibl_enabled: false,
                show_background: true,
                intensity: -2.0,
                rotation_degrees: 180.0,
            },
            ..SceneLook::default()
        };
        let block = scene_block(&look, CameraProjection::Perspective);
        // No lighting from the environment, so no picture of it either.
        assert_eq!(block.env_params[..3], [0.0, 0.0, 0.0]);
        assert!((block.projection_params[1] - std::f32::consts::PI).abs() < 1e-6);
        look.environment.ibl_enabled = true;
        let block = scene_block(&look, CameraProjection::Perspective);
        assert_eq!(block.env_params[..3], [1.0, 0.0, 1.0]);

        let highlight = |selection| {
            scene_uniforms(
                posed_camera(),
                CameraProjection::Perspective,
                look.environment,
                SelectionView {
                    selection,
                    highlight_color: [0.9, 0.5, 0.1, 0.4],
                    ..SelectionView::default()
                },
                look.debug,
                true,
            )
        };
        assert_eq!(highlight(Selection::None).selection_color, [0.0; 4]);
        let selected = highlight(Selection::Node(0));
        assert_eq!(selected.selection_color, [0.9, 0.5, 0.1, 0.4]);
        // The vertex stage deforms only where it is told to.
        assert_eq!(selected.camera_position[3], 1.0);
        assert_eq!(block.camera_position[3], 0.0);
    }

    /// The checker's tiling multiplies the UVs, so one that is no size at all would
    /// smear a single texel over the model.
    #[test]
    fn a_tiling_that_is_no_size_draws_as_one() {
        for (tiling, drawn) in [
            (4.0, 4.0),
            (0.0, 1.0),
            (-3.0, 1.0),
            (f32::NAN, 1.0),
            (f32::INFINITY, 1.0),
        ] {
            let mut look = SceneLook::default();
            look.debug.active_material = ActiveMaterial::UvChecker;
            look.debug.uv_checker_tiling = tiling;
            let options = scene_block(&look, CameraProjection::Perspective).render_options;
            assert_eq!(options[1..3], [1.0, drawn], "{tiling}");
        }
    }

    /// Lines are as wide in points as they were asked to be, on every display, and the
    /// curves' opacity is theirs alone.
    #[test]
    fn line_widths_are_points() {
        let model = ModelData::default();
        let mut look = SceneLook::default();
        look.debug.wireframe_width = 1.5;
        let frame = SceneFrame {
            pixels_per_point: 2.0,
            trajectories: Some(TrajectoryOverlay {
                revision: 1,
                paths: &[],
                shown: &[],
                style: TrajectoryStyle {
                    smooth: false,
                    width: 3.0,
                    opacity: 0.25,
                    dot_size: 5.0,
                },
            }),
            ..SceneFrame::new(&model, 1, &look)
        };
        let widths = LineWidths::new(&frame, posed_camera(), (640, 360));
        for (name, line, points, opacity) in [
            ("wireframe", widths.wireframe, 1.5, 1.0),
            ("overlay", widths.overlay, OVERLAY_LINE_WIDTH, 1.0),
            ("audit edge", widths.audit_edge, AUDIT_EDGE_WIDTH, 1.0),
            ("audit dot", widths.audit_dot, AUDIT_DOT_WIDTH, 1.0),
            ("curve", widths.trajectory, 3.0, 0.25),
            ("frame dot", widths.trajectory_dot, 5.0, 1.0),
            (
                "current frame",
                widths.trajectory_marker,
                TRAJECTORY_MARKER_WIDTH,
                1.0,
            ),
        ] {
            assert_eq!(line.params, [640.0, 360.0, points * 2.0, opacity], "{name}");
        }
    }

    /// The grid's pixels look along the camera's own rays, corners and all.
    #[test]
    fn the_grid_looks_where_the_camera_does() {
        let camera = posed_camera();
        let line = line_uniforms((640, 400), 1.0, 1.0);
        for projection in [
            CameraProjection::Perspective,
            CameraProjection::Orthographic,
        ] {
            let grid = grid_uniforms(camera, projection, &line, 1.0);
            let [right, up, forward] =
                [grid.right, grid.up, grid.forward].map(|v| Vec4::from_array(v).truncate());
            for ndc in [Vec2::ZERO, Vec2::ONE, Vec2::new(-1.0, 0.4)] {
                let across = right * ndc.x + up * ndc.y;
                let eye = camera.eye_for(projection);
                let drawn = match projection {
                    CameraProjection::Perspective => (eye, (forward + across).normalize()),
                    CameraProjection::Orthographic => (eye + across, forward),
                };
                let ray = camera.screen_ray(ndc, projection);
                assert!(drawn.0.abs_diff_eq(ray.0, 1e-4), "{projection:?} {ndc}");
                assert!(drawn.1.abs_diff_eq(ray.1, 1e-4), "{projection:?} {ndc}");
            }
        }
    }

    /// A line's ends are divided by the target's size on the way to the screen, and a
    /// width that is no number would take the whole quad with it.
    #[test]
    fn a_line_always_has_a_size_to_be_drawn_at() {
        assert_eq!(line_uniforms((0, 0), 1.0, 1.0).params[..2], [1.0, 1.0]);
        for width in [f32::NAN, f32::INFINITY, -4.0] {
            assert_eq!(line_uniforms((8, 8), width, 2.0).params[2], 0.0, "{width}");
        }
    }

    /// The occlusion shader cannot ask for its target's size, and one that is missing
    /// is a scene with no occlusion rather than an error. The size rides in the last
    /// place of two different rows.
    #[test]
    fn the_occlusion_is_told_its_targets_size() {
        let camera = posed_camera();
        let gtao = GtaoSettings {
            intensity: -1.0,
            thickness: 7.0,
            ..GtaoSettings::default()
        };
        let plan = AoPlan {
            weight: 0.125,
            temporal_index: 7,
            ..AoPlan::default()
        };
        let build = |projection, dims| build_gtao_uniforms(camera, projection, gtao, dims, plan);
        let block = build(CameraProjection::Perspective, (640, 360));
        assert_eq!((block.params[3], block.config[3]), (640.0, 360.0));
        assert_eq!(block.params[1..3], [0.0, 1.0], "out of range");
        let (rotation, offset) = temporal_pattern(7);
        assert_eq!(block.temporal, [rotation, offset, 0.125, 0.0]);
        let (slices, steps) = gtao.quality.slices_steps();
        assert_eq!(block.config[..3], [0.0, slices as f32, steps as f32]);
        assert_eq!(build(CameraProjection::Orthographic, (1, 1)).config[0], 1.0);

        // The depth chain falls off over the same radius, and reads a level by its size.
        let radius = gtao_view_radius(camera, gtao);
        assert!(radius > 0.0);
        assert_eq!(block.params[0], radius);
        assert_eq!(
            build_gtao_mip_uniforms((320, 180), radius).mip,
            [0.0, 320.0, 180.0, radius]
        );
    }

    /// The UV view shows what its camera looks at in the middle, and as far up as the
    /// camera says at the edge.
    #[test]
    fn the_uv_view_is_framed_by_its_camera() {
        let camera = UvCamera {
            center: Vec2::new(0.25, 0.75),
            half_height: 0.5,
            aspect_ratio: 2.0,
        };
        let block = uv_scene_uniforms(camera);
        let project = |uv: Vec2| {
            let clip =
                Mat4::from_cols_array_2d(&block.view_projection) * Vec4::new(uv.x, uv.y, 0.0, 1.0);
            Vec2::new(clip.x, clip.y) / clip.w
        };
        assert!(project(camera.center).abs_diff_eq(Vec2::ZERO, 1e-6));
        let corner = project(camera.center + Vec2::new(1.0, 0.5)).abs();
        assert!(corner.abs_diff_eq(Vec2::ONE, 1e-6), "{corner}");
        assert_eq!(block.projection_params[0], 1.0, "it is orthographic");
    }
}
