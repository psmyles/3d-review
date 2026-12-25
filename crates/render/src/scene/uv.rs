//! The 2D UV viewport.
//!
//! Its own camera, its own targets and its own derived views — the one scene
//! path that shares no state with the 3D pass, which is why `release_uv_views`
//! is called from the 3D path's `render` rather than from here.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use crate::material::{MaterialEntry, same_decode};
use crate::rhi::{Frame, GpuResult, Texture, VertexBuffer};
use crate::shaders::generated;
use crate::texture::{DecodedImage, Upload};
use crate::{TexBackground, TonemapSettings, UvCamera, UvFrame, UvTexture, ViewportBackground};

use super::gpu_types::{SceneUniforms, SceneVertex};

use super::slot::SlotId;

use super::gpu::SceneGpu;
use super::line_views::{optional_vertex_buffer, rebuild};
use super::targets::{BackbufferRect, TargetSet, TargetSetId};
use super::uniforms::{OVERLAY_LINE_WIDTH, line_uniforms, post_uniforms, uv_scene_uniforms};
use crate::geometry::uv_highlight_triangles;

impl SceneGpu {
    /// Render the 2D UV viewport (instead of the 3D scene): the background (a flat
    /// fill, or a checkerboard drawn first), the 0..1 grid, the picked texture
    /// across the square, the optional island fill (Shaded / Islands modes), then
    /// the model's UV edges on top - all framed by the 2D `uv_camera` and
    /// composited with no tone map and no GTAO.
    ///
    /// The edges are lines, and like the 3D view's they skip MSAA: at 2×+ they go in
    /// a single-sample pass over the resolved view (see `SceneGpu::record_scene_pass`
    /// for why). The grid is the exception — it lies *under* the texture and the
    /// fill, so it has to be drawn in the multisampled pass, before them.
    pub(crate) fn render_uv(
        &mut self,
        frame: &mut Frame<'_>,
        uv: &UvFrame<'_>,
        uv_camera: UvCamera,
    ) -> GpuResult<()> {
        // The UV viewport shows the source model, so its derived buffers belong in the
        // source slot (see the note in `render`).
        self.activate(SlotId::Source);
        self.release_scene_views(uv.model_revision);
        let size = frame.size();
        self.sync_targets(frame, size, uv.anti_aliasing.effective_sample_count())?;
        self.sync_uv_frame(uv, size);
        self.record_uv_view(
            frame,
            uv,
            uv_camera,
            self.target_set(TargetSetId::Primary)?,
            BackbufferRect::full(size),
        );
        Ok(())
    }

    /// Bring the UV view's derived buffers — the picked texture, the layout's
    /// edges and fill, the checkerboard, the Aud highlight — in line with `uv`,
    /// for a view `size` pixels large. Assumes the target set is already synced.
    pub(super) fn sync_uv_frame(&mut self, uv: &UvFrame<'_>, size: (u32, u32)) {
        self.sync_uv_texture(uv.texture);
        self.sync_uv_view(
            uv.model,
            uv.model_revision,
            uv.channel,
            uv.shading_mode,
            uv.selected_nodes,
            uv.hidden_meshes,
            self.uv_picture().is_some(),
        );
        let checker_cell = match uv.background {
            TexBackground::Checker { cell_px } => Some(cell_px.max(1.0)),
            _ => None,
        };
        let checker = self.sync_uv_checker(checker_cell, size);
        self.go_without(checker);
        self.sync_uv_audit(uv);
    }

    /// Build (or free) the Aud workspace's UV-space highlight.
    fn sync_uv_audit(&mut self, uv: &UvFrame<'_>) {
        let key = uv.audit.map(|audit| (audit.revision, uv.channel));
        let views = &mut self.active.views;
        if views.uv_audit_baked == key {
            return;
        }
        let triangles = uv
            .audit
            .map(|audit| uv_highlight_triangles(uv.model, uv.channel, audit.fills, audit.colors))
            .unwrap_or_default();
        rebuild(&mut views.uv_audit_buf, &mut self.refused, || {
            optional_vertex_buffer(&triangles, c"highlighted UVs")
        });
        views.uv_audit_baked = key;
    }

    /// Draw the UV view into `targets` and composite it into `dest`: the
    /// background (a flat fill, or a checkerboard drawn first), the 0..1 grid, the
    /// picked texture across the square, the optional island fill, the Aud
    /// highlight, then the model's UV edges on top - all framed by `uv_camera` and
    /// composited with no tone map and no GTAO. Assumes [`Self::sync_uv_frame`]
    /// has run.
    pub(super) fn record_uv_view(
        &self,
        frame: &mut Frame<'_>,
        uv: &UvFrame<'_>,
        uv_camera: UvCamera,
        targets: &TargetSet,
        dest: BackbufferRect,
    ) {
        // The UV camera's orthographic view-projection; the rest of the uniform is
        // unused by the UV path (lines and fills return their own vertex colour).
        let uniforms = uv_scene_uniforms(uv_camera);
        let line = line_uniforms(
            targets.color.size(),
            OVERLAY_LINE_WIDTH,
            uv.pixels_per_point,
        );

        // Clear to zero (radiance + coverage); the background is painted in the
        // composite, matching the 3D path.
        frame.begin_offscreen_pass(
            &[&targets.color, &targets.ambient],
            Some(&targets.depth),
            [0.0; 4],
            c"uv scene",
        );

        // The checkerboard, across the whole view and fixed to the screen as the Tex
        // viewport's is: its quad is in clip space, so it is drawn with no camera.
        if let Some(checker) = self
            .uv_checker
            .as_ref()
            .and_then(|checker| checker.drawn.as_ref())
        {
            let mut screen = uniforms;
            screen.view_projection = glam::Mat4::IDENTITY.to_cols_array_2d();
            self.draw_flat(frame, &checker.quad, &checker.material, &screen);
        }

        // Reference grid, under everything that follows.
        self.draw_lines(
            frame,
            &self.scene.underlay_line,
            [&self.uv_grid],
            &uniforms,
            &line,
        );

        // The picked texture over the 0..1 square, under the islands, blended by its
        // own alpha where it has one.
        if let Some(picture) = self.uv_picture() {
            self.draw_flat(frame, &picture.quad, &picture.material, &uniforms);
        }

        // Island fill (Shaded / Islands), then the Aud highlight over it, both under
        // the wireframe. They run `fs_main`, so they bind the full material set even
        // though the zero-normal branch they take never uses the sampled values.
        for fill in [
            &self.active.views.uv_fill_buf,
            &self.active.views.uv_audit_buf,
        ]
        .into_iter()
        .flatten()
        {
            let material = self.materials.fallback();
            let mut bindings = self.mesh_bindings(self.checker.texture(), material);
            bindings.mesh_vertices(fill);
            frame.apply_pipeline(&self.scene.uv_fill);
            frame.apply_bindings(&bindings);
            frame.apply_uniforms(generated::UB_SCENE_VS, &uniforms);
            frame.apply_uniforms(generated::UB_SCENE_FS, &uniforms);
            frame.apply_uniforms(generated::UB_MATERIAL, material.uniform());
            frame.draw(0, fill.count());
        }

        // The model's UV edges on top: last in this pass when it is single-sample,
        // else in a single-sample pass of their own over the resolved view. Nothing
        // here is depth-tested against anything (the view is flat), so that pass's
        // depth is simply cleared.
        let wireframe = self.active.views.uv_wireframe_buf.as_ref();
        if targets.color.sample_count() > 1 {
            frame.end_pass();
            if let Some(wireframe) = wireframe {
                frame.begin_resolved_pass(
                    &[&targets.color, &targets.ambient],
                    &targets.scratch_depth,
                    c"uv lines",
                );
                self.draw_lines(frame, &self.lines.line, [wireframe], &uniforms, &line);
                frame.end_pass();
            }
        } else {
            self.draw_lines(frame, &self.lines.line, wireframe, &uniforms, &line);
            frame.end_pass();
        }

        // Composite: no GTAO (the flat UV viewport has no depth to occlude) and no
        // tone map. The view is a diagram and a picture, not a lit scene: with the
        // operator off, a texture and the checkerboard show the colours they hold,
        // and the lines and fills the colours they were given. A flat background
        // is painted under it here; the checkerboard already covers every pixel.
        let tonemap = TonemapSettings {
            enabled: false,
            ..TonemapSettings::default()
        };
        let mut post = post_uniforms(ViewportBackground::Black, false, false, tonemap, false);
        let [r, g, b] = uv.background.clear_color();
        // `w` is the background's opacity (see `post_uniforms`).
        post.bg_top = [r, g, b, 1.0];
        post.bg_bottom = [r, g, b, 0.0];
        self.queue_composite(frame, &post, targets, None, dest);
    }

    /// Draw `quad` unlit with `material`'s base color (and opacity, where it has
    /// one): a texture shown as it is. `uniforms` frame it.
    fn draw_flat(
        &self,
        frame: &mut Frame<'_>,
        quad: &VertexBuffer,
        material: &MaterialEntry,
        uniforms: &SceneUniforms,
    ) {
        let mut flat = *uniforms;
        flat.render_options = [
            UNLIT_SHADING,
            0.0,  // no UV checker
            1.0,  // its tiling, unused
            -1.0, // no vertex-colour view
        ];
        // No buffer view (-1), no skin-weight heat map.
        flat.projection_params = [1.0, 0.0, -1.0, 0.0];
        let mut bindings = self.mesh_bindings(self.checker.texture(), material);
        bindings.mesh_vertices(quad);
        frame.apply_pipeline(&self.scene.uv_fill);
        frame.apply_bindings(&bindings);
        frame.apply_uniforms(generated::UB_SCENE_VS, &flat);
        frame.apply_uniforms(generated::UB_SCENE_FS, &flat);
        frame.apply_uniforms(generated::UB_MATERIAL, material.uniform());
        frame.draw(0, quad.count());
    }

    /// The texture the layout is drawn over, if one was asked for and the device had
    /// room for it.
    fn uv_picture(&self) -> Option<&FlatQuad> {
        self.uv_texture.as_ref()?.drawn.as_ref()
    }

    /// Upload the texture the UV view is asked to show, if it isn't the one
    /// already uploaded, or drop it when none is asked for. One the device refuses
    /// costs that picture and nothing else: it is named with the materials' own
    /// ([`Self::take_refused_textures`]), and not tried again while it is the one
    /// picked.
    fn sync_uv_texture(&mut self, wanted: Option<UvTexture<'_>>) {
        let Some(wanted) = wanted else {
            self.uv_texture = None;
            return;
        };
        if self
            .uv_texture
            .as_ref()
            .is_some_and(|current| current.matches(wanted.path, wanted.image))
        {
            return;
        }
        // sRGB, as a material slot uploads it: the shader works in linear light and
        // the composite encodes back, so the texel on screen is the texel stored.
        // The alpha channel is not sRGB-encoded, so the same upload is the opacity.
        let texture = Texture::rgba8_mipped_or_white(
            wanted.image.width,
            wanted.image.height,
            wanted.image.pixels_for(Upload::Colour),
            wanted.image.mips(Upload::Colour),
            true,
            c"uv texture",
        );
        let alpha = matches!(wanted.image.source_channels, 2 | 4);
        let drawn = texture.and_then(|texture| {
            Ok(FlatQuad {
                material: self.materials.image_entry(Arc::new(texture), alpha),
                quad: VertexBuffer::new(&unit_square(), c"uv texture quad")?,
            })
        });
        if let Err(error) = &drawn {
            log::warn!(
                "{} could not be uploaded to lie under the UVs: {error}",
                wanted.path.display()
            );
            self.materials.refuse(wanted.path);
        }
        self.uv_texture = Some(UvTextureGpu {
            path: wanted.path.to_path_buf(),
            image: Arc::downgrade(wanted.image),
            drawn: drawn.ok(),
        });
    }

    /// Keep the checkerboard's quad in step with the view's size and the cell
    /// size asked for, or drop it when the background is not the checkerboard.
    fn sync_uv_checker(&mut self, cell_px: Option<f32>, size: (u32, u32)) -> GpuResult<()> {
        let Some(cell_px) = cell_px else {
            self.uv_checker = None;
            return Ok(());
        };
        let key = (size, cell_px.to_bits());
        if self
            .uv_checker
            .as_ref()
            .is_some_and(|checker| checker.key == key)
        {
            return Ok(());
        }
        // On record before anything here can fail, as the mesh is.
        let last = self.uv_checker.replace(UvCheckerGpu { key, drawn: None });
        let material = match last.and_then(|checker| checker.drawn) {
            Some(drawn) => drawn.material,
            None => {
                let texture = Texture::rgba8_mipped_or_white(
                    CHECKER_TILE,
                    CHECKER_TILE,
                    &checker_tile(),
                    // Built here: 32 texels a side, once per view.
                    &[],
                    true,
                    c"uv checker",
                )?;
                self.materials.image_entry(Arc::new(texture), false)
            }
        };
        let quad = VertexBuffer::new(&screen_quad(size, cell_px), c"uv checker quad")?;
        self.uv_checker = Some(UvCheckerGpu {
            key,
            drawn: Some(FlatQuad { material, quad }),
        });
        Ok(())
    }
}

/// The shading-mode value `fs_main` reads as unlit (`render_options.x < 1.5`).
const UNLIT_SHADING: f32 = 0.0;

/// The checkerboard's two greys, as sRGB bytes: the Tex viewport's
/// (`tex::gpu`'s `CHECKER_LIGHT` / `CHECKER_DARK`, `from_gray(170)` / `(110)`).
const CHECKER_LIGHT: u8 = 170;
const CHECKER_DARK: u8 = 110;
/// Side of the checkerboard's texture, in texels: two cells each way. Big enough
/// that linear filtering softens only the texel at each cell edge.
const CHECKER_TILE: u32 = 32;

/// A picture drawn flat: its material (the upload in its base-color slot, and in the
/// opacity slot where it has an alpha) and the quad it is drawn on.
struct FlatQuad {
    material: MaterialEntry,
    quad: VertexBuffer,
}

/// The UV viewport's texture, on the 0..1 square, kept with the path and decoded
/// image it was built from so an unchanged frame uploads nothing.
pub(crate) struct UvTextureGpu {
    path: PathBuf,
    image: Weak<DecodedImage>,
    /// `None` when the device refused it.
    drawn: Option<FlatQuad>,
}

impl UvTextureGpu {
    fn matches(&self, path: &Path, image: &Arc<DecodedImage>) -> bool {
        self.path == path && same_decode(&self.image, image)
    }

    /// Whether the device refused it, which is all that is left to know of it once the
    /// UV view is not on screen.
    pub(super) fn is_refused(&self) -> bool {
        self.drawn.is_none()
    }
}

/// The UV viewport's checkerboard: a two-by-two-cell tile and the clip-space quad
/// that repeats it across the view, rebuilt when the view's size or the cell size
/// (`key`) changes.
pub(crate) struct UvCheckerGpu {
    key: ((u32, u32), u32),
    /// `None` when the device refused it.
    drawn: Option<FlatQuad>,
}

/// Two-by-two cells of the checkerboard's greys, `CHECKER_TILE` texels square.
fn checker_tile() -> Vec<u8> {
    let cell = CHECKER_TILE / 2;
    let mut rgba = Vec::with_capacity((CHECKER_TILE * CHECKER_TILE * 4) as usize);
    for y in 0..CHECKER_TILE {
        for x in 0..CHECKER_TILE {
            let grey = if (x / cell + y / cell).is_multiple_of(2) {
                CHECKER_LIGHT
            } else {
                CHECKER_DARK
            };
            rgba.extend_from_slice(&[grey, grey, grey, 255]);
        }
    }
    rgba
}

/// A quad covering the whole view in clip space, with UVs that put one tile -
/// two cells - in every `2 * cell_px` physical pixels.
fn screen_quad(size: (u32, u32), cell_px: f32) -> [SceneVertex; 6] {
    let tile = 2.0 * cell_px;
    let (u, v) = (size.0 as f32 / tile, size.1 as f32 / tile);
    let corner = |x: f32, y: f32, tu: f32, tv: f32| flat_vertex([x, y, 0.0], [tu, tv]);
    [
        corner(-1.0, -1.0, 0.0, 0.0),
        corner(1.0, -1.0, u, 0.0),
        corner(1.0, 1.0, u, v),
        corner(-1.0, -1.0, 0.0, 0.0),
        corner(1.0, 1.0, u, v),
        corner(-1.0, 1.0, 0.0, v),
    ]
}

/// The 0..1 UV square as two triangles, at z = 0 with UVs equal to positions.
fn unit_square() -> [SceneVertex; 6] {
    let corner = |u: f32, v: f32| flat_vertex([u, v, 0.0], [u, v]);
    [
        corner(0.0, 0.0),
        corner(1.0, 0.0),
        corner(1.0, 1.0),
        corner(0.0, 0.0),
        corner(1.0, 1.0),
        corner(0.0, 1.0),
    ]
}

/// A vertex `draw_flat` can draw: a real normal facing the UV camera, so `fs_main`
/// takes its surface path rather than the overlay one.
fn flat_vertex(position: [f32; 3], uv: [f32; 2]) -> SceneVertex {
    SceneVertex {
        position,
        normal: [0.0, 0.0, 1.0],
        uv,
        tangent: [1.0, 0.0, 0.0, 1.0],
        vertex_color: [1.0; 4],
        deform: [0; 4],
    }
}
