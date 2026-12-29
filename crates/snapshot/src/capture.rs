//! Drawing a subject through the viewer's renderer on a windowless GPU.

use std::sync::{Arc, Weak};

use glam::{Vec2, Vec3};
use image::RgbaImage;
use review_batch::render::{Drawing, Look, View};
use review_model::{Bounds, ModelData};
use review_render::{
    CameraProjection, FramingArea, Gpu, GpuError, OrbitCamera, Renderer, RendererConfig,
    SceneFrame, SceneLook, Selection, SelectionView, TrajectoryOverlay, TrajectoryStyle,
};

use crate::keys::snapshot as k;
use crate::look::scene;
use crate::subjects::Subject;

/// More than ambient occlusion ever takes to converge (24 frames); a frame cap,
/// not a target.
const MAX_FRAMES_PER_VIEW: usize = 64;

pub struct Capture<'a> {
    gpu: Gpu,
    renderer: Renderer,
    drawing: &'a Drawing,
    /// The renderer caches a mesh's GPU buffers by revision, so every model
    /// needs its own - the same rule `app` follows for every mesh it hands over.
    next_revision: u64,
    /// The model last drawn and the revision it was given. Held weakly, which keeps
    /// its address from being given to the next model while its memory is.
    current: Option<(Weak<ModelData>, u64)>,
}

/// What a device that would not draw says, in words.
fn refused(error: &GpuError) -> String {
    match error {
        GpuError::TooLarge { .. } => k::model_too_big(error.to_string()),
        _ => k::gpu_failed(error.to_string()),
    }
}

impl<'a> Capture<'a> {
    pub fn new(drawing: &'a Drawing) -> Result<Self, String> {
        let (width, height) = drawing.size;
        let gpu = Gpu::headless(width, height).map_err(|error| k::no_gpu(error.to_string()))?;
        let mut renderer = Renderer::new(RendererConfig::default());
        renderer.set_camera_aspect_ratio(width as f32 / height as f32);
        Ok(Self {
            gpu,
            renderer,
            drawing,
            next_revision: 1,
            current: None,
        })
    }

    /// The camera for `view`, framed on `bounds` into what the chrome leaves.
    pub fn camera(&self, view: &View, bounds: Bounds) -> OrbitCamera {
        let (width, height) = self.drawing.size;
        let (width, height) = (width as f32, height as f32);
        let [left, top, right, bottom] = self.drawing.chrome.map(|inset| inset as f32);
        let area = FramingArea {
            aspect_ratio: width / height,
            visible_min: Vec2::new(left / width, top / height),
            visible_max: Vec2::new(1.0 - right / width, 1.0 - bottom / height),
        };
        let mut camera = OrbitCamera {
            yaw: view.yaw_degrees.to_radians(),
            pitch: view.pitch_degrees.to_radians().clamp(-1.5, 1.5),
            aspect_ratio: area.aspect_ratio,
            ..OrbitCamera::default()
        }
        .framed_to_bounds(bounds, area, CameraProjection::Perspective);
        if let Some(focus) = view.focus {
            camera.target = bounds.min + Vec3::from_array(focus) * bounds.size();
        }
        camera.distance /= view.zoom;
        camera
    }

    /// A picture of `subject` from `camera`, in its pose and with its overlays.
    pub fn picture(
        &mut self,
        subject: &Subject,
        camera: OrbitCamera,
        look: Look,
    ) -> Result<RgbaImage, String> {
        let posed = &subject.posed;
        let mut look = scene(look, self.drawing);
        // Where a bone is marked. With curves, a bone is selected to see its own.
        look.debug.show_skeleton |= !posed.selected_bones.is_empty() && posed.paths.is_empty();
        let mut image = self.draw(subject, camera, &look, true)?;
        self.dim_chrome(&mut image);
        Ok(image)
    }

    /// The normals of what is seen of `subject` from `camera`, to be read back pixel by
    /// pixel: nothing is drawn over them, whatever the pictures have there.
    pub fn normals(&mut self, subject: &Subject, camera: OrbitCamera) -> Result<RgbaImage, String> {
        let look = scene(Look::Normals, &Drawing::default());
        self.draw(subject, camera, &look, false)
    }

    /// Render `subject` in its pose, `marked` with what goes over it or not, and read
    /// the frame back.
    fn draw(
        &mut self,
        subject: &Subject,
        camera: OrbitCamera,
        look: &SceneLook,
        marked: bool,
    ) -> Result<RgbaImage, String> {
        let posed = &subject.posed;
        let model = Arc::downgrade(&subject.model);
        let revision = match &self.current {
            Some((current, revision)) if current.ptr_eq(&model) => *revision,
            _ => {
                let revision = self.next_revision;
                self.next_revision += 1;
                self.renderer.set_model_materials(&subject.model.materials);
                self.renderer.bind_imported_textures(&subject.textures);
                self.current = Some((model, revision));
                revision
            }
        };
        self.renderer.camera = camera;

        // A wire-drawn part's surface is left out, as a hidden one's is.
        let mut surface_hidden = subject.hidden.clone();
        surface_hidden.extend_from_slice(&subject.wire);
        surface_hidden.sort_unstable();
        surface_hidden.dedup();
        let plain = SceneFrame {
            hidden_meshes: &surface_hidden,
            // One pose per subject, and the palette lives with the subject's own
            // mesh, so a fixed revision is enough to upload it once.
            pose: posed.deform.as_ref(),
            pose_revision: 1,
            scene_bounds: posed.envelope.or_else(|| subject.bounds()),
            ..SceneFrame::new(&subject.model, revision, look)
        };
        let first_selected = posed.selected_nodes.first();
        let over = SceneFrame {
            wire_meshes: &subject.wire,
            selection: SelectionView {
                selection: first_selected
                    .map_or(Selection::None, |&node| Selection::Node(node as usize)),
                ..SelectionView::default()
            },
            selected_bones: &posed.selected_bones,
            selected_nodes: &posed.selected_nodes,
            // Keyed on the subject's revision: each has its own paths.
            trajectories: (!posed.paths.is_empty()).then(|| TrajectoryOverlay {
                revision,
                paths: &posed.paths,
                shown: &posed.shown,
                style: self.curve_style(),
            }),
            ..plain
        };
        let scene = if marked { over } else { plain };

        // Ambient occlusion converges over a run of still frames, exactly as it
        // does on screen; keep drawing until it says it is done.
        for _ in 0..MAX_FRAMES_PER_VIEW {
            let mut frame = self
                .gpu
                .begin_frame()
                .map_err(|error| refused(&error))?
                .ok_or_else(|| review_localization::tr(k::NO_FRAME).into_owned())?;
            self.renderer
                .render_scene(&mut frame, &scene)
                .map_err(|error| refused(&error))?;
            frame.begin_swapchain_pass();
            let _ = frame.finish(false);
            if !self.renderer.is_ao_converging() {
                break;
            }
        }
        let pixels = self.gpu.read_back().map_err(|error| refused(&error))?;
        let (width, height) = self.drawing.size;
        Ok(RgbaImage::from_raw(width, height, pixels)
            .expect("a frame is as big as the backbuffer it is read from"))
    }

    /// The animation curves as asked for, and otherwise as the viewer starts with them.
    fn curve_style(&self) -> TrajectoryStyle {
        let asked = self.drawing.curves.unwrap_or_default();
        let usual = TrajectoryStyle::default();
        TrajectoryStyle {
            smooth: asked.smooth,
            width: asked.width.unwrap_or(usual.width),
            opacity: asked.opacity.unwrap_or(usual.opacity),
            dot_size: asked.dot_size.unwrap_or(usual.dot_size),
        }
    }

    /// Darken what the chrome covers, leaving enough of it to see what a
    /// framing put underneath.
    fn dim_chrome(&self, image: &mut RgbaImage) {
        let [left, top, right, bottom] = self.drawing.chrome;
        let (width, height) = self.drawing.size;
        for (x, y, pixel) in image.enumerate_pixels_mut() {
            if x < left || y < top || x >= width - right || y >= height - bottom {
                for channel in &mut pixel.0[..3] {
                    *channel = (u16::from(*channel) * 3 / 10 + 20) as u8;
                }
            }
        }
    }
}
