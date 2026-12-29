//! Per-frame orchestration: the `render` method (one redraw of the viewport +
//! egui chrome) and its `build_texture_draw` helper.
//!
//! Split out of `main.rs` to keep the `ApplicationHandler` impl + window bootstrap
//! separate from the frame's draw order. `render` runs the egui pass, paces the next
//! redraw, then draws the scene and the egui chrome on top before presenting. It only
//! reads UI state and applies the resulting `UiOutput` intents through `App`'s own
//! helpers (invariant 2).
//!
//! The draw order is the one sokol_gfx's pass model imposes (`docs/ARCHITECTURE.md`,
//! Platform decisions: one swapchain pass):
//! acquire the frame, let the renderer record its offscreen passes, tessellate the
//! chrome *outside* any pass, then open the **one** swapchain pass — Metal presents
//! inside `sg_end_pass`, so a second one would double-present — composite into it,
//! paint the chrome over that, and finish.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use review_audit::DiagnosticView;
use review_model::{Bounds, ModelData};
use review_render::{
    ActiveMaterial, AuditOverlay, DecodedImage, Frame, Gpu, GpuError, GpuResult, OptSceneFrame,
    OptView, PresentStatus, ProcessedModelRef, Renderer, SceneFrame, SceneLook, SceneViewport,
    SelectionView, TexBackground, TexImage, TrajectoryOverlay, TrajectoryStyle, UvAuditOverlay,
    UvFrame, UvShadingMode, UvTexture,
};
use review_ui::{
    ComparisonSide, HoverTarget, NoticeKind, OptLayout, OptOverlayLevel, OptOverlayView,
    TextureBackground, UiOutput, WorkspaceMode, draw_overlay, theme,
};

use crate::App;
use crate::animation::AnimationSubsystem;
use crate::audit::AuditHighlight;
use crate::keys;
use crate::loading::file_label;
use crate::opt::OptSubsystem;
use crate::prof;

/// egui's texture changes that have not reached the renderer yet.
///
/// A frame's [`egui::TexturesDelta`] is a set of *commands* — upload this glyph
/// patch, free that image — that egui hands over once and never repeats. A frame
/// whose backbuffer is refused never gets as far as `EguiRenderer::prepare`, so
/// they are kept here and delivered, merged with the next frame's own
/// ([`egui::TexturesDelta::append`]), by the next frame that draws. Dropping
/// them loses the font-atlas patches for good (every later glyph that lands in
/// the patched region draws garbage) and leaks every texture they would have
/// freed.
#[derive(Default)]
pub(crate) struct UndeliveredTextures(egui::TexturesDelta);

impl UndeliveredTextures {
    /// Add a frame's changes to what is still owed.
    fn bank(&mut self, newer: egui::TexturesDelta) {
        self.0.append(newer);
    }

    /// Everything owed, for the renderer to apply now.
    fn take(&mut self) -> egui::TexturesDelta {
        std::mem::take(&mut self.0)
    }
}

impl Drop for UndeliveredTextures {
    /// At exit nothing is left to apply them to. egui asserts in a debug build
    /// that a delta was handled before it drops, and a backbuffer refused on the
    /// last frame is not a bug, so the leftovers are discarded explicitly.
    fn drop(&mut self) {
        self.0.clear();
    }
}

/// What failed on the GPU while a frame was drawn.
#[derive(Debug)]
enum GpuFault {
    /// The scene's passes, or something in it the device had no room for, which is
    /// drawn without.
    Scene(GpuError),
    /// The chrome's images or its geometry.
    Ui(GpuError),
    /// Textures the device refused, which the materials and the UV and Tex viewports
    /// draw without.
    Textures(Vec<PathBuf>),
    /// The device went away; `reason` is its own code for why.
    DeviceLost { reason: i32 },
}

impl GpuFault {
    /// What the notice says.
    fn message(&self) -> String {
        match self {
            GpuFault::Scene(error @ GpuError::TooLarge { .. }) => {
                keys::app_notifications::gpu_model_too_big(error.to_string())
            }
            GpuFault::Scene(error) => keys::app_notifications::gpu_scene_failed(error.to_string()),
            GpuFault::Ui(error) => keys::app_notifications::gpu_ui_failed(error.to_string()),
            GpuFault::Textures(paths) => {
                keys::app_notifications::gpu_textures_refused(paths.len() as f64)
            }
            GpuFault::DeviceLost { reason } => GpuError::DeviceLost { reason: *reason }.to_string(),
        }
    }
}

impl App {
    pub(crate) fn render(&mut self) {
        let _frame = prof::zone!("Frame");
        // Timestamps the frame and steps the scripted orbit; no-op without
        // `--gate-out` (`gate.rs`).
        self.gate_frame_begin();
        let gate_active = self.gate_active();
        let vsync = self.gate_vsync();
        let Some(window) = self.window.as_ref().cloned() else {
            return;
        };
        let Some(egui_ctx) = self.egui_ctx.as_ref().cloned() else {
            return;
        };

        {
            let _z = prof::zone!("Camera Animation");
            self.update_camera_animation();
            // Move the flycam by this frame's share of whatever direction keys are
            // held (`flycam.rs`). Beside the transition step because it is the
            // other thing that moves the camera without an input event of its own.
            self.step_flycam();
        }
        // Advance the animation clock and re-evaluate the pose when the clip or
        // time moved (the palette upload is keyed by its revision).
        self.tick_animation(Instant::now());
        // Record any edit the UI committed last frame (selection / hide / material /
        // texture) into the undo history before this frame's egui pass.
        self.observe_edit_state();

        // Bail until the GPU + egui renderer exist (built in `resumed`).
        if self.gpu.is_none() || self.egui_renderer.is_none() {
            return;
        }

        // A minimized window has a zero-sized backbuffer, and there is nothing to
        // draw into until it is restored. `begin_frame` skips such a frame too, but
        // the bail belongs *here*: everything between the two — the egui pass, the
        // chrome layout, the scene rect the viewport is derived from — would
        // otherwise run against a zero-sized screen, which is not a size any of it
        // is meaningful at. Restoring the window resizes the swapchain and requests
        // the redraw that resumes drawing.
        let (backbuffer_width, backbuffer_height) =
            self.gpu.as_ref().map_or((0, 0), review_render::Gpu::size);
        if backbuffer_width == 0 || backbuffer_height == 0 {
            return;
        }

        // Hand the Log window what has been logged since last frame, if it is up.
        self.feed_log_window();

        let Some((full_output, ui_output)) = self.run_egui_pass(&window, &egui_ctx) else {
            return;
        };
        // The pass has just measured the chrome; anything framed from here on
        // (an `F` before the next frame, a model landing) fits what it leaves.
        self.sync_framing_area(&egui_ctx);

        // The pass above is what decides whether egui took the last press — a
        // panel divider or a window's resize edge grabs it here, a frame after
        // `egui_winit` had to guess. Resolve the proposal before anything reads
        // the drag.
        self.settle_pending_drag(&egui_ctx);

        {
            let _z = prof::zone!("Apply UI Output");
            self.apply_ui_output(ui_output);
        }
        // The animation curves follow the toggle and the clip the pass may just
        // have changed, so they draw in the frame that was clicked.
        self.sync_animation_paths();
        // The pass may have edited the collider names after the toolbar was
        // drawn; when that adds or removes the Colliders tile, draw again rather
        // than wait for the next event to show it.
        if self.note_colliders() {
            self.redraw.requested = true;
        }
        // The pass may have opened or closed the Log window.
        self.watch_log_window();

        // Reconcile the Opt workspace with the stack the egui pass just edited:
        // create its subsystem on first entry, schedule a run for any change, and
        // manage the "still working" notice. Only while the workspace is active —
        // a session that never opens it never builds any of this.
        if self.ui.mode == WorkspaceMode::Opt {
            let _z = prof::zone!("Sync Opt");
            self.sync_opt();
        }
        // The audit runs on every load, whichever workspace is up: the toolbar
        // shows its count from anywhere.
        self.sync_audit();
        self.sync_audit_highlight();

        self.schedule_next_frame(&full_output);

        let Some(before_present) = self.paint(full_output, &egui_ctx, gate_active, vsync) else {
            return;
        };
        self.gate_after_present(before_present);

        // Delimit the frame for Tracy's frame view (no-op unless `--tracy`).
        prof::frame_mark();
    }

    /// Run this frame's egui pass: lay out the chrome over the current state,
    /// collect the intents it emits, and announce the mode switches it made.
    /// `None` until the egui state and the renderer exist.
    fn run_egui_pass(
        &mut self,
        window: &winit::window::Window,
        egui_ctx: &egui::Context,
    ) -> Option<(egui::FullOutput, UiOutput)> {
        // The Opt workspace's processed level, resolved *before* the egui pass so its
        // half of the split can be labelled with its own box and its own camera. Like
        // every other input the chrome reads, this is the state as of the start of the
        // frame: `sync_opt` below may land a newer result that this frame's render
        // then draws, leaving the labels one frame behind on that frame alone. The
        // revision call is idempotent within a frame, so the render's own call further
        // down still resolves the same level.
        let opt_revision = (self.ui.mode == WorkspaceMode::Opt)
            .then(|| self.opt_processed_revision())
            .flatten();
        let active_lod = self.ui.opt.active_lod;
        // Whether the Colliders tile is on the toolbar, settled before the chrome
        // is drawn, so a model that has collision meshes shows it on its first
        // frame. (`render` settles it again after the pass, for the names.)
        self.note_colliders();
        let (full_output, ui_output) = {
            let egui_state = self.egui_state.as_mut()?;
            let renderer = self.renderer.as_ref()?;

            let raw_input = egui_state.take_egui_input(window);
            let camera = renderer.camera;
            let scene_model = self.scene.model.clone();
            // Both the dimension labels' occlusion and the viewport pick read
            // this one index, built on the import worker; `None` until it lands.
            let occlusion_bvh = self.scene.bvh.as_deref();
            // Supplied for the whole Opt workspace, not only once a level exists:
            // the split lays out two halves either way, drawing the source into both
            // until a run lands, so its labels need that half's camera regardless.
            //
            // The level is the mesh the scene draw shows — a run's preview while one
            // stands in, the finished level otherwise — so the labels describe what
            // is on screen rather than the mesh behind it, and the index occluding
            // them is that mesh's own: a preview has none, so its labels draw
            // unoccluded rather than tested against the triangles of another mesh.
            let opt_overlay = (self.ui.mode == WorkspaceMode::Opt).then(|| OptOverlayView {
                camera: renderer.opt_camera,
                level: opt_revision
                    .zip(self.opt.as_ref())
                    .and_then(|(revision, opt)| {
                        Some(OptOverlayLevel {
                            model: opt.level_model(active_lod)?,
                            bvh: opt.level_bvh(active_lod).map(Arc::as_ref),
                            revision,
                        })
                    }),
            });
            // Borrowed as a disjoint field so the egui closure can show the toasts
            // alongside its `&mut self.ui` borrow (the toast system lives in `app`).
            let notifications = &mut self.notifications;
            let mut ui_output = UiOutput::default();
            // The material mode before the egui pass; the toolbar / Material Mode
            // panel mutate it during the pass, so a post-pass mismatch means the
            // user switched modes this frame — surface its name as a toast (app
            // owns the toast facility; the UI only holds the plain value). The
            // active material + buffer view are snapshotted the same way so the
            // Buffers button's cycle (and entering the Buffers view) announces the
            // current buffer.
            let prev_material_mode = self.ui.debug.material_mode;
            let announced_tool = &mut self.announced_tool;
            let prev_active_material = self.ui.debug.active_material;
            let prev_buffer_view = self.ui.debug.buffer_view;
            let _z = prof::zone!("egui Run");
            // `run_ui` hands the closure the frame's root `Ui` — egui shows panels
            // into a `Ui` rather than onto the `Context` — and the chrome carves its
            // bands out of it. Floating layers still address `ui.ctx()`.
            let full_output = egui_ctx.run_ui(raw_input, |ui| {
                ui_output = draw_overlay(
                    ui,
                    &mut self.ui,
                    camera,
                    &scene_model,
                    occlusion_bvh,
                    opt_overlay,
                );
                if self.ui.debug.material_mode != prev_material_mode {
                    notifications.mode(review_ui::material_mode_name(self.ui.debug.material_mode));
                }
                // Both ways of switching land here: the toolbar button was
                // clicked during this pass, and a `Q` press between frames
                // changed the field before it. Comparing against what was last
                // *announced* catches either.
                if self.ui.tool != *announced_tool {
                    *announced_tool = self.ui.tool;
                    notifications.mode(review_ui::viewport_tool_name(self.ui.tool));
                }
                // Announce the buffer being viewed when the user switches *into* the
                // Buffers view or cycles to the next buffer (mirrors the material-
                // mode toast above).
                let buffers_now = self.ui.debug.active_material == ActiveMaterial::Buffers;
                let entered_buffers =
                    buffers_now && prev_active_material != ActiveMaterial::Buffers;
                let cycled_buffer = buffers_now && self.ui.debug.buffer_view != prev_buffer_view;
                if entered_buffers || cycled_buffer {
                    notifications.mode(keys::app_notifications::buffer_mode(
                        review_ui::buffer_view_name(self.ui.debug.buffer_view),
                    ));
                }
                // The notice column paints on the egui Foreground layer, above
                // the chrome. It takes the side panels' widths — measured by
                // `draw_overlay` a few lines up — so it centres on the free
                // viewport rather than on the window.
                notifications.show(ui.ctx(), self.ui.chrome_insets);
            });

            egui_state.handle_platform_output(window, full_output.platform_output.clone());
            (full_output, ui_output)
        };
        Some((full_output, ui_output))
    }

    /// Decide when the next frame should be drawn (invariant 6): paced to the
    /// display while something is moving, at egui's own deadline while it waits
    /// on a timer, and not at all while everything is idle.
    fn schedule_next_frame(&mut self, full_output: &egui::FullOutput) {
        // Decide when the next frame should be drawn. Continuous motion — a live
        // camera transition, or egui asking to "repaint immediately" (zero delay)
        // — is paced to the monitor's refresh interval so the viewer never renders
        // faster than the display can show it. (We don't leave that to the
        // swapchain: a vsynced present only blocks once its queue of frames is full
        // — inside `Present` on D3D11, at `nextDrawable` on Metal — so on its own it
        // would let a burst of redraws run frames ahead of the display.) A finite
        // egui delay (e.g. a tooltip timer) schedules a single future wake-up, and
        // an infinite delay means everything is idle, so we wait for the next event.
        let repaint_delay = full_output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map_or(Duration::MAX, |output| output.repaint_delay);
        let camera_animating = self
            .renderer
            .as_ref()
            .is_some_and(Renderer::is_camera_animating);
        // A playing clip keeps pacing frames until it pauses or stops.
        let anim_playing = self.animation_playing();
        // A held flycam key is a live interaction (invariant 6): keep pacing
        // frames so movement is continuous, and stop the moment it is let go.
        let flying = self.flycam_active();
        // Pump startup warmup frames until the deferred GPU-resource
        // build drains, so the scene pipelines + GTAO pass compile behind
        // the already-shown grid. Paced like the other continuous-redraw sources.
        let warming_up = self.redraw.warmup_frames > 0;
        self.redraw.warmup_frames = self.redraw.warmup_frames.saturating_sub(1);
        self.redraw.repaint_at = if repaint_delay.is_zero()
            || camera_animating
            || anim_playing
            || flying
            || warming_up
        {
            let frame_start = self.redraw.last_render_instant.unwrap_or_else(Instant::now);
            Some(frame_start + self.redraw.refresh_interval)
        } else if repaint_delay == Duration::MAX {
            None
        } else {
            Instant::now().checked_add(repaint_delay)
        };
    }

    /// Record and present the frame: resolve what the viewport shows, have the
    /// renderer draw it, paint the chrome over it, present, and report any GPU
    /// fault. Returns when the CPU side of the frame ended (for the gate), or `None`
    /// when there was nothing to draw into.
    fn paint(
        &mut self,
        mut full_output: egui::FullOutput,
        egui_ctx: &egui::Context,
        gate_active: bool,
        vsync: bool,
    ) -> Option<Option<Instant>> {
        // Banked before anything below can return: egui hands each texture
        // change over once, and a frame that ends early must not take it along.
        self.undelivered_textures
            .bank(std::mem::take(&mut full_output.textures_delta));
        let ppp = full_output.pixels_per_point;
        let inputs = self.scene_inputs(ppp);
        let contents = self.viewport_contents(ppp);
        let scene = inputs.frame(&self.animation, &self.audit.highlight);

        let renderer = self.renderer.as_mut()?;
        let gpu = self.gpu.as_mut()?;
        let egui_renderer = self.egui_renderer.as_mut()?;

        // GPU faults hit while painting. Collected rather than reported inline:
        // `gpu` and `egui_renderer` are borrowed out of `self` for the whole block,
        // so the reporter — which needs all of `self` — runs once it closes. An
        // empty `Vec` allocates nothing, so a clean frame pays for none of this.
        let mut faults: Vec<GpuFault> = Vec::new();
        let painted = 'frame: {
            let _z = prof::zone!("Paint + Present");
            // Acquire this frame's backbuffer. `None` means there is nothing to draw
            // into — a minimized window, or a drawable that was not ready — so the
            // frame is skipped rather than drawn into nothing. Its texture changes
            // stay banked for the next frame that does draw.
            let mut frame = match gpu.begin_frame() {
                Ok(frame) => frame?,
                Err(error) => {
                    faults.push(match error {
                        GpuError::DeviceLost { reason } => GpuFault::DeviceLost { reason },
                        other => GpuFault::Scene(other),
                    });
                    break 'frame None;
                }
            };

            if let Err(err) =
                draw_viewport(renderer, &mut frame, &scene, contents, self.opt.as_ref())
            {
                faults.push(GpuFault::Scene(err));
            }
            let refused = renderer.take_refused_textures();
            if !refused.is_empty() {
                faults.push(GpuFault::Textures(refused));
            }

            // Ambient occlusion averages frames whenever the view holds still, and
            // asks for one more until it has converged (~0.4 s at 60 Hz, then it
            // stops on its own). This is a continuous-redraw source like a camera
            // transition, but it cannot join those in `schedule_next_frame`: that
            // runs before the render, so it would read the state from *before* this
            // frame reset the average — and a one-off redraw, like the frame after a
            // slider tick, would never schedule the follow-up that converges it.
            // Requesting here routes it through the same coalescing path input events
            // use, so it is paced to the refresh rate exactly as those are.
            if renderer.is_ao_converging() {
                self.redraw.requested = true;
            }

            // Tessellate the chrome and upload its geometry + texture deltas — this
            // frame's and any a refused frame left owed. Outside any pass on
            // purpose: both are resource updates sokol forbids inside one.
            if let Err(err) = egui_renderer.prepare(
                egui_ctx,
                full_output.shapes,
                self.undelivered_textures.take(),
                ppp,
                frame.size(),
            ) {
                faults.push(GpuFault::Ui(err));
            }

            // The one swapchain pass: it owns the clear, replays whatever the
            // renderer composited, and then the chrome paints over that.
            frame.begin_swapchain_pass();
            egui_renderer.paint(&frame, ppp);
            // The CPU half of the gate's frame figure ends here: everything after
            // this is the present itself.
            let before_present = gate_active.then(Instant::now);
            if let PresentStatus::DeviceLost { reason } = frame.finish(vsync) {
                faults.push(GpuFault::DeviceLost { reason });
            }
            // After the frame: a texture egui freed may still have been drawn from it.
            egui_renderer.free_textures();
            Some(before_present)
        };
        for fault in faults {
            self.report_gpu_fault(&fault);
        }
        painted
    }

    /// Everything the scene is drawn from that has to be worked out, or copied,
    /// before the renderer is borrowed.
    fn scene_inputs(&mut self, ppp: f32) -> SceneInputs {
        SceneInputs {
            model: Arc::clone(&self.scene.model),
            model_revision: self.scene.revision,
            look: self.ui.scene_look(),
            selection: self.ui.selection_view(),
            hidden_meshes: self.surface_hidden_nodes(),
            wire_meshes: self.wire_mesh_nodes(),
            selected_bones: self.ui.selected_bone_nodes(),
            selected_nodes: self.ui.selected_node_set(),
            hover: self.ui.hover,
            shows_pose: self.ui.mode.shows_pose(),
            shows_findings: self.ui.shown_diagnostic() == Some(DiagnosticView::Issues),
            shown_paths: self.shown_animation_paths(),
            curve_style: self.ui.curves.style(),
            scene_bounds: self.ui.bounds,
            pixels_per_point: ppp,
        }
    }

    /// What the active workspace fills the viewport with.
    fn viewport_contents(&mut self, ppp: f32) -> ViewportContents {
        let ui = &self.ui;
        let uv_background = tex_background(ui.uv_background, ppp);
        match ui.mode {
            WorkspaceMode::ThreeD => ViewportContents::Scene,
            WorkspaceMode::Aud if ui.aud.split() && !self.audit.highlight.is_empty() => {
                ViewportContents::AudSplit {
                    uv: UvLayout {
                        channel: self.audit_uv_channel(),
                        shading: UvShadingMode::Wire,
                        background: uv_background,
                        nodes: self.audit_focus_nodes(),
                        texture: None,
                    },
                    area: self.scene_area(ppp),
                }
            }
            WorkspaceMode::Aud => ViewportContents::Scene,
            WorkspaceMode::Opt => ViewportContents::Opt {
                view: match ui.opt.layout {
                    OptLayout::Split => OptView::Split,
                    OptLayout::Uv => OptView::Uv,
                    OptLayout::Overlay => OptView::Overlay {
                        ghost: ui.opt.ghost_style.into(),
                        swap: ui.opt.side == ComparisonSide::Source,
                        // The chrome owns the ghost's colour (invariant 8) and shows
                        // the same one in the overlay legend; the renderer decides
                        // its alpha.
                        tint: {
                            let [r, g, b, _] = theme::color32_to_rgba(theme::color::GHOST_XRAY);
                            [r, g, b]
                        },
                    },
                },
                uv: (ui.opt.layout == OptLayout::Uv).then(|| UvLayout {
                    channel: ui.opt.shown_uv_set(ui.uv_checker.uv_channel),
                    shading: ui.uv_shading_mode,
                    background: uv_background,
                    nodes: Vec::new(),
                    texture: None,
                }),
                area: self.scene_area(ppp),
                level: ui.opt.active_lod,
                revision: self.opt_processed_revision(),
            },
            WorkspaceMode::Uv => ViewportContents::Uv(UvLayout {
                channel: ui.uv_view_channel,
                shading: ui.uv_shading_mode,
                background: uv_background,
                // The Outliner's mesh/group selection, or every visible node when
                // there is none.
                nodes: ui.uv_scope_nodes(),
                // The texture picked in the Textures tab, drawn behind the layout
                // until another is picked or `Esc` clears it.
                texture: ui
                    .uv_texture
                    .as_ref()
                    .and_then(|path| ui.texture_pool.iter().find(|entry| &entry.path == path))
                    .map(|entry| (entry.path.clone(), Arc::clone(&entry.image))),
            }),
            WorkspaceMode::Texture => {
                let (image, background) = self.build_texture_draw(ppp);
                ViewportContents::Texture { image, background }
            }
        }
    }

    /// The chrome-free area, for the views that divide it, in physical pixels. The
    /// UI measures it in points while it lays itself out; before the first time it
    /// has, the whole backbuffer stands in.
    fn scene_area(&self, ppp: f32) -> SceneViewport {
        let size = self.gpu.as_ref().map_or((0, 0), Gpu::size);
        self.ui
            .scene_viewport
            .map(|rect| scene_viewport_px(rect, ppp, size))
            .unwrap_or_else(|| SceneViewport::full(size))
    }

    /// Report a GPU fault: on screen and in the log the first time it is said, down
    /// the prof channel every time after. A wedged device fails again on every
    /// frame, and a line a frame would fill the day's log with one sentence. A
    /// fault that says something else is news of its own, though: an icon the
    /// device refused must not hide that the scene stopped drawing an hour later.
    /// The card logs itself, which is how the report reaches the log.
    ///
    /// A lost device is the end of the session: nothing can be drawn any more, a card
    /// included. The viewer closes the way Exit does, saving what it keeps, and `main`
    /// says why in a native box once the event loop is done (D9).
    fn report_gpu_fault(&mut self, fault: &GpuFault) {
        let message = fault.message();
        // The notice slot this kind of fault is told in, so a device that fails in a
        // new way each frame rewrites one card rather than filling the column.
        let slot = match fault {
            GpuFault::Scene(_) => "gpu-scene",
            GpuFault::Ui(_) => "gpu-ui",
            GpuFault::DeviceLost { .. } => {
                if self.device_lost.is_none() {
                    log::error!("{message}");
                    self.device_lost = Some(message);
                    self.exit_requested = true;
                }
                return;
            }
            // A card of its own every time: the renderer names each texture once, so
            // this one is about files no other card has.
            GpuFault::Textures(paths) => {
                let files = paths.iter().map(|path| file_label(path)).collect();
                self.notifications
                    .report(NoticeKind::Warning, message, files);
                return;
            }
        };
        if self.gpu_faults.contains(&message) {
            prof::msg(&message);
            return;
        }
        self.notifications.error_keyed(slot, message.clone());
        self.gpu_faults.insert(message);
    }

    /// Resolve the Tex viewport's draw inputs from the live UI state: the
    /// background fill, plus — when a texture is selected and the canvas has been laid
    /// out — the image placed by the canvas center + pan/zoom (egui points → physical
    /// pixels via `ppp`). The UI emits only plain values (invariant 2); `app` owns the
    /// pool and resolves placement here.
    fn build_texture_draw(&self, ppp: f32) -> (Option<TexImage>, TexBackground) {
        let background = tex_background(self.ui.texture_view.background, ppp);

        let view = &self.ui.texture_view;
        let (Some(canvas), Some(entry)) = (
            self.ui.texture_canvas,
            self.ui.texture_pool.get(view.selected),
        ) else {
            return (None, background);
        };

        // The image is centered at the canvas center + pan, sized by the zoom (image
        // texels → points). The shader discards fragments outside this rect, so the
        // background shows around it.
        let image = &entry.image;
        let img_px = egui::vec2(image.width.max(1) as f32, image.height.max(1) as f32);
        let size_pts = img_px * view.zoom;
        let center = canvas.center() + view.pan;
        let min_pts = center - size_pts * 0.5;
        let tex_image = TexImage {
            path: entry.path.clone(),
            image: Arc::clone(&entry.image),
            channel: view.channel.shader_index(),
            min_px: [min_pts.x * ppp, min_pts.y * ppp],
            size_px: [size_pts.x * ppp, size_pts.y * ppp],
        };
        (Some(tex_image), background)
    }
}

/// What the scene is drawn from, owned, so it outlives the borrow the renderer takes
/// of [`App`]. The pose, the curves and the findings highlight are not copied: they
/// join it from where they live, in [`Self::frame`].
struct SceneInputs {
    model: Arc<ModelData>,
    model_revision: u64,
    look: SceneLook,
    selection: SelectionView,
    hidden_meshes: Vec<u32>,
    wire_meshes: Vec<u32>,
    selected_bones: Vec<u32>,
    selected_nodes: Vec<u32>,
    hover: Option<HoverTarget>,
    /// Whether the model is drawn posed. Opt compares static geometry and
    /// deliberately shows the bind pose.
    shows_pose: bool,
    /// Whether a focused finding's offenders are tinted: only in the Issues view. A
    /// density or overdraw view is itself the picture of the finding, and a severity
    /// tint over it would misread as part of its ramp.
    shows_findings: bool,
    /// Which of the sampled animation curves are drawn, and how.
    shown_paths: Vec<u32>,
    curve_style: TrajectoryStyle,
    scene_bounds: Option<Bounds>,
    pixels_per_point: f32,
}

impl SceneInputs {
    fn frame<'a>(
        &'a self,
        animation: &'a AnimationSubsystem,
        highlight: &'a AuditHighlight,
    ) -> SceneFrame<'a> {
        // The skeleton overlay decides whether a click would take a bone or a mesh
        // part, so only one of the two is ever hovered.
        let (hover, hover_bone) = match self.hover {
            Some(HoverTarget::Node(node)) => (Some(node as u32), None),
            Some(HoverTarget::Bone(bone)) => (None, Some(bone as u32)),
            None => (None, None),
        };
        SceneFrame {
            selection: self.selection,
            hidden_meshes: &self.hidden_meshes,
            wire_meshes: &self.wire_meshes,
            selected_bones: &self.selected_bones,
            selected_nodes: &self.selected_nodes,
            hover,
            hover_bone,
            pose: (self.shows_pose && animation.active).then_some(&animation.deform),
            pose_revision: animation.pose_revision,
            scene_bounds: self.scene_bounds,
            pixels_per_point: self.pixels_per_point,
            audit: (self.shows_findings && !highlight.is_empty()).then(|| audit_overlay(highlight)),
            // They exist only where the pose is drawn (`sync_animation_paths` drops
            // them elsewhere).
            trajectories: animation.paths.as_ref().map(|sampled| TrajectoryOverlay {
                revision: animation.paths_revision,
                paths: &sampled.paths,
                shown: &self.shown_paths,
                style: self.curve_style,
            }),
            ..SceneFrame::new(&self.model, self.model_revision, &self.look)
        }
    }
}

/// The focused finding's offenders as the renderer draws them, borrowed from the
/// highlight `app` resolved.
fn audit_overlay(highlight: &AuditHighlight) -> AuditOverlay<'_> {
    let tint = |token: egui::Color32| {
        let [r, g, b, _] = theme::color32_to_rgba(token);
        [r, g, b, theme::color::AUDIT_FILL_OPACITY]
    };
    AuditOverlay {
        revision: highlight.revision,
        fills: highlight.fills.each_ref().map(Vec::as_slice),
        edges: highlight.edges.each_ref().map(Vec::as_slice),
        corner_dots: highlight.corner_dots.each_ref().map(Vec::as_slice),
        point_dots: highlight.point_dots.each_ref().map(Vec::as_slice),
        colors: [
            tint(theme::color::SEVERITY_INFO),
            tint(theme::color::SEVERITY_WARNING),
            tint(theme::color::SEVERITY_ERROR),
        ],
        hidden_alpha: theme::color::AUDIT_HIDDEN_OPACITY,
    }
}

/// What a workspace fills the viewport with.
enum ViewportContents {
    /// The scene alone: the 3D workspace, and Aud unless it is split.
    Scene,
    /// The scene beside the UV set a focused finding is about.
    AudSplit {
        uv: UvLayout,
        area: SceneViewport,
    },
    /// The source compared with the processed mesh.
    Opt {
        view: OptView,
        /// What [`OptView::Uv`] lays out beside the model.
        uv: Option<UvLayout>,
        area: SceneViewport,
        /// The level shown, and the revision it is drawn under once a run has
        /// produced something.
        level: usize,
        revision: Option<u64>,
    },
    Uv(UvLayout),
    Texture {
        image: Option<TexImage>,
        background: TexBackground,
    },
}

/// A UV layout of the model on screen.
struct UvLayout {
    channel: u32,
    shading: UvShadingMode,
    background: TexBackground,
    /// The nodes laid out; every visible one when empty.
    nodes: Vec<u32>,
    /// An image drawn behind it.
    texture: Option<(PathBuf, Arc<DecodedImage>)>,
}

impl UvLayout {
    /// This layout of `scene`'s model, its offenders tinted where the scene's are.
    fn frame<'a>(&'a self, scene: &SceneFrame<'a>) -> UvFrame<'a> {
        UvFrame {
            model: scene.model,
            model_revision: scene.model_revision,
            channel: self.channel,
            shading_mode: self.shading,
            anti_aliasing: scene.look.anti_aliasing,
            background: self.background,
            selected_nodes: &self.nodes,
            hidden_meshes: scene.hidden_meshes,
            texture: self
                .texture
                .as_ref()
                .map(|(path, image)| UvTexture { path, image }),
            pixels_per_point: scene.pixels_per_point,
            audit: scene.audit.map(|overlay| UvAuditOverlay {
                revision: overlay.revision,
                fills: overlay.fills,
                colors: overlay.colors,
            }),
        }
    }
}

/// Have the renderer draw the viewport: it records its offscreen passes now and
/// leaves the composite for the swapchain pass.
fn draw_viewport(
    renderer: &mut Renderer,
    frame: &mut Frame<'_>,
    scene: &SceneFrame<'_>,
    contents: ViewportContents,
    opt: Option<&OptSubsystem>,
) -> GpuResult<()> {
    match contents {
        ViewportContents::Scene => renderer.render_scene(frame, scene),
        ViewportContents::AudSplit { uv, area } => {
            renderer.render_aud_split(frame, scene, &uv.frame(scene), area)
        }
        ViewportContents::Opt {
            view,
            uv,
            area,
            level,
            revision,
        } => {
            // A run in flight publishes the level on screen as it improves it, and
            // that is what is drawn until the run lands - so a rebuild or an unwrap
            // is watched settling rather than waited out.
            let processed = opt
                .and_then(|opt| opt.level_model(level))
                .zip(revision)
                .map(|(model, revision)| ProcessedModelRef { model, revision });
            // The layout is of the mesh the 3D half shows.
            let shown = processed.map_or(*scene, |processed| {
                scene.with_model(processed.model, processed.revision)
            });
            // Read out before the call: the arguments are evaluated after the
            // `&mut renderer` receiver is borrowed.
            let (source_camera, processed_camera) = (renderer.camera, renderer.opt_camera);
            renderer.render_opt_scene(
                frame,
                &OptSceneFrame {
                    base: *scene,
                    processed,
                    viewport: area,
                    view,
                    source_camera,
                    processed_camera,
                    uv: uv.as_ref().map(|uv| uv.frame(&shown)),
                },
            )
        }
        ViewportContents::Uv(uv) => renderer.render_uv_scene(frame, &uv.frame(scene)),
        ViewportContents::Texture { image, background } => {
            renderer.render_texture(frame, image, background, scene.model_revision)
        }
    }
}

/// The renderer's form of a Tex / UV background fill: the checker's cell (the UI
/// theme's, in points) scaled to physical pixels by `ppp`.
fn tex_background(background: TextureBackground, ppp: f32) -> TexBackground {
    match background {
        TextureBackground::Black => TexBackground::Black,
        TextureBackground::White => TexBackground::White,
        TextureBackground::Grey => TexBackground::Grey,
        TextureBackground::Checker => TexBackground::Checker {
            cell_px: theme::size::TEXTURE_CHECKER_CELL * ppp,
        },
    }
}

/// Convert the UI's measured scene area (egui points) into the renderer's
/// physical-pixel [`SceneViewport`], clamped to the backbuffer.
///
/// The clamp is not defensive tidiness: the rect is measured during the egui
/// pass, so a resize landing between that and the draw would otherwise hand the
/// rasterizer a viewport reaching past the backbuffer.
fn scene_viewport_px(rect: egui::Rect, ppp: f32, size: (u32, u32)) -> SceneViewport {
    let (width, height) = size;
    // A degenerate backbuffer — a minimized window — has no rect to clamp into, and
    // the clamps below would have no room to place even a single pixel in. `render`
    // skips those frames before reaching here; this keeps the conversion total
    // rather than a panic waiting for the next caller.
    if width == 0 || height == 0 {
        return SceneViewport {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        };
    }
    let left = (rect.left() * ppp).round().max(0.0) as u32;
    let top = (rect.top() * ppp).round().max(0.0) as u32;
    let right = (rect.right() * ppp).round().max(0.0) as u32;
    let bottom = (rect.bottom() * ppp).round().max(0.0) as u32;
    let x = left.min(width.saturating_sub(1));
    let y = top.min(height.saturating_sub(1));
    SceneViewport {
        x,
        y,
        width: right.clamp(x + 1, width) - x,
        height: bottom.clamp(y + 1, height) - y,
    }
}

impl App {
    fn update_camera_animation(&mut self) {
        let now = Instant::now();
        let delta_seconds = self
            .redraw
            .last_render_instant
            .map_or(0.0, |last| now.duration_since(last).as_secs_f32());
        self.redraw.last_render_instant = Some(now);

        // The viewer redraws on demand, so FPS is only meaningful across
        // consecutive frames (camera animation / interaction). Ignore the long
        // gaps after an idle period and exponentially smooth the live rate.
        if (0.0..0.25).contains(&delta_seconds) && delta_seconds > 0.0 {
            let instant_fps = 1.0 / delta_seconds;
            self.ui.fps = if self.ui.fps > 0.0 {
                self.ui.fps * 0.9 + instant_fps * 0.1
            } else {
                instant_fps
            };
        }

        // Tracy plots (no-op unless `--tracy`): the live smoothed frame rate plus
        // the measured model stats, so they read alongside the timeline.
        prof::plot!("FPS", self.ui.fps);
        prof::plot!("Triangles", self.ui.stats.triangle_count as f64);
        prof::plot!("Draw Calls", self.ui.stats.draw_count as f64);

        // Advance any live camera transition. The follow-up redraw is scheduled
        // by the paced `repaint_at` logic in `render` (which checks
        // `is_camera_animating`), so we don't request one directly here — doing so
        // would bypass the refresh-rate cap.
        //
        // Cap the step: the viewer redraws on demand, so after an idle period
        // `last_render_instant` is stale and the first frame's delta is the whole
        // idle gap. Advancing a transition by that would fast-forward it to the
        // end in one frame (skipping the animation entirely) — most visible on the
        // short 0.1 s WASD orbits, where almost any delta exceeds the duration.
        // One ~30 Hz frame is plenty to keep motion smooth.
        const MAX_ANIMATION_STEP: f32 = 1.0 / 30.0;
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.update_camera_animation(delta_seconds.min(MAX_ANIMATION_STEP));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        GpuFault, SceneInputs, UndeliveredTextures, UvLayout, ViewportContents, scene_viewport_px,
    };
    use crate::App;
    use crate::scene::Scene;
    use review_audit::{
        AuditReport, DiagnosticView, ElementSet, Offender, RangeSet, RuleId, RuleResult, Severity,
        Status, Threshold,
    };
    use review_model::anim;
    use review_render::{GpuError, OptView, SceneFrame};
    use review_ui::{AuditFocus, OptLayout, WorkspaceMode};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Instant;

    /// The words of every notice on screen.
    fn notices(app: &mut App) -> Vec<String> {
        fn collect(shape: &egui::Shape, words: &mut Vec<String>) {
            match shape {
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, words)),
                egui::Shape::Text(text) => words.push(text.galley.text().to_owned()),
                _ => {}
            }
        }
        let ctx = egui::Context::default();
        review_ui::init_style(&ctx);
        let mut words = Vec::new();
        // The first pass sizes the column and draws nothing yet.
        for _ in 0..2 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                app.notifications.show(ui.ctx(), Default::default());
            });
            output.textures_delta.clear();
            words.clear();
            for clipped in &output.shapes {
                collect(&clipped.shape, &mut words);
            }
        }
        words
    }

    /// A fault that repeats is one notice, and a different one after it is
    /// another: the first must not hide the second.
    #[test]
    fn each_different_gpu_fault_is_reported_once() {
        let scene = |detail: &str| GpuFault::Scene(GpuError::Backend(detail.to_owned()));
        let mut app = App::default();
        for _ in 0..3 {
            app.report_gpu_fault(&GpuFault::Ui(GpuError::Backend(
                "no room for an icon".into(),
            )));
        }
        app.report_gpu_fault(&scene("no room for the targets"));
        let shown = notices(&mut app);
        let naming = |detail: &str| shown.iter().filter(|text| text.contains(detail)).count();
        assert_eq!(naming("no room for an icon"), 1, "{shown:?}");
        assert_eq!(naming("no room for the targets"), 1, "{shown:?}");

        // A fault told already is not told again, whatever came between.
        app.notifications = Default::default();
        app.report_gpu_fault(&scene("no room for the targets"));
        assert_eq!(notices(&mut app), Vec::<String>::new());
    }

    /// A model too big for the device is told apart from a device that failed: there is
    /// nothing wrong with the card, and trying again will not help.
    #[test]
    fn a_model_too_big_to_draw_is_said_to_be() {
        let mut app = App::default();
        app.report_gpu_fault(&GpuFault::Scene(GpuError::TooLarge {
            label: "mesh".to_owned(),
            bytes: 3 << 30,
        }));
        let shown = notices(&mut app).join("\n");
        assert!(shown.contains("too big"), "{shown}");
        assert!(shown.contains("3.0 GB"), "{shown}");
    }

    /// A lost device closes the viewer and leaves its reason for `main` to show. No
    /// card says it, since there is nothing left to draw one with.
    #[test]
    fn a_lost_device_closes_the_viewer_with_a_reason() {
        let mut app = App::default();
        app.report_gpu_fault(&GpuFault::Scene(GpuError::Backend("no room".into())));
        assert!(!app.exit_requested, "any other fault leaves it open");

        app.notifications = Default::default();
        app.report_gpu_fault(&GpuFault::DeviceLost { reason: 0x51 });
        // Every later frame fails too, for reasons that say less than the first did.
        app.report_gpu_fault(&GpuFault::DeviceLost { reason: 0x52 });
        assert!(app.exit_requested);
        let reason = app.device_lost.clone().unwrap_or_default();
        assert!(reason.contains("0x51"), "{reason}");
        assert_eq!(notices(&mut app), Vec::<String>::new());
    }

    /// Textures the device refused are named on a card of their own, and the next
    /// model's are named too although the card opens with the same words.
    #[test]
    fn refused_textures_are_named() {
        let mut app = App::default();
        for file in ["hull.png", "deck.png"] {
            app.report_gpu_fault(&GpuFault::Textures(vec![
                PathBuf::from("/models/ship").join(file),
            ]));
        }
        let shown = notices(&mut app);
        for file in ["hull.png", "deck.png"] {
            assert!(shown.iter().any(|text| text == file), "{shown:?}");
        }
    }

    /// The scene the app hands the renderer now.
    fn scene<'a>(app: &'a App, inputs: &'a SceneInputs) -> SceneFrame<'a> {
        inputs.frame(&app.animation, &app.audit.highlight)
    }

    /// Opt compares static geometry, so it draws the model as its buffers hold it.
    /// Everywhere else the model is on screen, it is drawn posed.
    #[test]
    fn only_opt_draws_the_model_unposed() {
        let mut app = App::default();
        app.animation.active = true;
        for (mode, posed) in [
            (WorkspaceMode::ThreeD, true),
            (WorkspaceMode::Aud, true),
            (WorkspaceMode::Opt, false),
        ] {
            app.ui.mode = mode;
            let inputs = app.scene_inputs(1.0);
            assert_eq!(scene(&app, &inputs).pose.is_some(), posed, "{mode:?}");
        }
    }

    /// With no clip on, the viewer stands a skinned model in the pose the render
    /// engine and the file browsers draw it in.
    #[test]
    fn a_skinned_model_opens_in_the_pose_every_host_draws_it_in() {
        let model = review_model::demo_skinned_cube_model();
        let rest = anim::rest_deform(&model).expect("a skinned model is posed at rest");
        let mut app = App {
            scene: Scene::showing(model),
            ..App::default()
        };
        app.tick_animation(Instant::now());
        let inputs = app.scene_inputs(1.0);
        assert_eq!(scene(&app, &inputs).pose, Some(&rest));
    }

    /// A focused UV finding tints its offenders on the model and lays the set its
    /// check reads out beside it, tinted the same. A density or overdraw view is
    /// itself the picture of the finding, so there it does neither.
    #[test]
    fn a_uv_finding_is_shown_on_both_halves_of_the_issues_view_only() {
        let mut app = App {
            scene: Scene::showing(review_model::demo_cube_model()),
            ..App::default()
        };
        app.ui.mode = WorkspaceMode::Aud;
        app.ui.aud.report = Some(Arc::new(AuditReport {
            results: vec![RuleResult {
                rule: RuleId::LightmapOverlap,
                status: Status::Fail,
                severity: Severity::Error,
                measured: None,
                threshold: Threshold::None,
                offenders: vec![Offender::elements(
                    Some(0),
                    ElementSet::Triangles(RangeSet::from_sorted([2, 3])),
                )],
                total: 2,
                truncated: false,
                measure_key: 0,
            }],
            ..AuditReport::default()
        }));
        app.ui.aud.focus = Some(AuditFocus::Rule(RuleId::LightmapOverlap));
        app.sync_audit_highlight();

        app.ui.aud.view = Some(DiagnosticView::Issues);
        let inputs = app.scene_inputs(1.0);
        let ViewportContents::AudSplit { uv, .. } = app.viewport_contents(1.0) else {
            panic!("a UV finding splits the view");
        };
        assert_eq!(uv.channel, 1, "the set the lightmap checks read");
        assert_eq!(uv.nodes, [0]);
        let scene = scene(&app, &inputs);
        let tinted = scene.audit.expect("the offenders are tinted").fills;
        assert_eq!(tinted[Severity::Error.index()], [2, 3]);
        assert_eq!(uv.frame(&scene).audit.map(|tint| tint.fills), Some(tinted));

        for view in [None, Some(DiagnosticView::TexelDensity)] {
            app.ui.aud.view = view;
            let inputs = app.scene_inputs(1.0);
            assert!(self::scene(&app, &inputs).audit.is_none(), "{view:?}");
            assert!(
                matches!(app.viewport_contents(1.0), ViewportContents::Scene),
                "{view:?}"
            );
        }
    }

    /// Opt's UV layout lays out the set the checker on the model beside it is drawn
    /// in; the other layouts have no such half.
    #[test]
    fn opt_lays_out_the_set_its_checker_is_in() {
        let mut app = App::default();
        app.ui.mode = WorkspaceMode::Opt;
        app.ui.opt.uv_set = Some(2);
        let layout = |app: &mut App, layout| -> (OptView, Option<UvLayout>) {
            app.ui.opt.layout = layout;
            match app.viewport_contents(1.0) {
                ViewportContents::Opt { view, uv, .. } => (view, uv),
                _ => panic!("Opt draws its comparison"),
            }
        };
        let (view, uv) = layout(&mut app, OptLayout::Uv);
        assert!(matches!(view, OptView::Uv));
        let uv = uv.expect("the UV view has a layout half");
        assert_eq!(uv.channel, app.ui.scene_look().debug.uv_channel);
        assert_eq!(uv.channel, 2);

        let (view, uv) = layout(&mut app, OptLayout::Split);
        assert!(matches!(view, OptView::Split) && uv.is_none());
    }

    /// A refused frame's texture changes reach the renderer with the next
    /// frame's, merged, rather than being dropped.
    #[test]
    fn a_refused_frames_texture_changes_arrive_with_the_next() {
        let mut owed = UndeliveredTextures::default();
        let mut refused = egui::TexturesDelta::default();
        refused.free(egui::TextureId::Managed(1));
        owed.bank(refused);
        let mut next = egui::TexturesDelta::default();
        next.free(egui::TextureId::Managed(2));
        owed.bank(next);

        let mut delivered = owed.take();
        assert!(delivered.free.contains(&egui::TextureId::Managed(1)));
        assert!(delivered.free.contains(&egui::TextureId::Managed(2)));
        // Applied, as the renderer would.
        delivered.clear();
        assert!(owed.take().is_empty(), "nothing is delivered twice");
    }

    /// Changes still owed at exit are discarded without tripping egui's
    /// debug assertion that every delta was handled.
    #[test]
    fn changes_owed_at_exit_drop_quietly() {
        let mut owed = UndeliveredTextures::default();
        let mut refused = egui::TexturesDelta::default();
        refused.free(egui::TextureId::Managed(1));
        owed.bank(refused);
        drop(owed);
    }

    /// The split's divider has to land in the middle of what the user can see,
    /// so an open side panel must move the rect, not just narrow it.
    #[test]
    fn the_scene_rect_converts_to_pixels_at_scale() {
        let rect = egui::Rect::from_min_max(egui::pos2(100.0, 20.0), egui::pos2(500.0, 300.0));
        let view = scene_viewport_px(rect, 2.0, (1200, 800));
        assert_eq!((view.x, view.y), (200, 40));
        assert_eq!((view.width, view.height), (800, 560));
    }

    /// A minimized window's backbuffer is zero-sized, which is not a rect the
    /// clamps can place a pixel in: the conversion answers with an empty viewport
    /// rather than panicking. `render` skips those frames before they get here.
    #[test]
    fn a_zero_sized_backbuffer_yields_an_empty_viewport() {
        let rect = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1280.0, 720.0));
        let view = scene_viewport_px(rect, 1.0, (0, 0));
        assert_eq!((view.x, view.y), (0, 0));
        assert_eq!((view.width, view.height), (0, 0));
    }

    /// A rect measured before a shrinking resize must not reach past the
    /// backbuffer it is about to be rasterized into.
    #[test]
    fn an_oversized_rect_is_clamped_to_the_backbuffer() {
        let rect = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(4000.0, 3000.0));
        let view = scene_viewport_px(rect, 1.0, (1280, 720));
        assert_eq!((view.x, view.y), (0, 0));
        assert_eq!((view.width, view.height), (1280, 720));
    }
}
