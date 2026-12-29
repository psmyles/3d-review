//! Creating a sokol resource, validated, with the handle freed if it failed.
//!
//! ## Why this is its own module
//!
//! `sg_make_*` allocates a pool slot *before* it tries to create the resource, so
//! a failure hands back a live id in the `FAILED` state rather than nothing. The
//! slot goes back to the pool only when the handle is destroyed —
//! `sg_destroy_*` accepts a `FAILED` resource precisely so a caller can do that —
//! and the constructors here used to `require_valid(…)?` straight past it. Each
//! failed creation therefore consumed a slot for the life of the process, which
//! is worst exactly when it matters: a device under memory pressure fails
//! repeatedly, and every attempt made the next one likelier to fail for a second
//! reason.
//!
//! Wrapping it once, here, is what makes that structural: a constructor that
//! returns on failure gets the cleanup from the call it already makes, rather
//! than from a rule to remember at each of a dozen sites — which is how the leaks
//! arrived in the first place.
//!
//! These helpers free only the handle that failed, which is the one thing no
//! caller can do for itself — a `?` has already returned by then. A constructor
//! that has already made *other* resources still owns those, and there are two
//! patterns for it: build `Self` up front so one `Drop` covers everything already
//! made (the render targets, the bake's `CubeTarget`, whose attachment loop was the
//! largest leak here; a view not made yet is the zero id, which destroys as a
//! no-op), or unwind explicitly on the error arm (`Texture`, `StorageBuffer`,
//! `Pipeline`).
//!
//! Checking each resource before the next is made over it is also what keeps a
//! refusal an error. A view of an image that is not there is a mistake in sokol's
//! eyes rather than a refusal, and its validation layer ends a debug build on one.

use sokol::gfx as sg;

use super::error::{GpuError, GpuResult, ResourceKind, require_valid};

/// The most one buffer can hold. sokol keeps a buffer's size in a C `int`, and does not
/// check that it fits: from 2 GB the size reads as negative, and from 4 GB it starts
/// again from zero, which makes a buffer far shorter than what is drawn from it. Direct3D
/// 11 stops at 2 GB as well, so a wider number would only help elsewhere.
pub(crate) const MAX_BUFFER_BYTES: usize = i32::MAX as usize;

/// Refuse a buffer of `bytes`, called `label`, where sokol could not count them.
fn check_size(bytes: usize, label: &str) -> GpuResult<()> {
    if bytes <= MAX_BUFFER_BYTES {
        return Ok(());
    }
    Err(GpuError::TooLarge {
        label: label.to_owned(),
        bytes,
    })
}

/// Create a buffer, or free the failed handle and report why.
pub(crate) fn buffer(desc: &sg::BufferDesc, label: &str) -> GpuResult<sg::Buffer> {
    check_size(desc.size, label)?;
    let buffer = sg::make_buffer(desc);
    if let Err(error) = require_valid(sg::query_buffer_state(buffer), ResourceKind::Buffer, label) {
        sg::destroy_buffer(buffer);
        return Err(error);
    }
    Ok(buffer)
}

/// Create an image, or free the failed handle and report why.
///
/// `kind` is what the image is for, so a refused render target says it was one.
pub(crate) fn image(desc: &sg::ImageDesc, kind: ResourceKind, label: &str) -> GpuResult<sg::Image> {
    let image = sg::make_image(desc);
    if let Err(error) = require_valid(sg::query_image_state(image), kind, label) {
        sg::destroy_image(image);
        return Err(error);
    }
    Ok(image)
}

/// Create a view, or free the failed handle and report why.
///
/// `kind` is the thing the view is *of* — a storage-buffer view reports as a
/// buffer, an attachment or texture view as a texture — so the message names what
/// the caller was building rather than "view".
pub(crate) fn view(desc: &sg::ViewDesc, kind: ResourceKind, label: &str) -> GpuResult<sg::View> {
    let view = sg::make_view(desc);
    if let Err(error) = require_valid(sg::query_view_state(view), kind, label) {
        sg::destroy_view(view);
        return Err(error);
    }
    Ok(view)
}

/// Create a sampler, or free the failed handle and report why.
pub(crate) fn sampler(desc: &sg::SamplerDesc, label: &str) -> GpuResult<sg::Sampler> {
    let sampler = sg::make_sampler(desc);
    if let Err(error) = require_valid(
        sg::query_sampler_state(sampler),
        ResourceKind::Sampler,
        label,
    ) {
        sg::destroy_sampler(sampler);
        return Err(error);
    }
    Ok(sampler)
}

/// Create a shader, or free the failed handle and report why.
pub(crate) fn shader(desc: &sg::ShaderDesc, label: &str) -> GpuResult<sg::Shader> {
    let shader = sg::make_shader(desc);
    if let Err(error) = require_valid(
        sg::query_shader_state(shader),
        ResourceKind::Pipeline,
        label,
    ) {
        sg::destroy_shader(shader);
        return Err(error);
    }
    Ok(shader)
}

/// Create a pipeline, or free the failed handle and report why.
///
/// The shader is the caller's: a pipeline owns its shader in this crate, so the
/// error arm there destroys both.
pub(crate) fn pipeline(desc: &sg::PipelineDesc, label: &str) -> GpuResult<sg::Pipeline> {
    let pipeline = sg::make_pipeline(desc);
    if let Err(error) = require_valid(
        sg::query_pipeline_state(pipeline),
        ResourceKind::Pipeline,
        label,
    ) {
        sg::destroy_pipeline(pipeline);
        return Err(error);
    }
    Ok(pipeline)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A size sokol cannot count is refused before sokol sees it, and says how big it is.
    /// The second would have been made, 4 GB too short.
    #[test]
    fn a_buffer_sokol_cannot_count_is_refused() {
        assert!(check_size(MAX_BUFFER_BYTES, "mesh").is_ok());
        for (bytes, said) in [(1usize << 31, "2.0 GB"), ((1 << 32) + 4096, "4.0 GB")] {
            let error = check_size(bytes, "mesh").expect_err("too big");
            let words = error.to_string();
            assert!(words.contains("mesh"), "{words}");
            assert!(words.contains(said), "{words}");
            assert!(words.contains("smaller than 2 GB"), "{words}");
        }
    }
}
