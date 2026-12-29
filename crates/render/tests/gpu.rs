//! What only a real device can answer: how much the renderer can hold, and what it
//! costs when the device refuses something.
//!
//! Every frame here is drawn by a windowless [`Gpu`], so nothing appears on screen.
//! `REVIEW_GPU_TESTS` decides what happens on a machine that cannot draw
//! ([`Drawing`]).

#![cfg(feature = "headless")]

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use glam::{Mat4, Vec2, Vec3, Vec4};
use review_model::{
    LocalTransform, MaterialImportDefaults, MaterialMap, ModelData, NodeKind, SceneNode,
    TriangleData, Vertex,
    anim::{AnimContext, DeformPose, NodePath, deform_corner},
    demo_skinned_cube_model,
};
use review_render::{
    ActiveMaterial, AlphaMode, AntiAliasing, AuditOverlay, CameraProjection, ChannelSelect,
    DecodedImage, EguiRenderer, EnvironmentMap, Frame, FramingArea, GhostStyle, Gpu, GpuResult,
    HeatMap, MaterialChange, MaterialEdit, MsaaSamples, OptSceneFrame, OptView, OrbitCamera,
    OverdrawView, ProcessedModelRef, Renderer, RendererConfig, SceneFrame, SceneLook,
    SceneViewport, Selection, SelectionView, ShadingMode, TexBackground, TexImage, TextureSlot,
    TrajectoryOverlay, TrajectoryStyle, UvAuditOverlay, UvFrame, UvShadingMode, UvTexture,
    VertexColorMode,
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
        self.draw(|renderer, frame, look| {
            renderer.render_scene(frame, &SceneFrame::new(model, 1, look))
        })
    }

    /// Draw one frame of whatever `record` puts in it.
    fn draw(
        &mut self,
        record: impl FnOnce(&mut Renderer, &mut Frame<'_>, &SceneLook) -> GpuResult<()>,
    ) -> GpuResult<Picture> {
        let (drawn, picture) = self.draw_anyway(record);
        drawn.map(|()| picture)
    }

    /// [`Self::draw`], with the picture whatever `record` had to say, as the viewer
    /// shows it.
    fn draw_anyway(
        &mut self,
        record: impl FnOnce(&mut Renderer, &mut Frame<'_>, &SceneLook) -> GpuResult<()>,
    ) -> (GpuResult<()>, Picture) {
        let drawn = {
            let mut frame = self
                .gpu
                .begin_frame()
                .expect("the device is there")
                .expect("the backbuffer has a size");
            let drawn = record(&mut self.renderer, &mut frame, &self.look);
            frame.begin_swapchain_pass();
            let _ = frame.finish(false);
            drawn
        };
        (
            drawn,
            Picture(self.gpu.read_back().expect("the frame reads back")),
        )
    }

    /// Draw one frame in `workspace`, with `model` open at `revision`, and return what
    /// the device holds after it.
    fn visit(&mut self, workspace: Workspace<'_>, model: &ModelData, revision: u64) -> Held {
        let viewport = SceneViewport::full(self.gpu.size());
        self.draw(|renderer, frame, look| match workspace {
            Workspace::ThreeD(selection) => {
                let hidden = [1];
                renderer.render_scene(
                    frame,
                    &SceneFrame {
                        selection: SelectionView {
                            selection,
                            ..SelectionView::default()
                        },
                        // A selection comes with a hidden part, whose list of what is
                        // left goes the same way as the selection's.
                        hidden_meshes: if selection.is_active() { &hidden } else { &[] },
                        ..SceneFrame::new(model, revision, look)
                    },
                )
            }
            Workspace::Uv => renderer.render_uv_scene(frame, &uv_frame(model, revision)),
            Workspace::Tex(image) => {
                let image = image.map(|(path, image)| TexImage {
                    path: path.to_owned(),
                    image: Arc::clone(image),
                    channel: 0,
                    min_px: [0.0; 2],
                    size_px: [16.0; 2],
                });
                renderer.render_texture(frame, image, TexBackground::Black, revision)
            }
            Workspace::Opt(view, (processed, processed_revision)) => {
                let camera = OrbitCamera::default();
                renderer.render_opt_scene(
                    frame,
                    &OptSceneFrame {
                        base: SceneFrame::new(model, revision, look),
                        processed: Some(ProcessedModelRef {
                            model: processed,
                            revision: processed_revision,
                        }),
                        viewport,
                        view,
                        source_camera: camera,
                        processed_camera: camera,
                        uv: Some(uv_frame(processed, processed_revision)),
                    },
                )
            }
        })
        .expect("the workspace draws");
        Held::now()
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

/// What a [`Stage::visit`] draws.
#[derive(Clone, Copy)]
enum Workspace<'a> {
    /// The scene, with this selected.
    ThreeD(Selection),
    Uv,
    /// The Tex viewport, showing this file.
    Tex(Option<(&'a Path, &'a Arc<DecodedImage>)>),
    /// The comparison with this processed mesh, at this revision.
    Opt(OptView, (&'a ModelData, u64)),
}

fn uv_frame(model: &ModelData, model_revision: u64) -> UvFrame<'_> {
    UvFrame {
        model,
        model_revision,
        channel: 0,
        shading_mode: UvShadingMode::Shaded,
        anti_aliasing: AntiAliasing::default(),
        background: TexBackground::Black,
        selected_nodes: &[],
        hidden_meshes: &[],
        texture: None,
        pixels_per_point: 1.0,
        audit: None,
    }
}

/// How many buffers and images the device holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Held {
    buffers: u32,
    images: u32,
}

impl Held {
    fn now() -> Self {
        let total = sg::query_stats().total;
        Self {
            buffers: total.buffers.alive,
            images: total.images.alive,
        }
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

/// The same for buffers.
fn take_buffer_slots(left: u32) -> Vec<sg::Buffer> {
    let mut taken = Vec::new();
    while sg::query_stats().total.buffers.free > left {
        taken.push(sg::alloc_buffer());
    }
    taken
}

/// A finished frame, as RGBA8 rows.
#[derive(PartialEq)]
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
    stage.look.debug.shading_mode = ShadingMode::Shaded;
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

/// Only the ambient light of a shaded surface is darkened, so a view without one has no
/// occlusion to work out, and none to go on drawing frames for.
#[test]
fn the_occlusion_is_worked_out_only_for_a_shaded_surface() {
    let Some(mut stage) = Stage::new(64, 64) else {
        return;
    };
    let wall = tiled_wall(2);
    stage.look.gtao.enabled = true;
    stage.renderer.set_model_materials(&wall.materials);
    for (view, shading_mode, hidden, darkens) in [
        ("shaded", ShadingMode::Shaded, &[][..], true),
        ("all of it hidden", ShadingMode::Shaded, &[0], false),
        ("unlit", ShadingMode::Unlit, &[], false),
        ("wireframe", ShadingMode::Wireframe, &[], false),
    ] {
        stage.look.debug.shading_mode = shading_mode;
        // Its first frame starts the average over, so one that is still being worked
        // out cannot have settled.
        stage.look.gtao.radius += 0.1;
        stage
            .draw(|renderer, frame, look| {
                renderer.render_scene(
                    frame,
                    &SceneFrame {
                        hidden_meshes: hidden,
                        ..SceneFrame::new(&wall, 1, look)
                    },
                )
            })
            .expect("the scene draws");
        assert_eq!(stage.renderer.is_ao_converging(), darkens, "{view}");
    }
}

/// A look with every view on that is built from the mesh and drawn in 3D alone.
fn everything_derived() -> SceneLook {
    let mut look = flat_look();
    look.debug.active_material = ActiveMaterial::UvChecker;
    look.debug.show_bounding_box = true;
    look.debug.show_pivot = true;
    look.debug.face_normals = true;
    look.debug.vertex_normals = true;
    look.debug.heat_map = HeatMap::UvStretch { limit: 2.0 };
    look.debug.overdraw = OverdrawView::Layered;
    look
}

/// The UV and Tex viewports hold the mesh and nothing the 3D view derived from it, and
/// neither does the UV view of Opt for the mesh it leaves out.
#[test]
fn what_the_scene_derives_is_freed_where_it_is_not_drawn() {
    let Some(mut stage) = Stage::new(64, 64) else {
        return;
    };
    // Two parts, so that hiding one leaves the other to draw.
    let mut wall = tiled_wall(4);
    wall.nodes.push(wall.nodes[0].clone());
    wall.triangles.node[4..].fill(1);
    let processed = tiled_wall(3);
    let plain = Workspace::ThreeD(Selection::None);
    let dressed = Workspace::ThreeD(Selection::Node(0));
    let tex = Workspace::Tex(None);
    let opt = |view| Workspace::Opt(view, (&processed, 2));
    let overlay = OptView::Overlay {
        ghost: GhostStyle::Xray,
        swap: false,
        tint: [1.0; 3],
    };

    // What Tex holds before anything was ever derived, and the processed mesh.
    let scene = stage.visit(plain, &wall, 1);
    let mut meshes = stage.visit(tex, &wall, 1);
    stage.visit(opt(OptView::Split), &wall, 1);
    meshes.buffers += 2;

    stage.look = everything_derived();
    let shown = stage.visit(dressed, &wall, 1);
    assert!(shown.buffers >= scene.buffers + 8, "{scene:?}, {shown:?}");

    for (name, to) in [
        ("tex", tex),
        ("uv", Workspace::Uv),
        ("opt uv", opt(OptView::Uv)),
    ] {
        assert_eq!(stage.visit(tex, &wall, 1), meshes);
        let alone = stage.visit(to, &wall, 1);
        for (before, from) in [
            ("3d", dressed),
            ("uv", Workspace::Uv),
            ("opt split", opt(OptView::Split)),
            ("opt overlay", opt(overlay)),
        ] {
            stage.visit(from, &wall, 1);
            assert_eq!(stage.visit(to, &wall, 1), alone, "{name} after {before}");
        }
    }
}

/// A model loaded where the last one's mesh is not drawn does not leave that mesh and
/// its textures on the device until the next 3D frame.
#[test]
fn a_model_loaded_outside_3d_lets_the_last_one_go() {
    let Some(mut stage) = Stage::new(64, 64) else {
        return;
    };
    const TEXTURES: u32 = 6;
    let wall = tiled_wall(TEXTURES as usize);
    let processed = tiled_wall(3);
    let mut revision = 1;
    for (name, workspace) in [
        ("tex", Workspace::Tex(None)),
        ("uv", Workspace::Uv),
        ("opt uv", Workspace::Opt(OptView::Uv, (&processed, 1))),
    ] {
        revision += 1;
        bind_swatches(&mut stage.renderer, &wall);
        stage.visit(Workspace::ThreeD(Selection::None), &wall, revision);
        let before = stage.visit(workspace, &wall, revision);
        assert_eq!(stage.visit(workspace, &wall, revision), before, "{name}");

        revision += 1;
        stage.renderer.set_model_materials(&[]);
        let after = Held {
            buffers: before.buffers - 2,
            images: before.images - TEXTURES,
        };
        assert_eq!(stage.visit(workspace, &wall, revision), after, "{name}");
    }
}

/// The Tex viewport's uploads go when another view is drawn, and with the image they
/// were made of, which being looked at does not keep.
#[test]
fn the_tex_viewport_keeps_no_texture_past_its_use() {
    let Some(mut stage) = Stage::new(64, 64) else {
        return;
    };
    let wall = tiled_wall(1);
    let processed = tiled_wall(2);
    for (name, elsewhere) in [
        ("3d", Workspace::ThreeD(Selection::None)),
        ("uv", Workspace::Uv),
        ("opt", Workspace::Opt(OptView::Split, (&processed, 2))),
    ] {
        let image = flat_image([200, 40, 40]);
        let viewed = Workspace::Tex(Some((Path::new("viewed.png"), &image)));
        let before = stage.visit(elsewhere, &wall, 1);
        let without = stage.visit(Workspace::Tex(None), &wall, 1);
        let with = stage.visit(viewed, &wall, 1);
        assert_eq!(with.images, without.images + 1, "{name}");
        assert_eq!(stage.visit(elsewhere, &wall, 1), before, "{name}");

        stage.visit(viewed, &wall, 1);
        assert_eq!(Arc::strong_count(&image), 1);
        drop(image);
        assert_eq!(stage.visit(Workspace::Tex(None), &wall, 1), without);
    }
}

/// A picture the device refuses is missing from the UV and Tex viewports and nothing
/// else is: the frame is drawn, the file is named once however often the view is come
/// back to, and only another decode of it is tried.
#[test]
fn a_refused_picture_costs_only_itself() {
    const RED: [u8; 3] = [200, 40, 40];
    let Some(mut stage) = Stage::new(64, 64) else {
        return;
    };
    let wall = tiled_wall(1);
    let path = Path::new("viewed.png");
    stage.visit(Workspace::ThreeD(Selection::None), &wall, 1);
    let mut draw = |tex: bool, image: &Arc<DecodedImage>| {
        let before = Held::now().images;
        let picture = if tex {
            let shown = Workspace::Tex(Some((path, image)));
            stage.visit(shown, &wall, 1);
            stage.gpu.read_back().map(Picture)
        } else {
            stage.draw(|renderer, frame, _| {
                let uv = UvFrame {
                    shading_mode: UvShadingMode::Wire,
                    texture: Some(UvTexture { path, image }),
                    ..uv_frame(&wall, 1)
                };
                renderer.render_uv_scene(frame, &uv)
            })
        };
        let shown = picture.expect("the view draws").pixels_of(RED) > 0;
        // Leaving the view lets go of the picture.
        let after = stage.visit(Workspace::ThreeD(Selection::None), &wall, 1);
        assert_eq!(after.images, before, "tex: {tex}");
        (shown, stage.renderer.take_refused_textures())
    };
    for tex in [false, true] {
        let image = flat_image(RED);
        // Once with room for it, so that only the picture is new after that.
        assert_eq!(draw(tex, &image), (true, Vec::new()), "tex: {tex}");

        let image = flat_image(RED);
        let taken = take_image_slots(0);
        assert_eq!(draw(tex, &image), (false, vec![path.to_owned()]));
        taken.into_iter().for_each(sg::dealloc_image);
        assert_eq!(draw(tex, &image), (false, Vec::new()), "tex: {tex}");

        assert_eq!(draw(tex, &flat_image(RED)), (true, Vec::new()));
    }
}

/// A mesh the device has no room for fails one frame. The frames after it draw without
/// the mesh rather than building all of it again to fail again.
#[test]
fn a_refused_mesh_is_not_built_again_every_frame() {
    let Some(mut stage) = Stage::new(64, 64) else {
        return;
    };
    let wall = tiled_wall(1);
    let mut draw = |model: &ModelData, revision| {
        stage.draw(|renderer, frame, look| {
            renderer.render_scene(frame, &SceneFrame::new(model, revision, look))
        })
    };
    draw(&ModelData::default(), 1).expect("there is room for an empty scene");

    // Room for the vertices, and then none for the indices.
    let taken = take_buffer_slots(1);
    assert!(draw(&wall, 2).is_err());
    for _ in 0..2 {
        draw(&wall, 2).expect("the refusal is not met again");
    }

    taken.into_iter().for_each(sg::dealloc_buffer);
    let picture = draw(&wall, 3).expect("there is room again");
    assert_ne!(picture.0, draw(&ModelData::default(), 4).expect("draws").0);
}

/// What a frame without its refused view looks like.
#[derive(Clone, Copy)]
enum Without {
    /// The scene the view would have been drawn over.
    Overlay,
    /// No surface at all: the view was to colour it.
    Surface,
    /// Neither, and not judged here.
    Else,
}
use Without::{Else, Overlay, Surface};

/// How much room a case of [`a_refused_view_is_drawn_without`] leaves on the device.
#[derive(Clone, Copy)]
enum Room {
    Buffers(u32),
    Images(u32),
}
use Room::{Buffers, Images};

/// How a case switches its view on.
#[derive(Clone, Copy)]
enum View {
    Look(fn(&mut SceneLook)),
    Scene(for<'a> fn(SceneFrame<'a>) -> SceneFrame<'a>),
    Uv(for<'a> fn(UvFrame<'a>) -> UvFrame<'a>),
    /// The Opt overlay, with one of its meshes a wireframe.
    Ghost,
    /// The Aud split, the UV layout beside the scene.
    Split,
}

impl View {
    const PLAIN: Self = Self::Look(|_| {});

    /// Draw one frame of `model`, open at `revision`.
    fn draw(
        self,
        stage: &mut Stage,
        (model, revision): (&ModelData, u64),
    ) -> (GpuResult<()>, Picture) {
        stage.look = flat_look();
        // Lit, so that there is an environment to see.
        stage.look.debug.shading_mode = ShadingMode::Shaded;
        if let Self::Look(edit) = self {
            edit(&mut stage.look);
        }
        let viewport = SceneViewport::full(stage.gpu.size());
        stage.draw_anyway(|renderer, frame, look| {
            let scene = SceneFrame::new(model, revision, look);
            match self {
                Self::Look(_) => renderer.render_scene(frame, &scene),
                Self::Scene(edit) => renderer.render_scene(frame, &edit(scene)),
                Self::Uv(edit) => renderer.render_uv_scene(frame, &edit(uv_frame(model, revision))),
                Self::Split => {
                    let uv = uv_frame(model, revision);
                    renderer.render_aud_split(frame, &scene, &uv, viewport)
                }
                Self::Ghost => {
                    let camera = renderer.camera;
                    let opt = OptSceneFrame {
                        base: scene,
                        processed: Some(ProcessedModelRef {
                            model,
                            revision: revision + 1,
                        }),
                        viewport,
                        view: OptView::Overlay {
                            ghost: GhostStyle::Wireframe,
                            swap: false,
                            tint: [1.0; 3],
                        },
                        source_camera: camera,
                        processed_camera: camera,
                        uv: None,
                    };
                    renderer.render_opt_scene(frame, &opt)
                }
            }
        })
    }
}

/// One offender of each kind.
const OFFENDERS: AuditOverlay<'_> = AuditOverlay {
    revision: 1,
    fills: [&[0], &[], &[]],
    edges: [&[[0, 1]], &[], &[]],
    corner_dots: [&[2], &[], &[]],
    point_dots: [&[], &[], &[]],
    colors: [[1.0; 4]; 3],
    hidden_alpha: 0.5,
};

/// The path of the bone of [`demo_skinned_cube_model`].
static PATHS: LazyLock<[NodePath; 1]> = LazyLock::new(|| {
    let points = vec![Vec3::ZERO, Vec3::Y];
    [NodePath { node: 1, points }]
});

/// Every view that can be refused, under the name its refusal gives it.
#[rustfmt::skip]
const REFUSED_VIEWS: [(&str, Room, Without, View); 31] = [
    ("wireframe", Buffers(0), Overlay, View::Look(|look| look.debug.wireframe_overlay = true)),
    ("bounding box", Buffers(0), Overlay, View::Look(|look| look.debug.show_bounding_box = true)),
    ("face normals", Buffers(0), Overlay, View::Look(|look| look.debug.face_normals = true)),
    ("vertex normals", Buffers(0), Overlay, View::Look(|look| look.debug.vertex_normals = true)),
    ("UV seams", Buffers(0), Overlay, View::Look(|look| look.debug.uv_seams = true)),
    ("pivot", Buffers(0), Overlay, View::Look(|look| look.debug.show_pivot = true)),
    ("skeleton", Buffers(0), Overlay, View::Look(|look| look.debug.show_skeleton = true)),
    // Its vertices fit and the lanes they move by do not: neither is any use alone.
    ("skeleton", Buffers(1), Overlay, View::Look(|look| look.debug.show_skeleton = true)),
    ("skeleton outline", Buffers(2), Else, View::Look(|look| look.debug.show_skeleton = true)),
    ("skin weights", Buffers(0), Surface, View::Look(|look| look.debug.active_material = ActiveMaterial::SkinWeights)),
    ("heat map", Buffers(0), Surface, View::Look(|look| look.debug.heat_map = HeatMap::UvStretch { limit: 2.0 })),
    ("vertex colors", Buffers(0), Surface, View::Look(|look| {
        look.debug.active_material = ActiveMaterial::VertexColors;
        look.debug.vertex_color_mode = VertexColorMode::Red;
    })),
    ("overdraw", Buffers(0), Else, View::Look(|look| look.debug.overdraw = OverdrawView::Layered)),
    ("uv checker", Images(0), Else, View::Look(|look| look.debug.active_material = ActiveMaterial::UvChecker)),
    ("ibl irradiance", Images(0), Overlay, View::Look(|look| look.environment.map = EnvironmentMap::Hdr02)),
    ("animation curves", Buffers(0), Overlay, View::Scene(|scene| SceneFrame {
        trajectories: Some(TrajectoryOverlay {
            revision: 1,
            paths: &*PATHS,
            shown: &[0],
            style: TrajectoryStyle::default(),
        }),
        ..scene
    })),
    ("collision mesh edges", Buffers(0), Overlay, View::Scene(|scene| SceneFrame { wire_meshes: &[0], ..scene })),
    ("highlighted faces", Buffers(0), Overlay, View::Scene(|scene| SceneFrame { audit: Some(OFFENDERS), ..scene })),
    ("highlighted edges", Buffers(1), Else, View::Scene(|scene| SceneFrame { audit: Some(OFFENDERS), ..scene })),
    ("highlight dots", Buffers(3), Else, View::Scene(|scene| SceneFrame { audit: Some(OFFENDERS), ..scene })),
    ("selection", Buffers(0), Overlay, View::Scene(|scene| SceneFrame {
        selection: SelectionView { selection: Selection::Node(0), ..scene.selection },
        ..scene
    })),
    ("hover", Buffers(0), Overlay, View::Scene(|scene| SceneFrame { hover: Some(0), ..scene })),
    ("visible parts", Buffers(0), Overlay, View::Scene(|scene| SceneFrame { hidden_meshes: &[0], ..scene })),
    ("ghost wireframe", Buffers(0), Else, View::Ghost),
    ("UV points", Buffers(0), Else, View::Uv(|uv| uv)),
    ("UV points", Buffers(0), Else, View::Split),
    ("UV edges", Buffers(1), Else, View::Uv(|uv| uv)),
    ("UV edges", Buffers(1), Else, View::Split),
    ("UV islands", Buffers(2), Else, View::Uv(|uv| uv)),
    ("uv checker quad", Buffers(3), Else, View::Uv(|uv| UvFrame {
        background: TexBackground::Checker { cell_px: 8.0 },
        ..uv
    })),
    ("highlighted UVs", Buffers(3), Else, View::Uv(|uv| UvFrame {
        audit: Some(UvAuditOverlay { revision: 1, fills: OFFENDERS.fills, colors: OFFENDERS.colors }),
        ..uv
    })),
];

/// A view that changes takes the place of what it was rather than standing beside it, so
/// a device it has filled does not refuse it.
#[test]
fn a_view_that_changes_needs_no_room_beside_the_old_one() {
    let Some(mut stage) = Stage::new(64, 64) else {
        return;
    };
    let wall = tiled_wall(1);
    stage.look.debug.show_bounding_box = true;
    stage.draw_flat(&wall);
    take_buffer_slots(0);
    stage.look.debug.bounding_box_color = [1.0; 4];
    stage.draw_flat(&wall);
}

/// A view the device has no room for is left out of the picture and nothing else is:
/// the frame it is refused in is drawn and names it, the frames after that do not ask
/// again, and once there is room it is there when it is next switched on.
#[test]
fn a_refused_view_is_drawn_without() {
    let Some(mut stage) = Stage::new(64, 64) else {
        return;
    };
    // Two parts, and one bone reaching to the next.
    let mut model = demo_skinned_cube_model();
    model.recompute_bounds();
    model.nodes.push(model.nodes[0].clone());
    model.triangles.node[6..].fill(2);
    model.nodes[1].transform = Mat4::IDENTITY;
    model.nodes.push(SceneNode {
        parent: Some(1),
        transform: Mat4::from_translation(Vec3::Y),
        ..model.nodes[1].clone()
    });
    stage.renderer.set_camera_aspect_ratio(1.0);
    stage
        .renderer
        .snap_camera_to_bounds(model.bounds.expect("a cube"));
    let nothing = (&ModelData::default(), 1);
    let model = (&model, 2);
    let (_, bare) = View::PLAIN.draw(&mut stage, nothing);

    for (name, room, without, view) in REFUSED_VIEWS {
        // Another model, so that not even the wireframe is left of the last case.
        let _ = View::PLAIN.draw(&mut stage, nothing);
        let (drawn, plain) = View::PLAIN.draw(&mut stage, model);
        drawn.unwrap_or_else(|error| panic!("before {name}: {error}"));
        let before = Held::now();
        let (buffers, images) = match room {
            Buffers(left) => (take_buffer_slots(left), Vec::new()),
            Images(left) => (Vec::new(), take_image_slots(left)),
        };

        let (drawn, picture) = view.draw(&mut stage, model);
        let refusal = drawn.expect_err(name).to_string();
        assert!(refusal.contains(&format!("'{name}'")), "{name}: {refusal}");
        let expected = match without {
            Overlay => &plain,
            Surface => &bare,
            Else => &picture,
        };
        assert!(picture == *expected, "{name}");
        let (drawn, next) = view.draw(&mut stage, model);
        assert!(drawn.is_ok(), "{name} is asked for again: {drawn:?}");
        assert!(next == picture, "{name}");

        buffers.into_iter().for_each(sg::dealloc_buffer);
        images.into_iter().for_each(sg::dealloc_image);
        View::PLAIN.draw(&mut stage, model).0.expect(name);
        assert_eq!(Held::now(), before, "{name}");
        let (drawn, picture) = view.draw(&mut stage, model);
        assert!(drawn.is_ok(), "{name}: {drawn:?}");
        assert!(picture != next, "{name} is still missing");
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

/// The floor grid is there however far the camera has gone, in both projections and at
/// every anti-aliasing level, and seen edge-on it still shows as an axis.
#[test]
fn the_floor_grid_has_no_end() {
    const SIZE: usize = 256;
    let Some(mut stage) = Stage::new(SIZE as u32, SIZE as u32) else {
        return;
    };
    let model = ModelData::default();
    let mut draw = |projection, target, pitch: f32, samples, grid| {
        stage.look.projection = projection;
        stage.look.anti_aliasing.msaa = samples;
        stage.look.debug.show_grid = grid;
        stage.renderer.camera = OrbitCamera {
            yaw: 0.6,
            pitch,
            target,
            distance: 4.0,
            aspect_ratio: 1.0,
            ..OrbitCamera::default()
        };
        stage
            .draw(|renderer, frame, look| {
                renderer.render_scene(frame, &SceneFrame::new(&model, 1, look))
            })
            .expect("the grid draws")
    };
    // How many tiles of 32 pixels a side have something of the grid in them.
    let ruled = |with: &Picture, without: &Picture| {
        let mut tiles = std::collections::HashSet::new();
        let pixels = with
            .0
            .as_chunks::<4>()
            .0
            .iter()
            .zip(without.0.as_chunks::<4>().0);
        for (index, (with, without)) in pixels.enumerate() {
            if with != without {
                tiles.insert((index % SIZE / 32, index / SIZE / 32));
            }
        }
        tiles.len()
    };
    for projection in [
        CameraProjection::Perspective,
        CameraProjection::Orthographic,
    ] {
        for target in [Vec3::ZERO, Vec3::new(300.0, 0.0, -170.0)] {
            let empty = draw(projection, target, -0.7, MsaaSamples::X4, false);
            let smooth = draw(projection, target, -0.7, MsaaSamples::X4, true);
            // Nearly all 64: one can fall between two lines.
            assert!(ruled(&smooth, &empty) >= 60, "{projection:?} at {target}");
            let plain = draw(projection, target, -0.7, MsaaSamples::Off, true);
            assert!(plain == smooth, "{projection:?} at {target}");
        }
        let empty = draw(projection, Vec3::ZERO, 0.0, MsaaSamples::X4, false);
        let edge_on = draw(projection, Vec3::ZERO, 0.0, MsaaSamples::X4, true);
        assert!(ruled(&edge_on, &empty) >= 8, "{projection:?} edge-on");
    }
}

/// A model in a pose is drawn as one whose corners were moved there: its surface, the
/// lines and fills that follow it, and the views that look its vertices up. Half the
/// corners follow the bone and half the part itself, so a vertex that took another's
/// lane would show.
#[test]
fn a_pose_moves_every_view_as_it_moves_the_corners() {
    const SIZE: usize = 256;
    let Some(mut stage) = Stage::new(SIZE as u32, SIZE as u32) else {
        return;
    };
    let mut model = demo_skinned_cube_model();
    let skin = model.skin.as_mut().expect("a skinned cube");
    for weight in skin.weights.iter_mut().step_by(2) {
        *weight = 0.0;
    }
    model.recompute_bounds();
    let turn = |angle, offset| Mat4::from_translation(offset) * Mat4::from_rotation_y(angle);
    let part = turn(-0.1, Vec3::new(0.05, 0.0, 0.0));
    let bone = turn(0.4, Vec3::new(-0.1, 0.1, 0.0));
    let pose = DeformPose {
        palette: vec![part, Mat4::from_translation(Vec3::ONE), bone],
        shape_weights: Vec::new(),
    };
    let context = AnimContext::new(&model);
    let mut moved = ModelData {
        skin: None,
        ..model.clone()
    };
    for (corner, vertex) in moved.vertices.iter_mut().enumerate() {
        (vertex.position, vertex.normal) = deform_corner(&model, &context, &pose, corner);
    }
    stage.renderer.set_camera_aspect_ratio(1.0);
    stage.renderer.camera.yaw = 0.6;
    stage
        .renderer
        .snap_camera_to_bounds(model.bounds.expect("a cube"));

    type Look = (&'static str, fn(&mut SceneLook));
    let looks: [Look; 7] = [
        ("shaded", |look| {
            look.debug.shading_mode = ShadingMode::Shaded
        }),
        ("occluded", |look| {
            look.debug.shading_mode = ShadingMode::Shaded;
            look.gtao.enabled = true;
        }),
        ("wireframe", |look| look.debug.wireframe_overlay = true),
        ("vertex normals", |look| look.debug.vertex_normals = true),
        ("vertex colors", |look| {
            look.debug.active_material = ActiveMaterial::VertexColors;
            look.debug.vertex_color_mode = VertexColorMode::Red;
        }),
        ("overdraw", |look| {
            look.debug.overdraw = OverdrawView::Layered;
        }),
        ("quad overdraw", |look| {
            look.debug.overdraw = OverdrawView::Quad;
        }),
    ];
    for (name, edit) in looks {
        stage.look = flat_look();
        edit(&mut stage.look);
        let mut draw = |model: &ModelData, revision, pose| {
            // Selected as well, for the highlight over it.
            stage
                .draw(|renderer, frame, look| {
                    let scene = SceneFrame {
                        pose,
                        pose_revision: 1,
                        selection: SelectionView {
                            selection: Selection::Node(0),
                            ..SelectionView::default()
                        },
                        ..SceneFrame::new(model, revision, look)
                    };
                    renderer.render_scene(frame, &scene)
                })
                .unwrap_or_else(|error| panic!("{name}: {error}"))
        };
        let expected = draw(&moved, 1, None);
        let posed = draw(&model, 2, Some(&pose));
        let at_rest = draw(&model, 2, None);
        // Pixels that differ by more than rounding does.
        let apart = |a: &Picture, b: &Picture| {
            let pairs = a.0.as_chunks::<4>().0.iter().zip(b.0.as_chunks::<4>().0);
            pairs
                .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 3))
                .count()
        };
        let wrong = apart(&posed, &expected);
        assert!(wrong < SIZE * SIZE / 1000, "{name}: {wrong} pixels are off");
        let moved = apart(&posed, &at_rest);
        assert!(moved > SIZE * SIZE / 100, "{name}: only {moved} moved");
    }
}

/// A flat square of `side` by `side` cells facing the camera, laid out over the whole UV
/// square. Two triangles to a cell, a column of cells after another.
fn fine_sheet(side: u32) -> ModelData {
    let across = 0..=side;
    let mut model = ModelData {
        vertices: across
            .clone()
            .flat_map(|x| across.clone().map(move |y| Vec2::new(x as f32, y as f32)))
            .map(|corner| {
                let uv = corner / side as f32;
                Vertex {
                    position: uv.extend(0.0),
                    normal: Vec3::Z,
                    uv,
                    tangent: Vec4::new(1.0, 0.0, 0.0, 1.0),
                    vertex_color: Vec4::ONE,
                }
            })
            .collect(),
        indices: (0..side)
            .flat_map(|x| (0..side).map(move |y| x * (side + 1) + y))
            .flat_map(|low| {
                let next = low + side + 1;
                [low, next, next + 1, low, next + 1, low + 1]
            })
            .collect(),
        ..ModelData::default()
    };
    model.recompute_bounds();
    model
}

/// On a mesh whose edges are a fraction of a pixel long, the wireframe leaves most of
/// them out and still has no holes, and the UV layout still shows what it highlights.
#[test]
fn a_mesh_finer_than_a_pixel_shows_its_wireframe_and_its_highlight() {
    const SIZE: usize = 128;
    const CELLS: u32 = 512;
    let Some(mut stage) = Stage::new(SIZE as u32, SIZE as u32) else {
        return;
    };
    let sheet = fine_sheet(CELLS);

    stage.look.debug.shading_mode = ShadingMode::Wireframe;
    let wireframe = stage.draw_flat(&sheet);
    let (rows, _) = wireframe.0.as_chunks::<{ SIZE * 4 }>();
    let middle: Vec<&[u8; 4]> = rows[SIZE / 4..SIZE * 3 / 4]
        .iter()
        .flat_map(|row| &row.as_chunks::<4>().0[SIZE / 4..SIZE * 3 / 4])
        .collect();
    let background = &rows[0].as_chunks::<4>().0[0];
    assert_ne!(middle[0], background, "the sheet is drawn");
    for pixel in &middle {
        let off = pixel.iter().zip(middle[0]).map(|(a, b)| a.abs_diff(*b));
        assert!(off.max() <= Some(2), "a hole: {pixel:?} in {:?}", middle[0]);
    }

    let mut layout = |audit| {
        stage
            .draw(|renderer, frame, _| {
                let uv = UvFrame {
                    shading_mode: UvShadingMode::Wire,
                    audit,
                    ..uv_frame(&sheet, 1)
                };
                renderer.render_uv_scene(frame, &uv)
            })
            .expect("the layout draws")
    };
    // The left half, whose columns come first.
    let half: Vec<u32> = (0..CELLS * CELLS).collect();
    let highlighted = layout(Some(UvAuditOverlay {
        revision: 1,
        fills: [&half, &[], &[]],
        colors: [[1.0, 0.0, 0.0, 1.0]; 3],
    }));
    let plain = layout(None);
    // The edges are blue, so red is the highlight showing through them.
    let count = |picture: &Picture, channel: usize| {
        let (pixels, _) = picture.0.as_chunks::<4>();
        pixels.iter().filter(|pixel| pixel[channel] > 150).count()
    };
    let covered = count(&plain, 2);
    let red = count(&highlighted, 0);
    assert!(covered > SIZE * SIZE / 4, "the edges are drawn: {covered}");
    assert!(red * 10 > covered * 4, "{red} of {covered} show it");
}
