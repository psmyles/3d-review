//! Which views the bounding box's dimension labels are drawn in this frame, and
//! through which camera.

use review_model::{ModelData, SceneBvh};
use review_render::OrbitCamera;

use super::{OptOverlayView, split_halves};
use crate::dimensions::DimensionView;
use crate::opt_state::{ComparisonSide, OptLayout};
use crate::state::{UiState, ViewControl, WorkspaceMode};

/// The labelled views this frame: normally one over the whole viewport, but two in
/// the Opt split — each with its own mesh, camera and half of the screen — and one
/// over the left half in the Aud split, whose right half is a UV layout.
///
/// `screen` is the whole window, which is what a single view's clip space maps onto
/// (the renderer draws the scene over the full backbuffer and the chrome paints on
/// top); `viewport` is the chrome-free area, which labels are kept inside and which
/// the split halves.
pub(super) fn dimension_views<'a>(
    state: &mut UiState,
    camera: OrbitCamera,
    model: &'a ModelData,
    bvh: Option<&'a SceneBvh>,
    opt: Option<OptOverlayView<'a>>,
    screen: egui::Rect,
    viewport: egui::Rect,
) -> Vec<DimensionView<'a>> {
    // The labels belong to the drawn box, so a view that draws over it (an
    // overdraw count) takes them with it.
    if !state.debug.show_bounding_box || state.overridden(ViewControl::BoundingBox).is_some() {
        return Vec::new();
    }
    let source_bounds = state.measured_bounds(model);
    // Measured before the branch so the cache is refreshed in whichever layout is up,
    // including the overlay, where only one of the two meshes is labelled.
    let level = opt.and_then(|opt| opt.level);
    let level_bounds = level.map(|level| state.processed_bounds(level.model, level.revision));

    // The split lays out two halves whether or not a run has landed — until one does,
    // the renderer draws the source into both — so the right half falls back to the
    // source rather than losing its labels. Every other case is a single view over
    // the whole screen, including an overlay with nothing processed, which the
    // renderer draws as the plain 3D scene.
    let split = state.mode == WorkspaceMode::Opt && state.opt.layout == OptLayout::Split;
    if split && let Some(opt) = opt {
        let (left, right) = split_halves(viewport);
        // Once a level exists its own measurement stands even when it is `None` — the
        // scope selecting no geometry there means the renderer draws no box on that
        // half either, so labelling it with the source's would describe nothing.
        let (right_bounds, right_model, right_bvh) = match level {
            Some(level) => (level_bounds.flatten(), level.model, level.bvh),
            None => (source_bounds, model, bvh),
        };
        return [
            (source_bounds, model, bvh, camera, left),
            (right_bounds, right_model, right_bvh, opt.camera, right),
        ]
        .into_iter()
        .filter_map(|(bounds, model, bvh, camera, half)| {
            Some(DimensionView {
                // Each view is half as wide as the area it draws into, and the
                // renderer corrects its camera's aspect to match; a label projected
                // through the uncorrected one drifts sideways from its own box.
                camera: half_camera(camera, half),
                model,
                bvh,
                bounds: bounds?,
                image: half,
                clamp: half,
            })
        })
        .collect();
    }

    // The Opt UV view draws the processed mesh (the source until a run lands) into
    // the left half alone, through the source camera; the right half is its layout.
    if state.mode == WorkspaceMode::Opt && state.opt.layout == OptLayout::Uv {
        let (left, _) = split_halves(viewport);
        let (bounds, model, bvh) = match level {
            Some(level) => (level_bounds.flatten(), level.model, level.bvh),
            None => (source_bounds, model, bvh),
        };
        return bounds
            .map(|bounds| DimensionView {
                camera: half_camera(camera, left),
                model,
                bvh,
                bounds,
                image: left,
                clamp: left,
            })
            .into_iter()
            .collect();
    }

    // The Aud split draws the model into the left half alone — the right half is the
    // focused finding's UV layout, which has no box to label — through a camera the
    // renderer re-aspects for that half, exactly as one half of the Opt split. Projected
    // through the whole window instead, the labels spread out from the box they name
    // and land over the UV view.
    if state.mode == WorkspaceMode::Aud && state.aud.split() {
        let (left, _) = split_halves(viewport);
        return source_bounds
            .map(|bounds| DimensionView {
                camera: half_camera(camera, left),
                model,
                bvh,
                bounds,
                image: left,
                clamp: left,
            })
            .into_iter()
            .collect();
    }

    // One view. In the overlay layout both meshes share the space, so the labels
    // describe whichever reads as solid — otherwise a swapped overlay measures the
    // mesh underneath the one you can see. Its two cameras are synced, so either
    // serves to project with.
    let (bounds, model, bvh) = match level {
        Some(level) if state.opt.side == ComparisonSide::Processed => {
            (level_bounds.flatten(), level.model, level.bvh)
        }
        _ => (source_bounds, model, bvh),
    };
    bounds
        .map(|bounds| DimensionView {
            camera,
            model,
            bvh,
            bounds,
            image: screen,
            clamp: viewport,
        })
        .into_iter()
        .collect()
}

/// `camera` re-aspected for one half of a split. Each view is half as wide as
/// the area it draws into, and the renderer corrects for that on its side; a label
/// projected through the uncorrected camera would drift horizontally from the box it
/// belongs to.
fn half_camera(mut camera: OrbitCamera, half: egui::Rect) -> OrbitCamera {
    if half.height() > 0.0 {
        camera.aspect_ratio = half.width() / half.height();
    }
    camera
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Aud split draws the model into the left half only, through a camera
    /// re-aspected for it, so that is where its dimension labels must project.
    /// They used to be projected through the whole window, landing away from the
    /// box and over the UV view.
    #[test]
    fn the_aud_split_labels_its_model_half() {
        let model = review_model::demo_cube_model();
        let rule = review_audit::RuleId::ALL
            .iter()
            .copied()
            .find(|rule| rule.is_uv())
            .expect("a UV rule to focus");
        let mut state = UiState {
            mode: WorkspaceMode::Aud,
            bounds: model.bounds,
            ..UiState::default()
        };
        state.debug.show_bounding_box = true;
        state.aud.view = Some(review_audit::DiagnosticView::Issues);
        state.aud.focus = Some(crate::aud_state::AuditFocus::Rule(rule));
        assert!(state.aud.split(), "the fixture must split the viewport");

        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 900.0));
        let viewport = egui::Rect::from_min_max(egui::pos2(300.0, 40.0), egui::pos2(1300.0, 870.0));
        let views = dimension_views(
            &mut state,
            OrbitCamera::default(),
            &model,
            None,
            None,
            screen,
            viewport,
        );
        let (left, _) = split_halves(viewport);
        assert_eq!(views.len(), 1, "one labelled view: the model half");
        let view = &views[0];
        assert_eq!(view.image, left, "projected into the wrong rect");
        assert_eq!(view.clamp, left, "labels may spill over the UV half");
        assert!(
            (view.camera.aspect_ratio - left.width() / left.height()).abs() < 1e-5,
            "the camera is not re-aspected for its half"
        );

        // Not split: one view over the whole window, as before.
        state.aud.focus = None;
        let views = dimension_views(
            &mut state,
            OrbitCamera::default(),
            &model,
            None,
            None,
            screen,
            viewport,
        );
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].image, screen);
    }
}
