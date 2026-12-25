//! The scene's own settings: axes, time mode, and the metadata beside them.

use review_model::{Axis, CoordinateAxes, SourceExtras};

use super::*;

/// The `ufbxw_time_mode` code for a frame rate, when it is one of the standard
/// modes; `None` means custom.
pub(crate) fn time_mode_for(fps: f64) -> Option<i32> {
    const MODES: [(f64, i32); 12] = [
        (120.0, 1),
        (100.0, 2),
        (60.0, 3),
        (50.0, 4),
        (48.0, 5),
        (30.0, 6),
        (25.0, 10),
        (24.0, 11),
        (1000.0, 12),
        (96.0, 15),
        (72.0, 16),
        (59.94, 17),
    ];
    MODES
        .into_iter()
        .find(|(rate, _)| (fps - rate).abs() < 1e-3)
        .map(|(_, mode)| mode)
}

/// The `ufbxw_coordinate_axis` codes of `axes`, or -1 for each when the source
/// declared none.
pub(crate) fn axis_codes(axes: Option<CoordinateAxes>) -> [i32; 3] {
    let code = |axis: Axis| match axis {
        Axis::PositiveX => 0,
        Axis::NegativeX => 1,
        Axis::PositiveY => 2,
        Axis::NegativeY => 3,
        Axis::PositiveZ => 4,
        Axis::NegativeZ => 5,
    };
    axes.map_or([-1; 3], |axes| [axes.right, axes.up, axes.front].map(code))
}

/// Scene settings and metadata from the capture.
pub(crate) fn build_settings(scene: &mut SceneData, extras: &SourceExtras) {
    let source = &extras.scene;
    // The source's own mode when it was a standard one; otherwise its rate as
    // a custom mode, so the clips play at the speed they were authored.
    let fps = source.frames_per_second;
    scene.settings.time_mode = match source.time_mode {
        review_model::extras::TimeMode::Custom | review_model::extras::TimeMode::Default => {
            time_mode_for(fps).unwrap_or(14)
        }
        other => other.code() as i32,
    };
    scene.settings.frame_rate = fps;
    scene.settings.settings_props = scene.push_props(&source.settings_props);
    scene.settings.scene_info_props = scene.push_props(&source.scene_props);
    scene.settings.original_application = [
        c_string_or_empty(&source.original_application.vendor),
        c_string_or_empty(&source.original_application.name),
        c_string_or_empty(&source.original_application.version),
    ];
    scene.settings.original_filename = c_string_or_empty(&source.original_file_path);
}
