//! The device + swapchain leaf, one module per OS — the only platform GPU code left
//! in the workspace (`docs/ARCHITECTURE.md`, Platform decisions: platform leaves).
//!
//! sokol_gfx does not own a window. It is handed a device at `sg_setup` (through
//! `sg_environment`) and a render-target view per frame (through `sg_swapchain`),
//! and the shell owns everything around them. That is all these modules are.
//!
//! They are **twins aliased as [`backend`](self), not a trait**: the set of targets
//! is closed and known, so the alias costs nothing at run time and keeps `cfg` out
//! of every shared file above it. What each must have, and with which signature, is
//! the block at the end of this file, which is compiled against whichever module this
//! OS has. A build for one OS says nothing about the other two: a change to it is
//! checked on each.

#[cfg(windows)]
mod d3d11;
#[cfg(target_os = "macos")]
mod metal;
#[cfg(target_os = "linux")]
mod vulkan;

#[cfg(windows)]
use d3d11 as host;
#[cfg(target_os = "macos")]
use metal as host;
#[cfg(target_os = "linux")]
use vulkan as host;

// By name, so that what one module has for itself alone is not reachable from the
// shared code, where it would compile on that OS only.
#[cfg(feature = "bake")]
pub(crate) use host::read_image_subresource;
pub(crate) use host::{Device, GpuTimer, SWAPCHAIN_FORMAT, Swapchain};

use super::gpu_profiler::TIMESTAMP_SLOTS;

/// One frame's resolved GPU timestamps, handed back to [`crate::rhi::gpu_profiler`]
/// to become Tracy zones.
///
/// The split is deliberate: everything platform-specific about *measuring* GPU time
/// is a [`GpuTimer`]'s, everything about *reporting* it is shared. Direct3D 11 fills
/// this from a query ring, Metal and Vulkan from what brackets the frame.
pub(crate) struct FrameTimings {
    /// Bit *per timestamp slot* that the frame actually recorded.
    ///
    /// This is measured, not declared. D3D11's queries are reused across ring slots,
    /// so one left un-`End`-ed this frame still reads back whatever it held when it was
    /// last written four frames ago — a stale pair that looks perfectly valid. Only the
    /// slots in here were written by the frame these timings belong to.
    pub(crate) written: u32,
    /// Ticks per second.
    pub(crate) frequency: u64,
    /// The raw begin/end tick pairs, in [`crate::rhi::gpu_profiler::Zone`] order.
    pub(crate) times: [u64; TIMESTAMP_SLOTS],
}

/// The contract: everything a backend has, as the compiler checks it. A module that
/// lacks one of these, or gives it another signature, does not build — also where only
/// a tool or a feature uses it.
const _: () = {
    use sokol::gfx as sg;
    use winit::window::Window;

    use super::error::GpuResult;
    use super::format::Format;
    use super::present::PresentStatus;

    #[cfg(any(feature = "bake", feature = "headless"))]
    type Pixels = GpuResult<Vec<u8>>;

    const fn may_change_threads<T: Send>() {}

    // What the backbuffer is created as, and what a swapchain pass is told to expect.
    // Plain UNORM everywhere, so the shaders sRGB-encode their own output (D20).
    let _: sg::PixelFormat = SWAPCHAIN_FORMAT;

    // Built on the bring-up thread (D8).
    may_change_threads::<Device>();
    let _: fn() -> GpuResult<Device> = Device::create;
    let _: fn(&Device, &mut sg::Environment) = Device::fill_environment;
    let _: fn(&Device) -> String = Device::adapter_name;
    // The MSAA levels both formats can be drawn at, which sokol answers with a yes or no.
    let _: fn(&Device, Format, Format) -> Vec<u32> = Device::supported_sample_counts;

    // Held by a windowless `Gpu`, which a file browser's threads hand around.
    may_change_threads::<Swapchain>();
    let _: fn(&Device, &Window, u32, u32) -> GpuResult<Swapchain> = Swapchain::new;
    let _: fn(&Swapchain) -> (u32, u32) = Swapchain::size;
    let _: fn(&mut Swapchain, u32, u32) = Swapchain::resize;
    let _: fn(&mut Swapchain, f64) = Swapchain::set_scale_factor;
    // `false` skips a frame; an error means there will be no more.
    let _: fn(&mut Swapchain, &mut sg::Swapchain) -> GpuResult<bool> = Swapchain::acquire;
    // The image a windowless frame's one pass attaches in place of a swapchain: Metal's
    // offscreen surface only.
    let _: fn(&Swapchain) -> Option<sg::View> = Swapchain::pass_attachment;
    let _: fn(&mut Swapchain, bool) -> PresentStatus = Swapchain::present;
    // The windowless `Gpu`'s backbuffer, and the frame in it as RGBA8.
    #[cfg(feature = "headless")]
    {
        let _: fn(&Device, u32, u32) -> GpuResult<Swapchain> = Swapchain::offscreen;
        let _: fn(&mut Swapchain) -> Pixels = Swapchain::read_back;
    }

    // The profiler's (D18), a part of the `Gpu`.
    may_change_threads::<GpuTimer>();
    let _: fn(&Device) -> GpuResult<GpuTimer> = GpuTimer::new;
    let _: fn(&mut GpuTimer) -> Option<FrameTimings> = GpuTimer::begin_frame;
    let _: fn(&mut GpuTimer, usize) = GpuTimer::timestamp;
    let _: fn(&mut GpuTimer) = GpuTimer::end_frame;

    // One mip and layer of an image, for the offline bake (D19).
    #[cfg(feature = "bake")]
    let _: fn(sg::Image, u32, u32, u32, u32, Format, u32) -> Pixels = read_image_subresource;
};
