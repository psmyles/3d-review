//! What only a real device can answer: how much the renderer can hold, and what it
//! costs when the device refuses something.
//!
//! Every frame here is drawn by a windowless [`Gpu`], so nothing appears on screen.
//! A machine without a graphics device skips these tests, as the fixture tests skip
//! a missing fixture, unless `REVIEW_REQUIRE_FIXTURES` says this run may not
//! (`scripts/check`).

#![cfg(feature = "headless")]

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use glam::{Mat4, Vec2, Vec3, Vec4};
use review_model::{
    LocalTransform, MaterialImportDefaults, MaterialMap, ModelData, NodeKind, SceneNode,
    TriangleData, Vertex,
};
use review_render::{
    AntiAliasing, CameraProjection, ChannelSelect, DecodedImage, EnvironmentSettings, FramingArea,
    Gpu, GpuResult, GtaoSettings, MsaaSamples, OrbitCamera, Renderer, RendererConfig,
    SceneDebugOptions, SceneFrame, SelectionView, ShadingMode, TextureSlot, TonemapSettings,
    ViewportBackground,
};
use sokol::gfx as sg;

/// sokol_gfx is one per process, so the tests take turns with it.
static DEVICE: Mutex<()> = Mutex::new(());

/// A windowless GPU, a renderer, and this test's turn with the device.
struct Stage {
    renderer: Renderer,
    anti_aliasing: AntiAliasing,
    gpu: Gpu,
    _turn: MutexGuard<'static, ()>,
}

impl Stage {
    /// `None` on a machine with no graphics device, which is a skipped test.
    fn new(width: u32, height: u32) -> Option<Self> {
        // A test that failed while it held the device poisons the lock; the device
        // itself went down with that test's `Gpu`.
        let turn = DEVICE.lock().unwrap_or_else(PoisonError::into_inner);
        match Gpu::headless(width, height) {
            Ok(gpu) => Some(Self {
                renderer: Renderer::new(RendererConfig::default()),
                anti_aliasing: AntiAliasing::default(),
                gpu,
                _turn: turn,
            }),
            Err(error) => {
                assert!(
                    std::env::var_os("REVIEW_REQUIRE_FIXTURES").is_none_or(|value| value == "0"),
                    "REVIEW_REQUIRE_FIXTURES is set, so this run may not skip: {error}"
                );
                eprintln!("skipped, no graphics device: {error}");
                None
            }
        }
    }

    /// Draw `model` head-on, filling the image and coloured by its textures alone,
    /// and return the picture.
    fn draw_flat(&mut self, model: &ModelData) -> Picture {
        self.try_draw_flat(model).expect("the scene draws")
    }

    fn try_draw_flat(&mut self, model: &ModelData) -> GpuResult<Picture> {
        let (width, height) = self.gpu.size();
        let aspect_ratio = width as f32 / height as f32;
        self.renderer.camera = OrbitCamera {
            yaw: 0.0,
            pitch: 0.0,
            aspect_ratio,
            ..OrbitCamera::default()
        }
        .framed_to_bounds(
            model.bounds.expect("the model has geometry"),
            FramingArea::whole(aspect_ratio),
            CameraProjection::Perspective,
        );
        let scene = SceneFrame {
            model,
            model_revision: 1,
            debug: SceneDebugOptions {
                shading_mode: ShadingMode::Unlit,
                show_grid: false,
                ..SceneDebugOptions::default()
            },
            projection: CameraProjection::Perspective,
            environment: EnvironmentSettings::default(),
            gtao: GtaoSettings {
                enabled: false,
                ..GtaoSettings::default()
            },
            tonemap: TonemapSettings {
                enabled: false,
                ..TonemapSettings::default()
            },
            anti_aliasing: self.anti_aliasing,
            selection: SelectionView::default(),
            hidden_meshes: &[],
            wire_meshes: &[],
            palette: &[],
            selected_bones: &[],
            selected_nodes: &[],
            hover: None,
            hover_bone: None,
            background: ViewportBackground::Black,
            transparent_background: false,
            pose: None,
            pose_revision: 0,
            scene_bounds: None,
            pixels_per_point: 1.0,
            audit: None,
            trajectories: None,
        };
        {
            let mut frame = self.gpu.begin_frame().expect("the backbuffer has a size");
            self.renderer.render_scene(&mut frame, &scene)?;
            frame.begin_swapchain_pass();
            let _ = frame.finish(false);
        }
        self.gpu.read_back().map(Picture)
    }
}

/// Take every image slot the device has left, so that the next image is refused.
fn take_every_image_slot() -> Vec<sg::Image> {
    let mut taken = Vec::new();
    while sg::query_stats().total.images.free > 0 {
        taken.push(sg::alloc_image());
    }
    taken
}

/// A finished frame, as RGBA8 rows.
struct Picture(Vec<u8>);

impl Picture {
    /// How many pixels show `color`, give or take what one trip through linear light
    /// and back rounds off.
    fn pixels_of(&self, color: [u8; 3]) -> usize {
        let (pixels, _) = self.0.as_chunks::<4>();
        pixels
            .iter()
            .filter(|pixel| {
                pixel
                    .iter()
                    .zip(color)
                    .all(|(&drawn, wanted)| drawn.abs_diff(wanted) <= 2)
            })
            .count()
    }
}

/// Colour `index` of 216 that are far enough apart to tell from one another, and
/// from the black, white and grey a missing texture could draw as.
fn swatch(index: usize) -> [u8; 3] {
    [index % 6, index / 6 % 6, index / 36 % 6].map(|step| 35 + 34 * step as u8)
}

/// A wall of `count` tiles facing the camera, each with a material of its own.
fn tiled_wall(count: usize) -> ModelData {
    let columns = (count as f32).sqrt().ceil() as usize;
    let mut model = ModelData {
        nodes: vec![SceneNode {
            name: "wall".to_owned(),
            parent: None,
            mesh_part: Some(0),
            source_vertex_count: count * 4,
            transform: Mat4::IDENTITY,
            rest_local: LocalTransform::IDENTITY,
            kind: NodeKind::Mesh,
            bone: None,
        }],
        triangles: TriangleData {
            to_face: Vec::new(),
            material: (0..count as u32).flat_map(|tile| [tile; 2]).collect(),
            node: vec![0; count * 2],
        },
        materials: (0..count)
            .map(|tile| MaterialImportDefaults {
                name: format!("tile {tile}"),
                base_color: Vec3::ONE,
                smoothness: 0.0,
                metallic: 0.0,
                emissive: Vec3::ZERO,
                emission_factor: 1.0,
                maps: [None; MaterialMap::COUNT],
            })
            .collect(),
        ..ModelData::default()
    };
    for tile in 0..count {
        let corner = Vec3::new((tile % columns) as f32, (tile / columns) as f32, 0.0);
        let first = model.vertices.len() as u32;
        for uv in [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y] {
            model.vertices.push(Vertex {
                position: corner + uv.extend(0.0),
                normal: Vec3::Z,
                uv,
                tangent: Vec4::new(1.0, 0.0, 0.0, 1.0),
                vertex_color: Vec4::ONE,
            });
        }
        model
            .indices
            .extend([0, 1, 2, 0, 2, 3].map(|corner| first + corner));
    }
    model.recompute_bounds();
    model
}

/// A small image of one colour.
fn flat_image([r, g, b]: [u8; 3]) -> Arc<DecodedImage> {
    Arc::new(DecodedImage {
        width: 4,
        height: 4,
        rgba: [r, g, b, 255].repeat(16),
        rgba_linear: None,
        source_channels: 4,
        source_bit_depth: 8,
        source_format: "test",
        mips: Default::default(),
    })
}

/// Give every material of `model` a base color texture of its own colour.
fn bind_swatches(renderer: &mut Renderer, model: &ModelData) {
    renderer.set_model_materials(&model.materials);
    for tile in 0..model.materials.len() {
        renderer.set_texture_slot(
            tile,
            TextureSlot::BaseColor,
            PathBuf::from(format!("tile-{tile}.png")),
            flat_image(swatch(tile)),
            ChannelSelect::Rgb,
        );
    }
}

/// The tiles of `model` that do not show their own texture.
fn untextured_tiles(picture: &Picture, model: &ModelData) -> Vec<usize> {
    (0..model.materials.len())
        .filter(|&tile| picture.pixels_of(swatch(tile)) < 100)
        .collect()
}

/// A model with a couple of hundred textures shows every one of them. sokol's own
/// pool sizes stop at 128 images, the renderer's included.
#[test]
fn a_model_with_two_hundred_textures_shows_them_all() {
    let Some(mut stage) = Stage::new(512, 512) else {
        return;
    };
    let wall = tiled_wall(200);
    bind_swatches(&mut stage.renderer, &wall);
    let picture = stage.draw_flat(&wall);
    assert_eq!(untextured_tiles(&picture, &wall), Vec::<usize>::new());
}

/// New render targets take the place of the old ones rather than standing beside them,
/// so neither a resize nor another anti-aliasing level needs room for both. A model
/// that has filled the device leaves none, and a set that is refused is a blank
/// viewport.
#[test]
fn new_render_targets_need_no_room_beside_the_old() {
    let Some(mut stage) = Stage::new(256, 256) else {
        return;
    };
    let wall = tiled_wall(4);
    bind_swatches(&mut stage.renderer, &wall);
    stage.draw_flat(&wall);
    take_every_image_slot();

    stage.gpu.resize(320, 200);
    let picture = stage.draw_flat(&wall);
    assert_eq!(untextured_tiles(&picture, &wall), Vec::<usize>::new());

    stage.anti_aliasing.msaa = MsaaSamples::X4;
    let picture = stage.draw_flat(&wall);
    assert_eq!(untextured_tiles(&picture, &wall), Vec::<usize>::new());
}

/// Render targets the device refuses fail that frame with an error, in a debug build
/// too, and the next frame asks again.
#[test]
fn refused_render_targets_fail_the_frame_and_are_asked_for_again() {
    let Some(mut stage) = Stage::new(256, 256) else {
        return;
    };
    let wall = tiled_wall(4);
    bind_swatches(&mut stage.renderer, &wall);
    stage.anti_aliasing.enabled = false;
    stage.draw_flat(&wall);

    // Anti-aliased targets take more images than the plain ones they replace.
    let taken = take_every_image_slot();
    stage.anti_aliasing.enabled = true;
    assert!(stage.try_draw_flat(&wall).is_err());

    taken.into_iter().for_each(sg::dealloc_image);
    let picture = stage.draw_flat(&wall);
    assert_eq!(untextured_tiles(&picture, &wall), Vec::<usize>::new());
}
