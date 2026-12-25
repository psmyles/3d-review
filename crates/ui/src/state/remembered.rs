//! The option-window values **Remember settings** carries into the next session.
//!
//! What is remembered is what the tools' option windows edit — every colour,
//! length, scope, mode and level in them, plus the IBL / AO / tone-mapping /
//! anti-aliasing switches those windows carry — and how the workspace around the
//! model is set up: the projection, the grid, the stats card, and which panels are
//! open. Not which tools are on: whether the wireframe or the normals are showing
//! is a question about the model in front of you, not a preference.
//!
//! This module only turns [`UiState`] into `key=value` text and back; `app` owns
//! the file (invariant 2). The two directions are one table, [`ENTRIES`], so a
//! value cannot be written under one name and read under another. Every read is
//! forgiving: an unknown key, an unparseable value or an out-of-range number is
//! skipped or clamped, never an error, because a settings file that has been
//! hand-edited or written by a newer build must not stop this one starting.

use egui::Color32;
use review_render::{
    BufferView, CheckerTexture, EnvironmentMap, GtaoQuality, MaterialMode, MsaaSamples,
    TonemapOperator, VertexColorMode, ViewportBackground,
};

use super::{
    BoundsScope, CheckerScale, ColliderDisplay, CurveShape, OptionPanel, UiState,
    ViewProjectionMode, range,
};

/// One remembered value: its key in the file, how to write it, and how to read it
/// back. A read that returns `None` leaves the state untouched.
struct Entry {
    key: &'static str,
    save: fn(&UiState) -> String,
    load: fn(&mut UiState, &str) -> Option<()>,
}

/// An enum's stable file identifiers, one per variant.
///
/// The match is exhaustive, so a variant added upstream is a compile error here
/// rather than a value that silently never persists; the identifiers are this
/// file's own rather than the enums' `label()`s, so renaming a label on screen
/// cannot orphan what a user has saved.
macro_rules! enum_codec {
    ($encode:ident, $decode:ident, $ty:ty { $($variant:path => $id:literal),+ $(,)? }) => {
        fn $encode(value: $ty) -> String {
            match value {
                $($variant => $id,)+
            }
            .to_owned()
        }

        fn $decode(text: &str) -> Option<$ty> {
            [$($variant),+].into_iter().find(|variant| $encode(*variant) == text)
        }
    };
}

enum_codec!(checker_id, checker_from, CheckerTexture {
    CheckerTexture::Greyscale => "greyscale",
    CheckerTexture::Color => "color",
});

enum_codec!(collider_id, collider_from, ColliderDisplay {
    ColliderDisplay::Wireframe => "wireframe",
    ColliderDisplay::Shaded => "shaded",
});

enum_codec!(vertex_color_id, vertex_color_from, VertexColorMode {
    VertexColorMode::Rgb => "rgb",
    VertexColorMode::Alpha => "alpha",
    VertexColorMode::RgbAlpha => "rgb_alpha",
    VertexColorMode::Indexed => "indexed",
    VertexColorMode::Red => "red",
    VertexColorMode::Green => "green",
    VertexColorMode::Blue => "blue",
});

enum_codec!(material_mode_id, material_mode_from, MaterialMode {
    MaterialMode::Source => "source",
    MaterialMode::Standard => "standard",
    MaterialMode::Unique => "unique",
});

enum_codec!(buffer_view_id, buffer_view_from, BufferView {
    BufferView::BaseColor => "base_color",
    BufferView::WorldNormal => "world_normal",
    BufferView::NormalMap => "normal_map",
    BufferView::GeometricNormal => "geometric_normal",
    BufferView::Tangent => "tangent",
    BufferView::Roughness => "roughness",
    BufferView::Metallic => "metallic",
    BufferView::AmbientOcclusion => "ambient_occlusion",
    BufferView::Emission => "emission",
    BufferView::Opacity => "opacity",
    BufferView::Uv => "uv",
});

enum_codec!(bounds_scope_id, bounds_scope_from, BoundsScope {
    BoundsScope::AllMeshes => "all_meshes",
    BoundsScope::OnlySelection => "only_selection",
    BoundsScope::VisibleOnly => "visible_only",
});

enum_codec!(curve_shape_id, curve_shape_from, CurveShape {
    CurveShape::Smooth => "smooth",
    CurveShape::Straight => "straight",
});

enum_codec!(msaa_id, msaa_from, MsaaSamples {
    MsaaSamples::Off => "off",
    MsaaSamples::X2 => "2x",
    MsaaSamples::X4 => "4x",
    MsaaSamples::X8 => "8x",
    MsaaSamples::X16 => "16x",
});

enum_codec!(background_id, background_from, ViewportBackground {
    ViewportBackground::Black => "black",
    ViewportBackground::Grey25 => "grey_25",
    ViewportBackground::Grey50 => "grey_50",
    ViewportBackground::Grey75 => "grey_75",
    ViewportBackground::White => "white",
    ViewportBackground::Gradient => "gradient",
});

enum_codec!(environment_id, environment_from, EnvironmentMap {
    EnvironmentMap::Hdr01 => "hdr_01",
    EnvironmentMap::Hdr02 => "hdr_02",
    EnvironmentMap::Hdr03 => "hdr_03",
    EnvironmentMap::Hdr04 => "hdr_04",
    EnvironmentMap::Hdr05 => "hdr_05",
    EnvironmentMap::Hdr06 => "hdr_06",
});

enum_codec!(gtao_quality_id, gtao_quality_from, GtaoQuality {
    GtaoQuality::Low => "low",
    GtaoQuality::Medium => "medium",
    GtaoQuality::High => "high",
});

enum_codec!(projection_id, projection_from, ViewProjectionMode {
    ViewProjectionMode::Perspective => "perspective",
    ViewProjectionMode::Orthographic => "orthographic",
});

enum_codec!(tonemap_id, tonemap_from, TonemapOperator {
    TonemapOperator::PbrNeutral => "pbr_neutral",
    TonemapOperator::Linear => "linear",
    TonemapOperator::Reinhard => "reinhard",
    TonemapOperator::Aces => "aces",
    TonemapOperator::Agx => "agx",
});

/// Store a value read back from the file, or leave the slot alone when it could
/// not be read.
fn set<T>(slot: &mut T, value: Option<T>) -> Option<()> {
    *slot = value?;
    Some(())
}

fn color_text(color: Color32) -> String {
    color.to_hex()
}

fn color_from(text: &str) -> Option<Color32> {
    Color32::from_hex(text).ok()
}

fn bool_text(value: bool) -> String {
    value.to_string()
}

fn bool_from(text: &str) -> Option<bool> {
    text.parse().ok()
}

fn f32_text(value: f32) -> String {
    value.to_string()
}

/// A finite number, clamped into the range its slider enforces — a hand-edited
/// `radius=1e9` lands on the slider's end rather than past it.
fn f32_in(text: &str, min: f32, max: f32) -> Option<f32> {
    let value: f32 = text.parse().ok()?;
    value.is_finite().then(|| value.clamp(min, max))
}

fn u32_in(text: &str, min: u32, max: u32) -> Option<u32> {
    let value: u32 = text.parse().ok()?;
    Some(value.clamp(min, max))
}

/// Every remembered value: the workspace's own, then the rest grouped by the
/// option window that edits it and in that window's order. UV-set choices are left
/// out on purpose: they index the model's own UV sets and every load resets them.
const ENTRIES: &[Entry] = &[
    // The workspace
    Entry {
        key: "workspace.projection",
        save: |s| projection_id(s.projection_mode),
        load: |s, v| set(&mut s.projection_mode, projection_from(v)),
    },
    Entry {
        key: "workspace.grid",
        save: |s| bool_text(s.show_grid),
        load: |s, v| set(&mut s.show_grid, bool_from(v)),
    },
    Entry {
        key: "workspace.model_stats",
        save: |s| bool_text(s.show_stats),
        load: |s, v| set(&mut s.show_stats, bool_from(v)),
    },
    Entry {
        key: "workspace.side_panels",
        save: |s| bool_text(s.side_panels_open),
        load: |s, v| set(&mut s.side_panels_open, bool_from(v)),
    },
    Entry {
        key: "workspace.option_panels",
        save: |s| {
            let open = OptionPanel::ALL.into_iter();
            let open = open.filter(|panel| s.panels_open.is_open(*panel));
            open.map(OptionPanel::window_id)
                .collect::<Vec<_>>()
                .join(",")
        },
        load: |s, v| {
            for panel in OptionPanel::ALL {
                let open = v.split(',').any(|id| id.trim() == panel.window_id());
                s.panels_open.set(panel, open);
            }
            Some(())
        },
    },
    // Wireframe
    Entry {
        key: "wireframe.color",
        save: |s| color_text(s.wireframe.color),
        load: |s, v| set(&mut s.wireframe.color, color_from(v)),
    },
    Entry {
        key: "wireframe.width",
        save: |s| f32_text(s.wireframe.width),
        load: |s, v| {
            set(
                &mut s.wireframe.width,
                f32_in(v, range::WIREFRAME_WIDTH_MIN, range::WIREFRAME_WIDTH_MAX),
            )
        },
    },
    // Colliders
    Entry {
        key: "colliders.display",
        save: |s| collider_id(s.colliders.display),
        load: |s, v| set(&mut s.colliders.display, collider_from(v)),
    },
    Entry {
        key: "colliders.color",
        save: |s| color_text(s.colliders.color),
        load: |s, v| set(&mut s.colliders.color, color_from(v)),
    },
    Entry {
        key: "colliders.names",
        save: |s| s.colliders.names.join(","),
        load: |s, v| {
            s.colliders.names = v
                .split(',')
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .collect();
            Some(())
        },
    },
    // Material Mode
    Entry {
        key: "material_mode.mode",
        save: |s| material_mode_id(s.debug.material_mode),
        load: |s, v| set(&mut s.debug.material_mode, material_mode_from(v)),
    },
    // Buffers
    Entry {
        key: "buffers.view",
        save: |s| buffer_view_id(s.debug.buffer_view),
        load: |s, v| set(&mut s.debug.buffer_view, buffer_view_from(v)),
    },
    // Bounding Box
    Entry {
        key: "bounding_box.color",
        save: |s| color_text(s.bounding_box.color),
        load: |s, v| set(&mut s.bounding_box.color, color_from(v)),
    },
    Entry {
        key: "bounding_box.scope",
        save: |s| bounds_scope_id(s.bounding_box.scope),
        load: |s, v| set(&mut s.bounding_box.scope, bounds_scope_from(v)),
    },
    // UV Checker
    Entry {
        key: "uv_checker.texture",
        save: |s| checker_id(s.uv_checker.texture),
        load: |s, v| set(&mut s.uv_checker.texture, checker_from(v)),
    },
    Entry {
        key: "uv_checker.scale",
        save: |s| {
            match s.uv_checker.scale {
                CheckerScale::PerTexture => "per_texture",
                CheckerScale::Size => "size",
            }
            .to_owned()
        },
        load: |s, v| {
            set(
                &mut s.uv_checker.scale,
                match v {
                    "per_texture" => Some(CheckerScale::PerTexture),
                    "size" => Some(CheckerScale::Size),
                    _ => None,
                },
            )
        },
    },
    Entry {
        key: "uv_checker.square_size",
        save: |s| f32_text(s.uv_checker.square_size),
        load: |s, v| {
            set(
                &mut s.uv_checker.square_size,
                f32_in(v, range::CHECKER_SQUARE_MIN, range::CHECKER_SQUARE_MAX),
            )
        },
    },
    Entry {
        key: "uv_checker.density",
        save: |s| f32_text(s.uv_checker.density),
        load: |s, v| {
            set(
                &mut s.uv_checker.density,
                f32_in(v, range::CHECKER_DENSITY_MIN, range::CHECKER_DENSITY_MAX),
            )
        },
    },
    Entry {
        key: "uv_checker.tiling",
        save: |s| s.uv_checker.tiling.to_string(),
        load: |s, v| {
            set(
                &mut s.uv_checker.tiling,
                u32_in(v, range::CHECKER_TILING_MIN, range::CHECKER_TILING_MAX),
            )
        },
    },
    // Face Normals
    Entry {
        key: "face_normals.length",
        save: |s| f32_text(s.face_normals.length),
        load: |s, v| {
            set(
                &mut s.face_normals.length,
                f32_in(v, range::NORMAL_LENGTH_MIN, range::NORMAL_LENGTH_MAX),
            )
        },
    },
    Entry {
        key: "face_normals.color",
        save: |s| color_text(s.face_normals.color),
        load: |s, v| set(&mut s.face_normals.color, color_from(v)),
    },
    // Vertex Normals
    Entry {
        key: "vertex_normals.length",
        save: |s| f32_text(s.vertex_normals.length),
        load: |s, v| {
            set(
                &mut s.vertex_normals.length,
                f32_in(v, range::NORMAL_LENGTH_MIN, range::NORMAL_LENGTH_MAX),
            )
        },
    },
    Entry {
        key: "vertex_normals.color",
        save: |s| color_text(s.vertex_normals.color),
        load: |s, v| set(&mut s.vertex_normals.color, color_from(v)),
    },
    // UV Seams
    Entry {
        key: "uv_seams.color",
        save: |s| color_text(s.uv_seams.color),
        load: |s, v| set(&mut s.uv_seams.color, color_from(v)),
    },
    // Skeleton
    Entry {
        key: "skeleton.scale",
        save: |s| f32_text(s.skeleton.scale),
        load: |s, v| {
            set(
                &mut s.skeleton.scale,
                f32_in(v, range::SKELETON_SCALE_MIN, range::SKELETON_SCALE_MAX),
            )
        },
    },
    Entry {
        key: "skeleton.color",
        save: |s| color_text(s.skeleton.color),
        load: |s, v| set(&mut s.skeleton.color, color_from(v)),
    },
    // Animation Curves
    Entry {
        key: "curves.shape",
        save: |s| curve_shape_id(s.curves.shape),
        load: |s, v| set(&mut s.curves.shape, curve_shape_from(v)),
    },
    Entry {
        key: "curves.width",
        save: |s| f32_text(s.curves.width),
        load: |s, v| {
            set(
                &mut s.curves.width,
                f32_in(v, range::CURVE_WIDTH_MIN, range::CURVE_WIDTH_MAX),
            )
        },
    },
    Entry {
        key: "curves.opacity",
        save: |s| f32_text(s.curves.opacity),
        load: |s, v| {
            set(
                &mut s.curves.opacity,
                f32_in(v, range::CURVE_OPACITY_MIN, range::CURVE_OPACITY_MAX),
            )
        },
    },
    Entry {
        key: "curves.dot_size",
        save: |s| f32_text(s.curves.dot_size),
        load: |s, v| {
            set(
                &mut s.curves.dot_size,
                f32_in(v, range::CURVE_DOT_SIZE_MIN, range::CURVE_DOT_SIZE_MAX),
            )
        },
    },
    // Vertex Colors
    Entry {
        key: "vertex_colors.mode",
        save: |s| vertex_color_id(s.vertex_colors.mode),
        load: |s, v| set(&mut s.vertex_colors.mode, vertex_color_from(v)),
    },
    Entry {
        key: "vertex_colors.index_channel",
        save: |s| s.vertex_colors.index_channel.to_string(),
        load: |s, v| {
            let channel: u8 = v.parse().ok().filter(|channel| *channel < 4)?;
            s.vertex_colors.index_channel = channel;
            Some(())
        },
    },
    Entry {
        key: "vertex_colors.index_srgb",
        save: |s| s.vertex_colors.index_srgb.to_string(),
        load: |s, v| {
            s.vertex_colors.index_srgb = v.parse().ok()?;
            Some(())
        },
    },
    Entry {
        // The file, not its colours: `app` reads it again at launch.
        key: "vertex_colors.palette_file",
        save: |s| {
            s.vertex_colors
                .palette_file
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default()
        },
        load: |s, v| {
            s.vertex_colors.palette_file = (!v.is_empty()).then(|| v.into());
            Some(())
        },
    },
    // Camera
    Entry {
        key: "camera.orbit_speed",
        save: |s| f32_text(s.camera.orbit_speed),
        load: |s, v| {
            set(
                &mut s.camera.orbit_speed,
                f32_in(
                    v,
                    range::CAMERA_ORBIT_SPEED_MIN,
                    range::CAMERA_ORBIT_SPEED_MAX,
                ),
            )
        },
    },
    Entry {
        key: "camera.zoom_speed",
        save: |s| f32_text(s.camera.zoom_speed),
        load: |s, v| {
            set(
                &mut s.camera.zoom_speed,
                f32_in(
                    v,
                    range::CAMERA_ZOOM_SPEED_MIN,
                    range::CAMERA_ZOOM_SPEED_MAX,
                ),
            )
        },
    },
    Entry {
        key: "camera.fly_speed",
        save: |s| f32_text(s.camera.fly_speed),
        load: |s, v| {
            set(
                &mut s.camera.fly_speed,
                f32_in(v, range::CAMERA_FLY_SPEED_MIN, range::CAMERA_FLY_SPEED_MAX),
            )
        },
    },
    Entry {
        key: "camera.field_of_view",
        save: |s| f32_text(s.camera.fov_degrees),
        load: |s, v| {
            set(
                &mut s.camera.fov_degrees,
                f32_in(v, range::CAMERA_FOV_MIN, range::CAMERA_FOV_MAX),
            )
        },
    },
    // Anti Aliasing
    Entry {
        key: "anti_aliasing.enabled",
        save: |s| bool_text(s.anti_aliasing.enabled),
        load: |s, v| set(&mut s.anti_aliasing.enabled, bool_from(v)),
    },
    Entry {
        key: "anti_aliasing.msaa",
        save: |s| msaa_id(s.anti_aliasing.msaa),
        load: |s, v| set(&mut s.anti_aliasing.msaa, msaa_from(v)),
    },
    // Background
    Entry {
        key: "background.preset",
        save: |s| background_id(s.viewport_background),
        load: |s, v| set(&mut s.viewport_background, background_from(v)),
    },
    // Environment
    Entry {
        key: "environment.ibl_enabled",
        save: |s| bool_text(s.environment.ibl_enabled),
        load: |s, v| set(&mut s.environment.ibl_enabled, bool_from(v)),
    },
    Entry {
        key: "environment.show_background",
        save: |s| bool_text(s.environment.show_background),
        load: |s, v| set(&mut s.environment.show_background, bool_from(v)),
    },
    Entry {
        key: "environment.map",
        save: |s| environment_id(s.environment.map),
        load: |s, v| set(&mut s.environment.map, environment_from(v)),
    },
    Entry {
        key: "environment.intensity",
        save: |s| f32_text(s.environment.intensity),
        load: |s, v| {
            set(
                &mut s.environment.intensity,
                f32_in(v, range::ENV_INTENSITY_MIN, range::ENV_INTENSITY_MAX),
            )
        },
    },
    Entry {
        key: "environment.rotation",
        save: |s| f32_text(s.environment.rotation_degrees),
        load: |s, v| {
            set(
                &mut s.environment.rotation_degrees,
                f32_in(v, range::ENV_ROTATION_MIN, range::ENV_ROTATION_MAX),
            )
        },
    },
    // Ambient Occlusion
    Entry {
        key: "ambient_occlusion.enabled",
        save: |s| bool_text(s.gtao.enabled),
        load: |s, v| set(&mut s.gtao.enabled, bool_from(v)),
    },
    Entry {
        key: "ambient_occlusion.radius",
        save: |s| f32_text(s.gtao.radius),
        load: |s, v| {
            set(
                &mut s.gtao.radius,
                f32_in(v, range::AO_RADIUS_MIN, range::AO_RADIUS_MAX),
            )
        },
    },
    Entry {
        key: "ambient_occlusion.intensity",
        save: |s| f32_text(s.gtao.intensity),
        load: |s, v| {
            set(
                &mut s.gtao.intensity,
                f32_in(v, range::AO_INTENSITY_MIN, range::AO_INTENSITY_MAX),
            )
        },
    },
    Entry {
        key: "ambient_occlusion.thickness",
        save: |s| f32_text(s.gtao.thickness),
        load: |s, v| {
            set(
                &mut s.gtao.thickness,
                f32_in(v, range::AO_THICKNESS_MIN, range::AO_THICKNESS_MAX),
            )
        },
    },
    Entry {
        key: "ambient_occlusion.quality",
        save: |s| gtao_quality_id(s.gtao.quality),
        load: |s, v| set(&mut s.gtao.quality, gtao_quality_from(v)),
    },
    // Tone mapping
    Entry {
        key: "tonemapper.enabled",
        save: |s| bool_text(s.tonemap.enabled),
        load: |s, v| set(&mut s.tonemap.enabled, bool_from(v)),
    },
    Entry {
        key: "tonemapper.operator",
        save: |s| tonemap_id(s.tonemap.operator),
        load: |s, v| set(&mut s.tonemap.operator, tonemap_from(v)),
    },
];

/// Keys a value was once remembered under, each with the key it is read as now,
/// so a settings file written before a value moved still brings it back. Only
/// read: the next save writes the new key.
const RENAMED: [(&str, &str); 3] = [
    // The collider options were the Wireframe panel's before they had a panel
    // of their own.
    ("wireframe.colliders", "colliders.display"),
    ("wireframe.collider_color", "colliders.color"),
    ("wireframe.collider_names", "colliders.names"),
];

impl UiState {
    /// Every remembered option-window value as a `(key, value)` pair, in a fixed
    /// order, for `app` to write.
    pub fn remembered_options(&self) -> Vec<(&'static str, String)> {
        ENTRIES
            .iter()
            .map(|entry| (entry.key, (entry.save)(self)))
            .collect()
    }

    /// Restore one remembered value read back from the settings file. Returns
    /// whether it was applied: `false` for a key this build does not remember or a
    /// value it cannot read, both of which leave the state as it was.
    pub fn restore_remembered_option(&mut self, key: &str, value: &str) -> bool {
        let key = RENAMED
            .iter()
            .find(|(old, _)| *old == key)
            .map_or(key, |&(_, new)| new);
        ENTRIES
            .iter()
            .find(|entry| entry.key == key)
            .and_then(|entry| (entry.load)(self, value.trim()))
            .is_some()
    }
}

#[cfg(test)]
mod tests {
    use review_render::{AntiAliasing, EnvironmentSettings, GtaoSettings, TonemapSettings};

    use super::*;
    use crate::state::{
        BoundingBoxPanelState, CameraPanelState, CollidersPanelState, CurvesPanelState,
        DebugToggles, NormalPanelState, PanelsOpen, SkeletonPanelState, UvCheckerPanelState,
        UvSeamPanelState, VertexColorPanelState, WireframePanelState,
    };

    /// Every value in `state` that is remembered, by name, so a missed one is named.
    ///
    /// The state is taken apart without a `..`: a new value does not compile until
    /// it is here, and in [`ENTRIES`], or is left out by a line that says why.
    fn remembered_values(state: &UiState) -> Vec<(&'static str, String)> {
        let UiState {
            projection_mode,
            camera:
                CameraPanelState {
                    fov_degrees,
                    orbit_speed,
                    zoom_speed,
                    fly_speed,
                },
            show_grid,
            show_stats,
            side_panels_open,
            panels_open: PanelsOpen { open: open_panels },
            debug:
                DebugToggles {
                    material_mode,
                    buffer_view,
                    // Which views are on is a question about the model on screen.
                    active_material: _,
                    wireframe_overlay: _,
                    face_normals: _,
                    vertex_normals: _,
                    uv_seams: _,
                    show_bounding_box: _,
                    show_pivot: _,
                    show_skeleton: _,
                    render_backfaces: _,
                },
            wireframe:
                WireframePanelState {
                    color: wireframe_color,
                    width: wireframe_width,
                },
            colliders:
                CollidersPanelState {
                    display: colliders_display,
                    color: colliders_color,
                    names: colliders_names,
                },
            bounding_box:
                BoundingBoxPanelState {
                    color: bounding_box_color,
                    scope: bounding_box_scope,
                },
            uv_checker:
                UvCheckerPanelState {
                    texture: checker_texture,
                    scale: checker_scale,
                    tiling: checker_tiling,
                    square_size: checker_square_size,
                    density: checker_density,
                    // One of the model's own UV sets.
                    uv_channel: _,
                },
            face_normals:
                NormalPanelState {
                    length: face_normals_length,
                    color: face_normals_color,
                },
            vertex_normals:
                NormalPanelState {
                    length: vertex_normals_length,
                    color: vertex_normals_color,
                },
            uv_seams:
                UvSeamPanelState {
                    color: uv_seams_color,
                    uv_channel: _,
                },
            skeleton:
                SkeletonPanelState {
                    scale: skeleton_scale,
                    color: skeleton_color,
                },
            curves:
                CurvesPanelState {
                    shape: curves_shape,
                    width: curves_width,
                    opacity: curves_opacity,
                    dot_size: curves_dot_size,
                },
            vertex_colors:
                VertexColorPanelState {
                    mode: vertex_color_mode,
                    index_channel,
                    index_srgb,
                    palette_file,
                    // Read from the file again, and asked for once.
                    palette: _,
                    palette_requested: _,
                },
            anti_aliasing:
                AntiAliasing {
                    enabled: anti_aliasing_enabled,
                    msaa,
                },
            viewport_background,
            environment:
                EnvironmentSettings {
                    ibl_enabled,
                    show_background,
                    map: environment_map,
                    intensity: environment_intensity,
                    rotation_degrees,
                },
            gtao:
                GtaoSettings {
                    enabled: gtao_enabled,
                    radius: gtao_radius,
                    intensity: gtao_intensity,
                    thickness: gtao_thickness,
                    quality: gtao_quality,
                },
            tonemap:
                TonemapSettings {
                    enabled: tonemap_enabled,
                    operator: tonemap_operator,
                },

            // Which views and tools are on.
            mode: _,
            shading_mode: _,
            show_axis_gizmo: _,
            show_colliders: _,
            uv_shading_mode: _,
            uv_background: _,
            uv_texture: _,
            texture_view: _,
            tool: _,
            help: _,
            about: _,
            log: _,
            // The Opt stack and the audit profile are saved to files by the user,
            // and `app` keeps the last used profile itself.
            opt: _,
            aud: _,
            // The model on screen, and what has been done to it.
            uv_sets: _,
            uv_view_channel: _,
            stats: _,
            materials_snapshot: _,
            texture_pool: _,
            material_revision: _,
            hover: _,
            selection: _,
            solo: _,
            outliner: _,
            animation: _,
            selected_bones: _,
            selected_nodes: _,
            row_anchor: _,
            has_bones: _,
            has_skin: _,
            has_colliders: _,
            hidden_meshes: _,
            bounds: _,
            attached_animations: _,
            clip_bounds: _,
            caches: _,
            // This session's window and graphics card.
            texture_canvas: _,
            scene_viewport: _,
            chrome_insets: _,
            capabilities: _,
            fps: _,
            // `app` writes these whether or not settings are remembered.
            remember_settings: _,
            tracy_profiler: _,
            reload_changed_files: _,
            recent_files: _,
        } = state;
        // A set has no order of its own.
        let mut open_panels: Vec<_> = open_panels.iter().map(|panel| panel.window_id()).collect();
        open_panels.sort_unstable();
        let open_panels = &open_panels;
        macro_rules! values {
            ($($value:ident)+) => { vec![$((stringify!($value), format!("{:?}", $value))),+] };
        }
        values![
            projection_mode fov_degrees orbit_speed zoom_speed fly_speed show_grid show_stats
            side_panels_open open_panels material_mode buffer_view wireframe_color wireframe_width
            colliders_display colliders_color colliders_names bounding_box_color bounding_box_scope
            checker_texture checker_scale checker_tiling checker_square_size checker_density
            face_normals_length face_normals_color vertex_normals_length vertex_normals_color
            uv_seams_color skeleton_scale skeleton_color curves_shape curves_width curves_opacity
            curves_dot_size vertex_color_mode index_channel index_srgb palette_file
            anti_aliasing_enabled msaa viewport_background ibl_enabled show_background
            environment_map environment_intensity rotation_degrees gtao_enabled gtao_radius
            gtao_intensity gtao_thickness gtao_quality tonemap_enabled tonemap_operator
        ]
    }

    /// A state with every remembered value moved off its default, so a round trip
    /// that dropped any one of them would show.
    fn edited_state() -> UiState {
        let mut state = UiState {
            projection_mode: ViewProjectionMode::Orthographic,
            show_grid: false,
            show_stats: false,
            side_panels_open: false,
            ..UiState::default()
        };
        state.panels_open.set(OptionPanel::Skeleton, true);
        state.panels_open.set(OptionPanel::Wireframe, true);
        state.wireframe.color = Color32::from_rgb(1, 2, 3);
        state.wireframe.width = 2.5;
        state.colliders.display = ColliderDisplay::Shaded;
        state.colliders.names = vec!["COL_*".into(), "*_phys".into()];
        state.colliders.color = Color32::from_rgb(19, 20, 21);
        state.debug.material_mode = MaterialMode::Unique;
        state.debug.buffer_view = BufferView::Tangent;
        state.bounding_box.color = Color32::from_rgb(4, 5, 6);
        state.bounding_box.scope = BoundsScope::VisibleOnly;
        state.uv_checker.texture = CheckerTexture::Color;
        state.uv_checker.scale = CheckerScale::Size;
        state.uv_checker.tiling = 9;
        state.uv_checker.square_size = 0.5;
        state.uv_checker.density = 256.0;
        state.face_normals.length = 0.05;
        state.face_normals.color = Color32::from_rgb(7, 8, 9);
        state.vertex_normals.length = 0.07;
        state.vertex_normals.color = Color32::from_rgb(10, 11, 12);
        state.uv_seams.color = Color32::from_rgb(13, 14, 15);
        state.skeleton.scale = 2.5;
        state.skeleton.color = Color32::from_rgb(16, 17, 18);
        state.curves.shape = CurveShape::Smooth;
        state.curves.width = 3.25;
        state.curves.opacity = 0.4;
        state.curves.dot_size = 7.5;
        state.vertex_colors.mode = VertexColorMode::RgbAlpha;
        state.vertex_colors.index_channel = 2;
        state.vertex_colors.index_srgb = true;
        state.vertex_colors.palette_file = Some("/palettes/game.json".into());
        state.camera.orbit_speed = 0.5;
        state.camera.zoom_speed = 2.25;
        state.camera.fly_speed = 7.5;
        state.camera.fov_degrees = 72.0;
        state.anti_aliasing.enabled = false;
        state.anti_aliasing.msaa = MsaaSamples::X8;
        state.viewport_background = ViewportBackground::Gradient;
        state.environment.ibl_enabled = false;
        state.environment.show_background = true;
        state.environment.map = EnvironmentMap::Hdr05;
        state.environment.intensity = 1.75;
        state.environment.rotation_degrees = 123.5;
        state.gtao.enabled = false;
        state.gtao.radius = 2.0;
        state.gtao.intensity = 1.25;
        state.gtao.thickness = 0.25;
        state.gtao.quality = GtaoQuality::High;
        state.tonemap.enabled = false;
        state.tonemap.operator = TonemapOperator::Agx;
        state
    }

    #[test]
    fn every_remembered_value_survives_a_round_trip() {
        let edited = edited_state();
        let saved = edited.remembered_options();
        let mut restored = UiState::default();
        let untouched = remembered_values(&restored);
        for (key, value) in &saved {
            assert!(
                restored.restore_remembered_option(key, value),
                "`{key}={value}` was written but does not read back",
            );
        }
        assert_eq!(restored.remembered_options(), saved);
        // Read from the state rather than from what was written, which says nothing
        // about a value that was not.
        for (((name, was), (_, is)), (_, untouched)) in remembered_values(&edited)
            .into_iter()
            .zip(remembered_values(&restored))
            .zip(untouched)
        {
            assert_ne!(was, untouched, "`edited_state` leaves {name} as it was");
            assert_eq!(is, was, "{name} is not remembered");
        }
    }

    /// A file from before the collider options had a panel of their own holds
    /// them under the Wireframe panel's keys; they still come back.
    #[test]
    fn a_value_under_a_key_it_has_since_moved_from_still_reads() {
        let mut state = UiState::default();
        assert!(state.restore_remembered_option("wireframe.colliders", "shaded"));
        assert!(state.restore_remembered_option("wireframe.collider_color", "#010203ff"));
        assert!(state.restore_remembered_option("wireframe.collider_names", "COL_*, *_phys"));
        assert_eq!(state.colliders.display, ColliderDisplay::Shaded);
        assert_eq!(state.colliders.color, Color32::from_rgb(1, 2, 3));
        assert_eq!(state.colliders.names, ["COL_*", "*_phys"]);

        // Every old key names a key that is still remembered, and none is.
        for (old, new) in RENAMED {
            assert!(ENTRIES.iter().any(|entry| entry.key == new), "{new}");
            assert!(ENTRIES.iter().all(|entry| entry.key != old), "{old}");
        }
    }

    #[test]
    fn every_key_is_distinct() {
        let mut keys: Vec<&str> = ENTRIES.iter().map(|entry| entry.key).collect();
        keys.sort_unstable();
        let count = keys.len();
        keys.dedup();
        assert_eq!(keys.len(), count, "two remembered values share a key");
    }

    /// A hand-edited or newer-build file must never fail the read: an unknown key
    /// or an unreadable value is skipped, and a number out of range is clamped to
    /// the slider's end.
    #[test]
    fn a_bad_value_is_skipped_and_an_out_of_range_one_clamped() {
        let mut state = UiState::default();
        let before = state.remembered_options();
        assert!(!state.restore_remembered_option("no_such.key", "1"));
        assert!(!state.restore_remembered_option("tonemapper.operator", "filmic"));
        assert!(!state.restore_remembered_option("wireframe.color", "#zzzzzz"));
        assert!(!state.restore_remembered_option("ambient_occlusion.radius", "NaN"));
        // Hiding colliders was once this setting's third value; it is the
        // toolbar's Colliders toggle now, which is not remembered, so a file from
        // then reads as the default style with the colliders shown.
        assert!(!state.restore_remembered_option("colliders.display", "hidden"));
        assert!(!state.restore_remembered_option("wireframe.colliders", "hidden"));
        assert_eq!(state.remembered_options(), before);

        assert!(state.restore_remembered_option("ambient_occlusion.radius", "1e9"));
        assert_eq!(state.gtao.radius, range::AO_RADIUS_MAX);
        assert!(state.restore_remembered_option("uv_checker.tiling", "0"));
        assert_eq!(state.uv_checker.tiling, range::CHECKER_TILING_MIN);
        assert!(state.restore_remembered_option("camera.field_of_view", "179"));
        assert_eq!(state.camera.fov_degrees, range::CAMERA_FOV_MAX);
        assert!(state.restore_remembered_option("camera.fly_speed", "0"));
        assert_eq!(state.camera.fly_speed, range::CAMERA_FLY_SPEED_MIN);
    }
}
