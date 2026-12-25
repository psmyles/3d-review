//! What undoing an edit and opening another model do to each value the interface
//! keeps, decided in one place and held against the code that does it: the undo
//! snapshot (`undo.rs`) and the resets a load runs (`loading`, and each
//! subsystem's own). A value forgotten there says nothing. An edit can then not
//! be undone, or a choice made about one model is applied to the next.
//!
//! [`rules`] takes the state apart without a `..`, so a new value does not
//! compile until it has a rule, and both tests refuse one that [`touch`] leaves
//! as it was. What is remembered between sessions is decided where it is written,
//! in `review_ui`'s `state/remembered.rs`.

use std::fmt::Debug;
use std::mem::take;
use std::sync::Arc;

use review_audit::{AuditProfile, AuditReport, DiagnosticView, Engine, RuleId};
use review_model::{AttachedAnimation, Bounds, ClipId};
use review_optimize::OpKind;
use review_render::{
    ActiveMaterial, DecodedImage, MaterialSnapshot, MaterialState, ShadingMode, UvShadingMode,
    ViewportBackground,
};
use review_ui::{
    AnimationUiState, AudGrouping, AudUiState, AuditFocus, ChromeInsets, ComparisonSide,
    GhostStyle, HoverTarget, OptLayout, OptResultView, OptUiState, PlaybackSpeed, SavedFile,
    Selection, StackItem, TexViewRequest, TextureBackground, TexturePoolEntry, UiState,
    ViewportTool, WorkspaceMode,
};

use crate::App;
use crate::test_scene::{Paint, Part, TestScene, viewer};

/// What happens to one value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rule {
    /// An edit, whatever model it was made over: undone, and kept by a load.
    Edit,
    /// An edit to the model on screen: undone, and gone with that model.
    ModelEdit,
    /// About the model on screen but no edit to it: a load starts it over.
    Model,
    /// How the viewer is set up: neither touches it.
    Setup,
    /// Moved by both, in a way of its own that is tested where it is written.
    Own,
}

/// Every value in `state`: its rule, its name and what it holds.
fn rules(state: &UiState) -> Vec<(Rule, &'static str, String)> {
    let mut found = Vec::new();
    macro_rules! are {
        ($rule:ident: $($value:ident)+) => {
            $(found.push((Rule::$rule, stringify!($value), shown($value)));)+
        };
    }

    let UiState {
        mode,
        debug,
        shading_mode,
        projection_mode,
        camera,
        show_grid,
        show_axis_gizmo,
        show_colliders,
        show_stats,
        panels_open,
        opt,
        aud,
        uv_checker,
        uv_sets,
        uv_view_channel,
        uv_shading_mode,
        uv_background,
        uv_texture,
        texture_view,
        texture_canvas,
        scene_viewport,
        chrome_insets,
        wireframe,
        colliders,
        bounding_box,
        face_normals,
        vertex_normals,
        uv_seams,
        skeleton,
        curves,
        vertex_colors,
        anti_aliasing,
        capabilities,
        environment,
        gtao,
        tonemap,
        viewport_background,
        stats,
        materials_snapshot,
        texture_pool,
        material_revision,
        tool,
        hover,
        selection,
        solo,
        // Its tabs and its list-or-tree choice stay; the rest goes with the model
        // (`UiState::reset_skeletal_state`). All of it is `review_ui`'s own.
        outliner: _,
        animation,
        help,
        about,
        log,
        selected_bones,
        selected_nodes,
        row_anchor,
        has_bones,
        has_skin,
        has_colliders,
        hidden_meshes,
        side_panels_open,
        bounds,
        attached_animations,
        clip_bounds,
        caches,
        fps,
        remember_settings,
        tracy_profiler,
        reload_changed_files,
        recent_files,
    } = state;
    are!(ModelEdit: selection selected_bones selected_nodes row_anchor solo hidden_meshes
        materials_snapshot texture_pool);
    are!(Model: tool hover uv_sets uv_view_channel uv_texture stats bounds has_bones has_skin
        attached_animations clip_bounds caches);
    are!(Setup: mode shading_mode projection_mode camera show_grid show_axis_gizmo show_colliders
        show_stats panels_open uv_shading_mode uv_background texture_canvas scene_viewport
        chrome_insets wireframe colliders bounding_box face_normals vertex_normals skeleton curves
        vertex_colors anti_aliasing capabilities environment gtao tonemap viewport_background help
        about log has_colliders side_panels_open fps remember_settings tracy_profiler
        reload_changed_files);
    are!(Own: material_revision recent_files);

    // The panels' own settings stay; the UV set each one points at does not.
    let mut uv_checker = uv_checker.clone();
    let uv_checker_channel = &take(&mut uv_checker.uv_channel);
    let mut uv_seams = uv_seams.clone();
    let uv_seams_channel = &take(&mut uv_seams.uv_channel);
    let (uv_checker, uv_seams) = (&uv_checker, &uv_seams);
    are!(Setup: uv_checker uv_seams);
    are!(Model: uv_checker_channel uv_seams_channel);

    // The skeleton's switch goes with its button, on a model without bones.
    let mut debug = *debug;
    let show_skeleton = &take(&mut debug.show_skeleton);
    let debug = &debug;
    are!(Setup: debug);
    are!(Model: show_skeleton);

    let mut texture_view = texture_view.clone();
    let texture_selected = &take(&mut texture_view.selected);
    let texture_inspected = &take(&mut texture_view.inspected);
    let texture_view = &texture_view;
    are!(Setup: texture_view);
    are!(Model: texture_selected texture_inspected);

    let AnimationUiState {
        selected_clip,
        playing,
        looping,
        speed,
        time,
        has_clips,
        show_curves,
    } = animation;
    are!(Model: selected_clip playing looping speed time has_clips show_curves);

    let OptUiState {
        stack,
        stack_revision,
        saved,
        selected,
        active_lod,
        lod_pinned,
        layout,
        camera_sync,
        ghost_style,
        side,
        result,
        processing,
        uv_set,
    } = opt;
    are!(Edit: stack);
    are!(Own: stack_revision);
    are!(Model: active_lod lod_pinned result processing uv_set);
    are!(Setup: saved selected layout camera_sync ghost_style side);

    let AudUiState {
        profile,
        profile_revision,
        saved,
        engine_question,
        report,
        running,
        focus,
        profile_open,
        view,
        grouping,
        show_passed,
        // The objects folded or unfolded by hand go with the model and the checks
        // stay (`AudUiState::reset_for_new_model`).
        toggled: _,
    } = aud;
    are!(Edit: profile);
    are!(Own: profile_revision);
    are!(Model: report running focus view);
    are!(Setup: saved engine_question profile_open grouping show_passed);
    found
}

fn shown(value: &impl Debug) -> String {
    format!("{value:?}")
}

/// Give every value but the [`Rule::Own`] ones another than it has with a model
/// just opened.
fn touch(ui: &mut UiState) {
    ui.mode = WorkspaceMode::Uv;
    ui.debug.active_material = ActiveMaterial::VertexColors;
    ui.debug.show_skeleton = true;
    ui.shading_mode = ShadingMode::Unlit;
    ui.restore_remembered_option("workspace.projection", "orthographic");
    ui.camera.fov_degrees += 1.0;
    ui.show_grid = false;
    ui.show_axis_gizmo = false;
    ui.show_colliders = false;
    ui.show_stats = false;
    ui.show_collider_options();
    ui.uv_checker.tiling += 1;
    ui.uv_checker.uv_channel = 1;
    ui.uv_sets.push("Lightmap".into());
    ui.uv_view_channel = 1;
    ui.uv_shading_mode = UvShadingMode::Islands;
    ui.uv_background = TextureBackground::White;
    ui.uv_texture = Some("wood.png".into());
    ui.texture_view.selected = 1;
    ui.texture_view.inspected = true;
    ui.texture_view.request = Some(TexViewRequest::Fit);
    ui.texture_canvas = Some(egui::Rect::ZERO);
    ui.scene_viewport = Some(egui::Rect::ZERO);
    ui.chrome_insets = ChromeInsets {
        left: 1.0,
        right: 1.0,
    };
    ui.wireframe.width += 1.0;
    ui.colliders.names.push("COL_*".into());
    ui.restore_remembered_option("bounding_box.scope", "visible_only");
    ui.face_normals.length += 1.0;
    ui.vertex_normals.length += 1.0;
    ui.uv_seams.color = egui::Color32::TRANSPARENT;
    ui.uv_seams.uv_channel = 1;
    ui.skeleton.scale += 1.0;
    ui.curves.width += 1.0;
    ui.vertex_colors.index_channel += 1;
    ui.anti_aliasing.enabled ^= true;
    ui.capabilities.overdraw ^= true;
    ui.environment.intensity += 1.0;
    ui.gtao.radius += 1.0;
    ui.tonemap.enabled ^= true;
    ui.viewport_background = ViewportBackground::White;
    ui.stats.polygon_count += 1;
    ui.materials_snapshot.push(MaterialSnapshot {
        name: "Glass".into(),
        state: MaterialState::default(),
    });
    ui.texture_pool.push(TexturePoolEntry {
        path: "wood.png".into(),
        image: Arc::new(DecodedImage {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
            rgba_linear: None,
            source_channels: 4,
            source_bit_depth: 8,
            source_format: "test",
            mips: Default::default(),
        }),
        file_size: 4,
    });
    ui.tool = ViewportTool::Select;
    ui.hover = Some(HoverTarget::Node(0));
    ui.selection = Selection::Node(0);
    ui.selected_nodes = vec![0];
    ui.selected_bones = vec![0];
    ui.row_anchor = Some(0);
    ui.solo = true;
    ui.hidden_meshes.insert(0);
    ui.help.open = true;
    ui.about.open = true;
    ui.log.open = true;
    ui.has_bones = true;
    ui.has_skin = true;
    ui.has_colliders = true;
    ui.side_panels_open = false;
    ui.bounds = Some(Bounds::EMPTY);
    ui.attached_animations
        .push(Arc::new(AttachedAnimation::default()));
    ui.clip_bounds.push(vec![None]);
    ui.set_mesh_group_stats(Vec::new());
    ui.fps += 1.0;
    ui.remember_settings = true;
    ui.tracy_profiler = true;
    ui.reload_changed_files = false;

    ui.animation = AnimationUiState {
        selected_clip: Some(ClipId { file: 0, clip: 0 }),
        playing: true,
        looping: false,
        speed: PlaybackSpeed::Double,
        time: 1.0,
        has_clips: true,
        show_curves: true,
    };

    add_operation(ui);
    let opt = &mut ui.opt;
    opt.saved = Some(SavedFile::new("game.json".into(), Arc::clone(&opt.stack)));
    opt.selected = Some(StackItem::Op(opt.stack.ops[0].id));
    opt.active_lod = 1;
    opt.lod_pinned = true;
    opt.layout = OptLayout::Uv;
    opt.camera_sync = false;
    opt.ghost_style = GhostStyle::Wireframe;
    opt.side = ComparisonSide::Source;
    opt.result = Some(OptResultView::default());
    opt.processing = true;
    opt.uv_set = Some(1);

    let aud = &mut ui.aud;
    aud.set_profile(Arc::new(AuditProfile::builtin(Engine::Unreal)));
    aud.saved = Some(SavedFile::new("game.json".into(), Arc::clone(&aud.profile)));
    aud.engine_question = Some(Engine::Unity);
    aud.report = Some(Arc::new(AuditReport::default()));
    aud.running = true;
    aud.focus = Some(AuditFocus::Rule(RuleId::NonManifoldEdges));
    aud.profile_open = true;
    aud.view = Some(DiagnosticView::TexelDensity);
    aud.grouping = AudGrouping::ByObject;
    aud.show_passed = true;
}

/// The viewer with a model of one part, `name`, open in it, and one operation in
/// the stack.
fn showing(scene: &TestScene, name: &'static str) -> App {
    let mut app = viewer();
    open(scene, name, &mut app);
    add_operation(&mut app.ui);
    app.observe_edit_state();
    app
}

fn add_operation(ui: &mut UiState) {
    ui.opt.edit_stack(|stack| {
        stack.push_op(OpKind::ALL[0]());
    });
}

fn open(scene: &TestScene, name: &'static str, app: &mut App) {
    scene.export(
        &[Part(name, None, "Wood")],
        &[Paint("Wood", [0.5; 3], None)],
    );
    scene.open_in(app);
}

/// Check that each value of `after` the test's `goes` picks by its rule is as
/// `started_over` has it, and that every other is still the `touched` one.
fn check(
    after: &UiState,
    goes: impl Fn(Rule) -> bool,
    started_over: &UiState,
    [before, touched]: [&UiState; 2],
) {
    let (before, touched) = (rules(before), rules(touched));
    let started_over = rules(started_over);
    let mut wrong = Vec::new();
    for (index, (rule, name, holds)) in rules(after).into_iter().enumerate() {
        let touched = &touched[index].2;
        if rule == Rule::Own {
            continue;
        }
        if *touched == before[index].2 {
            wrong.push(format!("`touch` leaves {name} as it was"));
        } else if goes(rule) && holds != started_over[index].2 {
            wrong.push(format!("{name} is still {holds}"));
        } else if !goes(rule) && holds != *touched {
            wrong.push(format!("{name} was lost, and is now {holds}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn undo_takes_back_every_edit_and_nothing_else() {
    let scene = TestScene::new("rules_undo");
    let mut app = showing(&scene, "Body");
    let before = app.ui.clone();
    touch(&mut app.ui);
    let touched = app.ui.clone();
    app.undo();
    let is_edit = |rule| matches!(rule, Rule::Edit | Rule::ModelEdit);
    check(&app.ui, is_edit, &before, [&before, &touched]);

    // And redo makes them again, except what only mirrors the model's own data.
    app.redo();
    assert_eq!(app.ui.selection, touched.selection);
    assert_eq!(app.ui.hidden_meshes, touched.hidden_meshes);
    assert_eq!(app.ui.opt.stack, touched.opt.stack);
}

/// The new model is shown as a viewer that never had the old one open shows it.
#[test]
fn another_model_starts_over_what_was_about_the_last_one() {
    let (first, second) = (
        TestScene::new("rules_first"),
        TestScene::new("rules_second"),
    );
    let mut app = showing(&first, "Body");
    let before = app.ui.clone();
    touch(&mut app.ui);
    let touched = app.ui.clone();
    open(&second, "Crate", &mut app);
    let fresh = showing(&second, "Crate");
    let of_the_model = |rule| matches!(rule, Rule::Model | Rule::ModelEdit);
    check(&app.ui, of_the_model, &fresh.ui, [&before, &touched]);
}
