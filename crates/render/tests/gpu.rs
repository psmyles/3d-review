//! What only a real device can answer: how much the renderer can hold, and what it
//! costs when the device refuses something.
//!
//! Every frame here is drawn by a windowless [`Gpu`], so nothing appears on screen.
//! `REVIEW_GPU_TESTS` decides what happens on a machine that cannot draw
//! ([`Drawing`]).

#![cfg(feature = "headless")]

use std::ffi::OsStr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use glam::{Mat4, Vec2, Vec3, Vec4};
use review_model::{
    LocalTransform, MaterialImportDefaults, MaterialMap, ModelData, NodeKind, SceneNode,
    TriangleData, Vertex,
};
use review_render::{
    AlphaMode, CameraProjection, ChannelSelect, DecodedImage, EguiRenderer, FramingArea, Gpu,
    GpuResult, MaterialChange, MaterialEdit, MsaaSamples, OrbitCamera, Renderer, RendererConfig,
    SceneFrame, SceneLook, ShadingMode, TextureSlot,
};
use sokol::gfx as sg;

/// What this run does about the tests that draw, as `REVIEW_GPU_TESTS` says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drawing {
    /// `require`, which the gate sets: no graphics device is a failure, so a green run
    /// cannot mean that nothing was drawn.
    Required,
    /// `skip`, for a machine whose device is not fit to test on: it is not even
    /// brought up.
    Skipped,
    /// Unset, as in a plain `cargo test`: drawn where there is a device.
    IfPossible,
}

impl Drawing {
    fn asked_for(value: Option<&OsStr>) -> Self {
        let Some(value) = value else {
            return Self::IfPossible;
        };
        match value.to_str() {
            Some("require") => Self::Required,
            Some("skip") => Self::Skipped,
            // Read as unset, a typo in the gate would leave these tests out unnoticed.
            _ => panic!("REVIEW_GPU_TESTS is {value:?}; it takes `require` or `skip`"),
        }
    }
}

/// sokol_gfx is one per process, so the tests take turns with it.
static DEVICE: Mutex<()> = Mutex::new(());

/// A windowless GPU, a renderer, and this test's turn with the device.
struct Stage {
    renderer: Renderer,
    look: SceneLook,
    gpu: Gpu,
    _turn: MutexGuard<'static, ()>,
}

impl Stage {
    /// `None` when this run is not to draw, or has nothing to draw with: a skipped
    /// test. Every test here that needs a device starts with this.
    fn new(width: u32, height: u32) -> Option<Self> {
        let drawing = Drawing::asked_for(std::env::var_os("REVIEW_GPU_TESTS").as_deref());
        if drawing == Drawing::Skipped {
            eprintln!("skipped: REVIEW_GPU_TESTS says so");
            return None;
        }
        // A test that failed while it held the device poisons the lock; the device
        // itself went down with that test's `Gpu`.
        let turn = DEVICE.lock().unwrap_or_else(PoisonError::into_inner);
        match Gpu::headless(width, height) {
            Ok(gpu) => Some(Self {
                renderer: Renderer::new(RendererConfig::default()),
                look: flat_look(),
                gpu,
                _turn: turn,
            }),
            Err(error) => {
                assert_ne!(
                    drawing,
                    Drawing::Required,
                    "REVIEW_GPU_TESTS requires a graphics device, and there is none: {error}"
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
        let scene = SceneFrame::new(model, 1, &self.look);
        {
            let mut frame = self
                .gpu
                .begin_frame()
                .expect("the device is there")
                .expect("the backbuffer has a size");
            self.renderer.render_scene(&mut frame, &scene)?;
            frame.begin_swapchain_pass();
            let _ = frame.finish(false);
        }
        self.gpu.read_back().map(Picture)
    }

    /// Draw `model` until its ambient occlusion has nothing left to average.
    fn draw_until_settled(&mut self, model: &ModelData) {
        for _ in 0..100 {
            self.draw_flat(model);
            if !self.renderer.is_ao_converging() {
                return;
            }
        }
        panic!("the ambient occlusion never settles");
    }

    /// Draw an interface over an empty frame, one pixel to the point, and return what
    /// the device had to say about it with the picture.
    fn draw_interface(
        &mut self,
        chrome: &mut EguiRenderer,
        ctx: &egui::Context,
        add_contents: impl FnMut(&mut egui::Ui),
    ) -> (GpuResult<()>, Picture) {
        let output = ctx.run_ui(egui::RawInput::default(), add_contents);
        let prepared = {
            let mut frame = self
                .gpu
                .begin_frame()
                .expect("the device is there")
                .expect("the backbuffer has a size");
            let prepared = chrome.prepare(
                ctx,
                output.shapes,
                output.textures_delta,
                output.pixels_per_point,
                frame.size(),
            );
            frame.begin_swapchain_pass();
            chrome.paint(&frame, output.pixels_per_point);
            let _ = frame.finish(false);
            prepared
        };
        chrome.free_textures();
        (
            prepared,
            Picture(self.gpu.read_back().expect("the frame reads back")),
        )
    }
}

/// A look that shows a model's textures as they are: no light, no occlusion, no tone
/// curve and no grid.
fn flat_look() -> SceneLook {
    let mut look = SceneLook::default();
    look.debug.shading_mode = ShadingMode::Unlit;
    look.debug.show_grid = false;
    look.gtao.enabled = false;
    look.tonemap.enabled = false;
    look
}

/// Take the device's image slots until `left` are free, so that one image more than
/// that is refused.
fn take_image_slots(left: u32) -> Vec<sg::Image> {
    let mut taken = Vec::new();
    while sg::query_stats().total.images.free > left {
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

/// Load `model`'s materials afresh, each with a base color texture of its own colour.
fn bind_swatches(renderer: &mut Renderer, model: &ModelData) {
    renderer.set_model_materials(&model.materials);
    for tile in 0..model.materials.len() {
        renderer.set_texture_slot(
            tile,
            TextureSlot::BaseColor,
            tile_path(tile),
            flat_image(swatch(tile)),
            ChannelSelect::Rgb,
        );
    }
}

fn tile_path(tile: usize) -> PathBuf {
    PathBuf::from(format!("tile-{tile}.png"))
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

/// A new model's textures take the place of the last model's, so a device with room
/// for one set shows both models in full.
#[test]
fn a_new_models_textures_need_no_room_beside_the_last_ones() {
    let Some(mut stage) = Stage::new(256, 256) else {
        return;
    };
    let wall = tiled_wall(40);
    bind_swatches(&mut stage.renderer, &wall);
    stage.draw_flat(&wall);
    take_image_slots(0);

    bind_swatches(&mut stage.renderer, &wall);
    let picture = stage.draw_flat(&wall);
    assert_eq!(untextured_tiles(&picture, &wall), Vec::<usize>::new());
    assert_eq!(
        stage.renderer.take_refused_textures(),
        Vec::<PathBuf>::new()
    );
}

/// A texture the device refuses is named, once, and only its own material is drawn
/// without it.
#[test]
fn a_refused_texture_is_named_once() {
    let Some(mut stage) = Stage::new(256, 256) else {
        return;
    };
    let wall = tiled_wall(6);
    stage.renderer.set_model_materials(&wall.materials);
    stage.draw_flat(&wall);

    take_image_slots(4);
    bind_swatches(&mut stage.renderer, &wall);
    // Another slot of a refused texture's own material, sampled as data rather than
    // as colour: a second upload of the same file, and refused as well.
    let refused_image = flat_image(swatch(5));
    for slot in [TextureSlot::BaseColor, TextureSlot::Roughness] {
        let image = Arc::clone(&refused_image);
        let channel = ChannelSelect::R;
        stage
            .renderer
            .set_texture_slot(5, slot, tile_path(5), image, channel);
    }
    let picture = stage.draw_flat(&wall);
    assert_eq!(untextured_tiles(&picture, &wall), [4, 5]);
    assert_eq!(
        stage.renderer.take_refused_textures(),
        [tile_path(4), tile_path(5)]
    );

    // An edit syncs the table again, and the same images are not said again.
    stage.renderer.set_material_param(MaterialEdit {
        index: 0,
        change: MaterialChange::Roughness(0.5),
    });
    stage.draw_flat(&wall);
    assert_eq!(
        stage.renderer.take_refused_textures(),
        Vec::<PathBuf>::new()
    );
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
    take_image_slots(0);

    stage.gpu.resize(320, 200);
    let picture = stage.draw_flat(&wall);
    assert_eq!(untextured_tiles(&picture, &wall), Vec::<usize>::new());

    stage.look.anti_aliasing.msaa = MsaaSamples::X4;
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
    stage.look.anti_aliasing.enabled = false;
    stage.draw_flat(&wall);

    // Anti-aliased targets take more images than the plain ones they replace.
    let taken = take_image_slots(0);
    stage.look.anti_aliasing.enabled = true;
    assert!(stage.try_draw_flat(&wall).is_err());

    taken.into_iter().for_each(sg::dealloc_image);
    let picture = stage.draw_flat(&wall);
    assert_eq!(untextured_tiles(&picture, &wall), Vec::<usize>::new());
}

/// Ambient occlusion is averaged over a still picture and then left alone, so a
/// material that begins to cut its surface away, or cuts it elsewhere, has to start
/// the average over: a leaf card whose opacity map arrives late would keep the shadow
/// of the whole card. One that is only shaded differently does not.
#[test]
fn the_occlusion_follows_what_a_material_cuts_away() {
    let Some(mut stage) = Stage::new(64, 64) else {
        return;
    };
    let wall = tiled_wall(2);
    stage.look.gtao.enabled = true;
    stage.renderer.set_model_materials(&wall.materials);
    stage.draw_until_settled(&wall);

    let param = |change| {
        move |renderer: &mut Renderer| {
            renderer.set_material_param(MaterialEdit { index: 1, change });
        }
    };
    let map = |slot| {
        move |renderer: &mut Renderer| {
            renderer.set_texture_slot(1, slot, tile_path(1), flat_image([90; 3]), ChannelSelect::R);
        }
    };
    let opacity = TextureSlot::Opacity.index();
    type Edit<'a> = &'a dyn Fn(&mut Renderer);
    let edits: [(&str, bool, Edit<'_>); 7] = [
        ("roughness", false, &param(MaterialChange::Roughness(0.1))),
        ("base color map", false, &map(TextureSlot::BaseColor)),
        (
            "alpha clip",
            true,
            &param(MaterialChange::AlphaMode(AlphaMode::Clip)),
        ),
        ("opacity map", true, &map(TextureSlot::Opacity)),
        (
            "opacity channel",
            true,
            &param(MaterialChange::Channel(opacity, ChannelSelect::G)),
        ),
        ("cutoff", true, &param(MaterialChange::AlphaCutoff(0.2))),
        (
            "metallic of a clipped one",
            false,
            &param(MaterialChange::Metallic(1.0)),
        ),
    ];
    for (name, starts_over, edit) in edits {
        edit(&mut stage.renderer);
        stage.draw_flat(&wall);
        assert_eq!(stage.renderer.is_ao_converging(), starts_over, "{name}");
        stage.draw_until_settled(&wall);
    }
}

/// An interface image the device refuses is left out of the picture and the rest of
/// the interface is drawn. What egui sent of it is kept, so the next change to it
/// brings back the whole image.
#[test]
fn a_refused_interface_image_costs_only_itself() {
    const PANEL: egui::Color32 = egui::Color32::from_rgb(200, 40, 40);
    const ICON: egui::Color32 = egui::Color32::from_rgb(40, 200, 40);
    const PATCH: egui::Color32 = egui::Color32::from_rgb(40, 40, 200);
    let half = |x: f32| egui::Rect::from_min_size(egui::pos2(x, 0.0), egui::vec2(100.0, 100.0));
    let shown = |picture: &Picture, color: egui::Color32| {
        picture.pixels_of([color.r(), color.g(), color.b()])
    };

    let Some(mut stage) = Stage::new(200, 100) else {
        return;
    };
    let mut chrome = EguiRenderer::new().expect("the interface's pipeline");
    let ctx = egui::Context::default();
    let panel = |ui: &mut egui::Ui| {
        ui.painter().rect_filled(half(0.0), 0.0, PANEL);
    };
    let (prepared, _) = stage.draw_interface(&mut chrome, &ctx, panel);
    prepared.expect("there is room for the font atlas");

    // Text the atlas has no glyphs for yet, beside an image of its own: both are
    // refused, and the panel still draws from the atlas as it was.
    let taken = take_image_slots(0);
    let mut icon = ctx.load_texture(
        "icon",
        egui::ColorImage::filled([8, 8], ICON),
        egui::TextureOptions::NEAREST,
    );
    let icon_id = icon.id();
    let panel_and_icon = |ui: &mut egui::Ui| {
        panel(ui);
        let whole = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        ui.painter()
            .image(icon_id, half(100.0), whole, egui::Color32::WHITE);
        ui.label("Wjq");
    };
    let (prepared, picture) = stage.draw_interface(&mut chrome, &ctx, panel_and_icon);
    assert!(prepared.is_err(), "the refusal is handed back");
    assert!(shown(&picture, PANEL) > 9_000);
    assert_eq!(shown(&picture, ICON), 0);

    // With room again, a change to half the image shows the other half too.
    taken.into_iter().for_each(sg::dealloc_image);
    icon.set_partial(
        [0, 0],
        egui::ColorImage::filled([4, 8], PATCH),
        egui::TextureOptions::NEAREST,
    );
    let (prepared, picture) = stage.draw_interface(&mut chrome, &ctx, panel_and_icon);
    prepared.expect("there is room again");
    assert_eq!(shown(&picture, PATCH), 5_000);
    assert_eq!(shown(&picture, ICON), 5_000);
}

#[test]
fn the_gate_requires_a_device_or_leaves_these_tests_out() {
    assert_eq!(
        Drawing::asked_for(Some("require".as_ref())),
        Drawing::Required
    );
    assert_eq!(Drawing::asked_for(Some("skip".as_ref())), Drawing::Skipped);
    assert_eq!(Drawing::asked_for(None), Drawing::IfPossible);
}

#[test]
#[should_panic(expected = "it takes `require` or `skip`")]
fn a_misspelt_answer_about_the_device_is_refused() {
    Drawing::asked_for(Some("required".as_ref()));
}
