//! The GPU plumbing: sokol_gfx, plus the one per-OS device/swapchain leaf it runs
//! on ([`backend`]).
//!
//! This module is the **sole** home for the drawing API in the renderer, and — in
//! its `backend/` leaf — for the platform GPU `unsafe` that is invariant 9's
//! sanctioned exception. Everything here is GPU plumbing; no model geometry, camera
//! math or material logic lives near it.
//!
//! It is also the sole home for the backend's *types*. Nothing outside `rhi` names an
//! `sg::` type, a pixel format enum or a window handle: every resource is created
//! through a wrapper, every format is a [`Format`], and every failure is a
//! [`GpuError`]. That is what makes the renderer's shape independent of what is
//! underneath it — see `docs/ARCHITECTURE.md`, Platform decisions: `rhi` owns the
//! backend.
//!
//! ## The frame
//!
//! sokol_gfx is a process singleton with no thread affinity: [`Gpu::start`] creates
//! the device and calls `sg_setup` on a bring-up thread while the window is being
//! created (D8), and the join is the synchronisation. Everything after runs on the
//! main thread.
//!
//! A frame is **exactly one swapchain pass**, because the Metal backend presents
//! inside `sg_end_pass` and a second one would double-present:
//!
//! ```ignore
//! let Some(mut frame) = gpu.begin_frame()? else { return };  // None: nothing to draw into
//! renderer.render_scene(&mut frame, &scene_frame)?;         // offscreen passes
//! egui.prepare(&ctx, output)?;                              // outside any pass
//! frame.begin_swapchain_pass();                             // the pass owns the clear
//! egui.paint(ppp);
//! frame.finish(vsync)                                       // end_pass, commit, present
//! ```

pub(crate) mod backend;
#[cfg(feature = "bake")]
pub(crate) mod bake;
mod bindings;
mod buffer;
mod error;
mod format;
pub(crate) mod gpu_profiler;
mod job;
mod make;
mod pipeline;
mod present;
mod sampler;
pub(crate) mod shader;
mod sokol_log;
mod target;
mod texture;

pub(crate) use bindings::Bindings;
pub(crate) use buffer::{IndexBuffer, StorageBuffer, TransientBuffer, VertexBuffer};
pub(crate) use error::ResourceKind;
pub use error::{GpuError, GpuResult};
pub use format::Format;
pub(crate) use format::{SCENE_COLOR_FORMAT, SCENE_DEPTH_FORMAT};
pub(crate) use gpu_profiler::Zone;
pub(crate) use pipeline::{
    Blend, Cull, DEPTH_MIP_COLORS, Depth, DepthBias, GBUFFER_COLORS, OCCLUSION_COLORS, Pipeline,
    PipelineDesc, Topology, VertexFormat,
};
pub use present::PresentStatus;
pub(crate) use sampler::{Filter, Sampler, Wrap};
pub(crate) use target::{ColorTarget, DepthTarget};
pub(crate) use texture::{MAX_MIP_LEVELS, Texture};

// `SwapchainJob` is declared below rather than in a module of its own: it is half of
// `Frame`'s contract, and the two are read together.

pub(crate) use job::SwapchainJob;
use sokol_log::log_sokol;

use std::ffi::{CStr, c_char, c_void};

use bytemuck::Pod;
use sokol::gfx as sg;
use winit::window::Window;

/// The GPU bring-up running on its own thread.
///
/// Device creation is the single longest item on the launch path and needs no window
/// (D8), so it starts from the first line of `main` and the window is created
/// alongside it. [`Self::attach`] joins the thread and puts a swapchain on the
/// finished window.
pub struct GpuBringUp(std::thread::JoinHandle<GpuResult<SokolDevice>>);

impl GpuBringUp {
    /// Join the bring-up and create the swapchain on `window`, yielding the [`Gpu`]
    /// every later frame draws through.
    ///
    /// A panic on the bring-up thread surfaces as a [`GpuError::Backend`] rather than
    /// being re-raised here: it is a startup failure the shell reports in a dialog,
    /// not something to abort a process that has a window up.
    pub fn attach(self, window: &Window, width: u32, height: u32) -> GpuResult<Gpu> {
        let device = self
            .0
            .join()
            .map_err(|_| GpuError::Backend("the GPU bring-up thread panicked".into()))??;
        let swapchain = backend::Swapchain::new(&device, window, width, height)?;
        Ok(Gpu {
            device,
            swapchain,
            profiler: None,
            jobs: Vec::new(),
        })
    }
}

/// How many times over every [`Gpu`] takes sokol's default resource pools (128
/// buffers and images, 256 views, 64 samplers and pipelines, 32 shaders).
///
/// The pools are fixed at setup, and sokol refuses a resource past the end of one:
/// a texture then draws as its neutral stand-in, and a render target leaves the
/// viewport blank. Two things outgrow the defaults. A model takes an image for
/// every texture it names and the Textures tab another for each thumbnail, on top
/// of the thirty or so the render targets and lighting maps hold and one per icon
/// on screen, so a few dozen textures reach the end. And `review-preview`'s host
/// keeps a renderer per open preview plus one for thumbnails, each with twenty-odd
/// pipelines that own their shaders.
///
/// One figure for the window and for [`Gpu::headless`], so what a headless run
/// can hold the viewer can too. A slot is bookkeeping, not GPU memory: over the
/// defaults, these cost 1.3 MB and 0.2 ms of the bring-up thread's time.
const POOL_SCALE: i32 = 8;

/// The backend device with sokol_gfx set up on it: the pair whose teardown order is
/// load-bearing.
///
/// sokol keeps the device as raw pointers it took no reference on (each backend's
/// `fill_environment` says how), so it has to be shut down *before* the device those
/// pointers name is released. This type makes that structural rather than a
/// convention: its `Drop` runs `sg_shutdown`, and Rust runs a value's `Drop` before it
/// drops the value's fields. The device is wrapped the moment it exists, before
/// `sg_setup`, so every path that lets go of it — a failed [`GpuBringUp::attach`] or
/// [`Gpu::headless`], a bring-up that errors after setting sokol up — shuts sokol down
/// first.
pub(crate) struct SokolDevice {
    device: backend::Device,
}

impl std::ops::Deref for SokolDevice {
    type Target = backend::Device;

    fn deref(&self) -> &backend::Device {
        &self.device
    }
}

impl Drop for SokolDevice {
    fn drop(&mut self) {
        if sg::isvalid() {
            sg::shutdown();
        }
    }
}

/// The process's GPU: the device sokol_gfx runs on and the window's swapchain.
///
/// One of these exists for the life of the process. Dropping it shuts sokol_gfx down
/// (its [`SokolDevice`], the first field, goes first), so it must be the **last**
/// GPU-holding field of `App` to be dropped — every wrapper's own `Drop` guards on
/// `sg::isvalid()` for the same reason.
pub struct Gpu {
    device: SokolDevice,
    swapchain: backend::Swapchain,
    /// The `--tracy` GPU profiler (D18). Built on the first frame of an armed run
    /// and `None` on every normal one, where nothing profiling-related exists at
    /// all: no queries, no extra GPU calls, no per-frame branch beyond this
    /// `Option`.
    profiler: Option<gpu_profiler::GpuProfiler>,
    /// This frame's deferred draws, waiting for the swapchain pass to open (see
    /// [`SwapchainJob`]). Held here rather than in [`Frame`] so the allocation
    /// survives the frame that grew it and a steady-state frame allocates nothing.
    jobs: Vec<SwapchainJob>,
}

impl Gpu {
    /// Start bringing the GPU up on a worker thread, right now.
    ///
    /// The device and `sg_setup` need no window, and together they are the longest
    /// single item on the launch path, so they run alongside window creation instead
    /// of after it (D8). sokol_gfx has no thread affinity — it is set up here and
    /// used from the main thread after [`GpuBringUp::attach`] joins.
    pub fn start() -> GpuBringUp {
        GpuBringUp(
            std::thread::Builder::new()
                .name("gpu-bring-up".into())
                .spawn(Self::bring_up)
                .expect("the GPU bring-up thread must start"),
        )
    }

    /// A GPU with no window: the same device and sokol setup, drawing every frame
    /// into a `width`×`height` offscreen backbuffer that [`Self::read_back`]
    /// returns. What the headless `review-snapshot` tool renders through, so its
    /// images are the viewer's own frames rather than a second renderer's idea of
    /// them. Synchronous — there is no window creation to overlap with.
    #[cfg(feature = "headless")]
    pub fn headless(width: u32, height: u32) -> GpuResult<Gpu> {
        let device = Self::bring_up()?;
        let swapchain = backend::Swapchain::offscreen(&device, width, height)?;
        Ok(Gpu {
            device,
            swapchain,
            profiler: None,
            jobs: Vec::new(),
        })
    }

    /// The last finished frame of a [`Self::headless`] GPU, as tight `RGBA8` rows,
    /// top row first. Call after [`Frame::finish`]: that is what submits the frame.
    #[cfg(feature = "headless")]
    pub fn read_back(&mut self) -> GpuResult<Vec<u8>> {
        self.swapchain.read_back()
    }

    /// The device, and sokol_gfx set up on it. Runs on the bring-up thread.
    fn bring_up() -> GpuResult<SokolDevice> {
        // Owned by the guard before sokol ever sees it: an early return below drops
        // the guard, which shuts sokol down (if it came up) before the device goes.
        let device = SokolDevice {
            device: backend::Device::create()?,
        };

        let mut desc = sg::Desc::new();
        desc.buffer_pool_size = 128 * POOL_SCALE;
        desc.image_pool_size = 128 * POOL_SCALE;
        desc.sampler_pool_size = 64 * POOL_SCALE;
        desc.shader_pool_size = 32 * POOL_SCALE;
        desc.pipeline_pool_size = 64 * POOL_SCALE;
        desc.view_pool_size = 256 * POOL_SCALE;
        desc.environment.defaults = sg::EnvironmentDefaults {
            color_format: backend::SWAPCHAIN_FORMAT,
            depth_format: sg::PixelFormat::None,
            sample_count: 1,
        };
        device.fill_environment(&mut desc.environment);
        // Validation failures are otherwise completely silent — sokol reports the
        // *reason* a resource came back invalid only through this channel, and a
        // windowed release build has no console for the default logger to print to.
        desc.logger = sg::Logger {
            func: Some(log_sokol),
            user_data: std::ptr::null_mut(),
        };
        sg::setup(&desc);
        if !sg::isvalid() {
            return Err(GpuError::Resource {
                kind: ResourceKind::Device,
                label: "sokol_gfx".into(),
                detail: "sg_setup did not come up on the graphics device".into(),
            });
        }
        // Per-frame draw/pipeline/bindings counts, plotted alongside the GPU zones on
        // a `--tracy` run. Off otherwise: sokol tallies them on every call.
        if gpu_profiler::should_enable() {
            sg::enable_stats();
        }
        Ok(device)
    }

    /// The current backbuffer size in physical pixels.
    pub fn size(&self) -> (u32, u32) {
        self.swapchain.size()
    }

    /// Resize the swapchain. Infallible: a zero size (a minimized window) is
    /// remembered and the frame skipped, and a backend resize that fails leaves the
    /// old buffers for the next frame — neither is anything `input.rs` could act on.
    pub fn resize(&mut self, width: u32, height: u32) {
        if (width, height) != self.swapchain.size() {
            self.swapchain.resize(width, height);
        }
    }

    /// Forward a `ScaleFactorChanged` to the backend. A no-op on Windows, where the
    /// swapchain's buffers *are* the window's pixels; on macOS it sets the layer's
    /// `contentsScale`, without which a window dragged between displays of different
    /// backing scale goes soft.
    pub fn set_scale_factor(&mut self, scale: f64) {
        self.swapchain.set_scale_factor(scale);
    }

    /// The MSAA sample counts the adapter supports for **both** scene formats — the
    /// subset of `[1, 2, 4, 8, 16]` the scene can actually render at (invariant 4:
    /// capability-gate, never crash). `1` is always included; the UI drops the rest
    /// from the Anti-Aliasing menu.
    pub fn supported_msaa_counts(&self) -> Vec<u32> {
        self.device
            .supported_sample_counts(SCENE_COLOR_FORMAT, SCENE_DEPTH_FORMAT)
    }

    /// Whether the overdraw views can run: they count layers by additive blending
    /// into a single-channel half-float target (invariant 4).
    pub fn supports_overdraw(&self) -> bool {
        Format::R16F.renders_blended()
    }

    /// The graphics API sokol_gfx is drawing through, by its own name — the About
    /// box's renderer line. Stable English, like every other `label()` here: it
    /// names an API, not something a catalog could translate.
    pub fn backend_name(&self) -> &'static str {
        match sg::query_backend() {
            sg::Backend::D3d11 => "Direct3D 11",
            sg::Backend::MetalMacos | sg::Backend::MetalIos | sg::Backend::MetalSimulator => {
                "Metal"
            }
            sg::Backend::Glcore => "OpenGL",
            sg::Backend::Gles3 => "OpenGL ES 3",
            sg::Backend::Wgpu => "WebGPU",
            sg::Backend::Vulkan => "Vulkan",
            sg::Backend::Dummy => "none",
        }
    }

    /// The graphics adapter's own name (`NVIDIA GeForce RTX 4070`, `Apple M2`), for
    /// the log's opening lines. Empty when the driver will not say.
    pub fn adapter_name(&self) -> String {
        self.device.adapter_name()
    }

    /// The largest 2D texture this device can create, for `egui-winit`'s texture-size
    /// cap — a real query now rather than the hardcoded 16384 the D3D11 path assumed.
    pub fn max_texture_size(&self) -> usize {
        sg::query_limits().max_image_size_2d.max(0) as usize
    }

    /// Begin a frame: acquire the backbuffer and hand back the [`Frame`] every pass
    /// this frame is recorded through.
    ///
    /// `None` means there is nothing to draw into this time — a zero-sized (minimized)
    /// window, or a drawable that was not ready — and the caller skips the frame rather
    /// than drawing into nothing. An error means there will be no more of them:
    /// [`GpuError::DeviceLost`], or a windowless backbuffer that could not be made.
    pub fn begin_frame(&mut self) -> GpuResult<Option<Frame<'_>>> {
        let (width, height) = self.swapchain.size();
        if width == 0 || height == 0 {
            return Ok(None);
        }
        let mut swapchain = sg::Swapchain::new();
        swapchain.width = width as i32;
        swapchain.height = height as i32;
        swapchain.sample_count = 1;
        swapchain.color_format = backend::SWAPCHAIN_FORMAT;
        // The scene renders offscreen, so the swapchain pass needs no depth buffer.
        swapchain.depth_format = sg::PixelFormat::None;
        if !self.swapchain.acquire(&mut swapchain)? {
            return Ok(None);
        }
        // A frame that queued jobs and then never opened its pass (an error
        // propagated out past `finish`) must not leave them for the next one.
        self.jobs.clear();
        self.arm_profiler();
        if let Some(profiler) = self.profiler.as_mut() {
            profiler.begin_frame();
        }
        Ok(Some(Frame {
            gpu: self,
            swapchain,
            clear: [0.0, 0.0, 0.0, 1.0],
            pass_open: false,
            finished: false,
        }))
    }
}

impl Gpu {
    /// Build the GPU profiler on the first frame of a `--tracy` run.
    ///
    /// Not at bring-up: the Tracy client connects asynchronously, so a run armed
    /// with `--tracy` may have no server attached for the first few frames, and
    /// [`gpu_profiler::should_enable`] would say no. Trying each frame until it says
    /// yes costs one `Option` test per frame on a normal run. A construction failure
    /// (an exotic driver refusing `CreateQuery`) is logged once and leaves the
    /// profiler `None` — a run without GPU zones, not a dead viewport.
    fn arm_profiler(&mut self) {
        if self.profiler.is_some() || !gpu_profiler::should_enable() {
            return;
        }
        match gpu_profiler::GpuProfiler::new(&self.device) {
            Ok(profiler) => {
                self.profiler = Some(profiler);
                log::info!("GPU profiling armed");
            }
            Err(error) => {
                // Disarm, so this is attempted once rather than every frame.
                gpu_profiler::disable_tracy_gpu();
                log::warn!("GPU profiling unavailable: {error}");
            }
        }
    }
}

impl std::fmt::Debug for Gpu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (width, height) = self.swapchain.size();
        f.debug_struct("Gpu")
            .field("backend", &sg::query_backend())
            .field("size", &(width, height))
            .finish()
    }
}

/// One frame in flight: the acquired backbuffer, the clear it opens with, and the
/// single swapchain pass everything on-screen is drawn into.
///
/// It borrows the [`Gpu`] for its whole life, which is what makes "one frame at a
/// time" a compile-time fact rather than a convention.
pub struct Frame<'gpu> {
    gpu: &'gpu mut Gpu,
    swapchain: sg::Swapchain,
    clear: [f32; 4],
    pass_open: bool,
    finished: bool,
}

impl Frame<'_> {
    /// The backbuffer size in physical pixels.
    pub fn size(&self) -> (u32, u32) {
        (
            self.swapchain.width.max(0) as u32,
            self.swapchain.height.max(0) as u32,
        )
    }

    /// Set the colour the swapchain pass clears to (linear 0..1, gamma-space since
    /// the backbuffer is plain UNORM). Black unless something asks otherwise — the
    /// Tex viewport's solid backgrounds are exactly this and need no draw of their
    /// own. Must be called before [`Self::begin_swapchain_pass`].
    pub(crate) fn set_clear(&mut self, rgb: [f32; 3]) {
        self.clear = [rgb[0], rgb[1], rgb[2], 1.0];
    }

    /// The largest supported MSAA level at or below `requested`, from the subset the
    /// adapter reports for **both** scene formats (invariant 4: capability-gate,
    /// never crash). A persisted AA setting restored on a weaker adapter degrades
    /// instead of failing target creation every frame.
    ///
    /// It lives on the frame because the query needs the device, which only the
    /// [`Gpu`] holds — and the scene renderer is handed a frame, not a device.
    pub(crate) fn clamp_msaa(&self, requested: u32) -> u32 {
        let supported = self.gpu.supported_msaa_counts();
        supported
            .iter()
            .copied()
            .filter(|&count| count <= requested.max(1))
            .max()
            .unwrap_or(1)
    }

    /// Record a GPU zone's begin timestamp at this point in the command stream.
    pub(crate) fn zone_begin(&mut self, zone: gpu_profiler::Zone) {
        if let Some(profiler) = self.gpu.profiler.as_mut() {
            profiler.zone_begin(zone);
        }
    }

    /// Record a GPU zone's end timestamp.
    pub(crate) fn zone_end(&mut self, zone: gpu_profiler::Zone) {
        if let Some(profiler) = self.gpu.profiler.as_mut() {
            profiler.zone_end(zone);
        }
    }

    /// Queue a draw for the swapchain pass. See [`SwapchainJob`].
    pub(crate) fn queue(&mut self, job: SwapchainJob) {
        debug_assert!(
            !self.pass_open,
            "a job queued after the pass opened would never be replayed"
        );
        self.gpu.jobs.push(job);
    }

    /// Open an offscreen pass over `colors` (+ `depth`), clearing the colour
    /// attachments to `clear` and depth to 0 — Reversed-Z's "infinitely far", which
    /// is what `GreaterEqual` tests against.
    ///
    /// Offscreen passes run *before* [`Self::begin_swapchain_pass`], which is why
    /// they are issued immediately while the composite that reads them is deferred
    /// as a [`SwapchainJob`]: there is exactly one swapchain pass per frame and the
    /// chrome has to be inside it too.
    pub(crate) fn begin_offscreen_pass(
        &mut self,
        colors: &[&ColorTarget],
        depth: Option<&DepthTarget>,
        clear: [f32; 4],
        label: &'static CStr,
    ) {
        debug_assert!(!self.pass_open, "a pass is already open");
        debug_assert!(!colors.is_empty(), "a pass needs at least one attachment");
        let mut pass = sg::Pass::new();
        for (slot, target) in colors.iter().enumerate() {
            pass.attachments.colors[slot] = target.attachment();
            pass.action.colors[slot] = sg::ColorAttachmentAction {
                load_action: sg::LoadAction::Clear,
                store_action: sg::StoreAction::Store,
                clear_value: sg::Color {
                    r: clear[0],
                    g: clear[1],
                    b: clear[2],
                    a: clear[3],
                },
            };
        }
        for (slot, target) in colors.iter().enumerate() {
            // Present only at 2×+; sokol resolves into it at `end_pass`, which is why
            // nothing here has to remember to.
            if let Some(resolve) = target.resolve() {
                pass.attachments.resolves[slot] = resolve;
            }
        }
        if let Some(depth) = depth {
            pass.attachments.depth_stencil = depth.attachment();
            pass.action.depth = sg::DepthAttachmentAction {
                load_action: sg::LoadAction::Clear,
                store_action: sg::StoreAction::Dontcare,
                clear_value: 0.0,
            };
        }
        pass.label = label.as_ptr();
        sg::begin_pass(&pass);
        self.pass_open = true;
    }

    /// Open a **single-sample** pass that keeps drawing onto what an earlier pass
    /// left in `colors`: their resolved images at 2×+ (the MSAA pass resolved into
    /// them at its `end_pass`), the targets themselves at 1×, loaded rather than
    /// cleared. `depth` must be single-sample too; it is cleared to the Reversed-Z
    /// far value and not stored, so the pass fills it with whatever it needs to test
    /// against.
    ///
    /// This is the line overlays' pass: they antialias their own edges, so they gain
    /// nothing from MSAA but its cost.
    pub(crate) fn begin_resolved_pass(
        &mut self,
        colors: &[&ColorTarget],
        depth: &DepthTarget,
        label: &'static CStr,
    ) {
        debug_assert!(!self.pass_open, "a pass is already open");
        debug_assert!(!colors.is_empty(), "a pass needs at least one attachment");
        let mut pass = sg::Pass::new();
        for (slot, target) in colors.iter().enumerate() {
            pass.attachments.colors[slot] = target.resolved_attachment();
            pass.action.colors[slot] = sg::ColorAttachmentAction {
                load_action: sg::LoadAction::Load,
                store_action: sg::StoreAction::Store,
                clear_value: sg::Color::new(),
            };
        }
        pass.attachments.depth_stencil = depth.attachment();
        pass.action.depth = sg::DepthAttachmentAction {
            load_action: sg::LoadAction::Clear,
            store_action: sg::StoreAction::Dontcare,
            clear_value: 0.0,
        };
        pass.label = label.as_ptr();
        sg::begin_pass(&pass);
        self.pass_open = true;
    }

    /// Close the open offscreen pass. The swapchain pass is closed by
    /// [`Self::finish`] instead, which also commits and presents.
    pub(crate) fn end_pass(&mut self) {
        debug_assert!(self.pass_open, "no pass is open");
        sg::end_pass();
        self.pass_open = false;
    }

    /// Open the one swapchain pass, clearing the backbuffer, and replay whatever the
    /// renderer queued into it.
    ///
    /// Everything drawn on-screen goes between this and [`Self::finish`]. There is
    /// exactly one per frame: Metal presents inside `sg_end_pass`, so a second pass
    /// would double-present. The startup black frame is this pass with nothing drawn
    /// into it — the same code path, not a special case.
    pub fn begin_swapchain_pass(&mut self) {
        debug_assert!(!self.pass_open, "the swapchain pass is already open");
        let mut pass = sg::Pass::new();
        // A windowless Metal frame draws into an image rather than a drawable (see
        // the backend's `pass_attachment`); every pipeline aimed at the swapchain
        // matches it, so nothing downstream can tell the two apart.
        match self.gpu.swapchain.pass_attachment() {
            Some(view) => pass.attachments.colors[0] = view,
            None => pass.swapchain = self.swapchain,
        }
        pass.action.colors[0] = sg::ColorAttachmentAction {
            load_action: sg::LoadAction::Clear,
            store_action: sg::StoreAction::Store,
            clear_value: sg::Color {
                r: self.clear[0],
                g: self.clear[1],
                b: self.clear[2],
                a: self.clear[3],
            },
        };
        pass.label = c"swapchain".as_ptr();
        sg::begin_pass(&pass);
        self.pass_open = true;
        let target = (
            self.swapchain.width.max(0) as u32,
            self.swapchain.height.max(0) as u32,
        );
        // The composite is a deferred job, so this replay *is* the composite pass —
        // there is nowhere earlier to bracket it. In the Tex viewport the same
        // bracket covers that viewport's two fullscreen draws instead, which is the
        // honest reading of "what this frame put on the backbuffer".
        self.zone_begin(gpu_profiler::Zone::Composite);
        for job in &self.gpu.jobs {
            job.replay(target);
        }
        self.zone_end(gpu_profiler::Zone::Composite);
        self.gpu.jobs.clear();
    }

    /// Make `pipeline` current for the following draws.
    pub(crate) fn apply_pipeline(&self, pipeline: &Pipeline) {
        debug_assert!(self.pass_open, "a draw needs an open pass");
        pipeline.apply();
    }

    /// Bind what the following draws read. sokol resets bindings at every
    /// `apply_pipeline`, so this belongs *after* one, not once per pass.
    pub(crate) fn apply_bindings(&self, bindings: &Bindings) {
        debug_assert!(self.pass_open, "a draw needs an open pass");
        sg::apply_bindings(bindings.raw());
    }

    /// Upload one uniform block.
    ///
    /// `T` is a `#[repr(C)]` mirror of the block in `review.glsl`, size-asserted
    /// against shdc's generated struct beside its declaration (invariant 11) — which
    /// is what makes this safe to hand over as raw bytes.
    pub(crate) fn apply_uniforms<T: Pod>(&self, slot: usize, value: &T) {
        debug_assert!(self.pass_open, "a uniform upload needs an open pass");
        sg::apply_uniforms(slot, &sg::value_as_range(value));
    }

    /// Restrict rasterization to a sub-rectangle of the target, in physical pixels
    /// from the top-left. The composite's Opt split uses this; egui restores the full
    /// rect before painting.
    pub(crate) fn set_viewport(&self, x: i32, y: i32, width: i32, height: i32) {
        debug_assert!(self.pass_open, "a viewport needs an open pass");
        sg::apply_viewport(x, y, width, height, true);
    }

    /// Clip the following draws to a rectangle, in physical pixels from the top-left
    /// — egui's per-mesh `clip_rect`.
    pub(crate) fn set_scissor(&self, x: i32, y: i32, width: i32, height: i32) {
        debug_assert!(self.pass_open, "a scissor needs an open pass");
        sg::apply_scissor_rect(x, y, width, height, true);
    }

    /// Draw `count` elements — indices when the pipeline is indexed, vertices when
    /// it is not — starting at `base`.
    pub(crate) fn draw(&self, base: usize, count: usize) {
        debug_assert!(self.pass_open, "a draw needs an open pass");
        sg::draw(base, count, 1);
    }

    /// Close the pass, submit the frame and present it.
    ///
    /// `vsync` selects a sync interval of 1 (wait for vblank) vs 0. The redraw pacer
    /// in `app` does not rely on this blocking — on Metal the wait is at
    /// `nextDrawable`, not at present.
    pub fn finish(&mut self, vsync: bool) -> PresentStatus {
        self.end_and_commit();
        self.finished = true;
        self.gpu.swapchain.present(vsync)
    }

    /// End any open pass and submit. Shared by [`Self::finish`] and the `Drop` guard.
    fn end_and_commit(&mut self) {
        if self.pass_open {
            sg::end_pass();
            self.pass_open = false;
        }
        sg::commit();
        // After `commit`, so the plotted call counts are this frame's complete
        // totals rather than a partial tally.
        if let Some(profiler) = self.gpu.profiler.as_mut() {
            profiler.end_frame();
        }
    }
}

impl Drop for Frame<'_> {
    fn drop(&mut self) {
        // A frame abandoned mid-flight — a render error propagated out past
        // `finish` — must still close its pass and commit. Leaving sokol_gfx inside
        // a pass makes the *next* frame's `begin_pass` a validation failure, which
        // would turn one bad frame into a permanently dead viewport.
        if !self.finished && sg::isvalid() {
            self.end_and_commit();
        }
    }
}
