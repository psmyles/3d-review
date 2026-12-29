# Architecture

How 3D Review is put together, and the rules that keep it that way. The
[README](../README.md) covers what the program does and how to build it; this
file covers why the code is shaped the way it is. [GOTCHAS.md](GOTCHAS.md)
collects the traps that have already cost someone a day.

---

## Contents

- [Data flow](#data-flow)
- [Crate map](#crate-map)
- [Invariants](#invariants)
- [Settled decisions](#settled-decisions)
- [Platform decisions](#platform-decisions)

---

## Data flow

Data and commands each flow one way.

```
input / file drop
      ↓
    app  ──→  import  ──→  model  ──→  render  ──→  GPU
      │       (FBX →       (shared    (cameras,
      │       ModelData)   Arc)       resources, passes)
      │                                    ↓
      │                          app opens the frame, the renderer
      │                          records its passes and composites,
      │                          then ui paints its chrome over it
      │                          in the same swapchain pass
      ↑                                    │
      └──────────  UiOutput intents  ──────┘
```

`app` is the only coordinator. It owns the event loop, the redraw timing and
every piece of mutable session state; it drives `import`, hands the resulting
`ModelData` to `render`, and applies the intents `ui` emits. `render` and `model`
never depend on `ui` or `app`.

The Opt workspace branches off at `model`: `optimize` turns a `ModelData` plus an
operation stack into one `ModelData` per LOD level on a worker thread, and those
go back through the same `render` path as the source mesh.

**Model revisions must be unique across every mesh the renderer is handed**, not
merely increasing within one. `SceneGpu` keys its mesh-buffer cache on the
revision alone, so two different meshes sharing a number leaves one of them stale
on screen. `app` issues them all from one counter (`App::next_model_revision`):
the source mesh and each processed Opt level.

---

## Crate map

The boundaries carry real weight — see [Invariants](#invariants) 2,
9 and 10.

### `app` — `review-app`

The winit `ApplicationHandler`, the event loop, and the only place renderer state
is mutated. Fully safe (`#![forbid(unsafe_code)]`), with no platform GPU
dependency: `Gpu::attach` reads the window's raw handle itself.

One `impl App` block per concern, one file each:

| File | Concern |
| --- | --- |
| `main.rs` | `fn main`, the `App` struct, the `ApplicationHandler` impl, window + GPU startup — and nothing else |
| `events.rs` | `UserEvent`: the cross-module message bus every worker posts back through, and `App::handle_event`, which hands each to whatever owns its concern |
| `jobs.rs` | The work with a Working card: starting it, its card, its Cancel |
| `redraw.rs` | Redraw pacing — `RedrawScheduler` and the `about_to_wait` body that drives it |
| `frame.rs` | One frame, start to finish: the egui pass, when the next one is due, and `paint` - what the scene is drawn from (`SceneInputs`), what the workspace fills the viewport with (`ViewportContents`), and handing both to the renderer. Also the camera-animation tick and the GPU fault reports |
| `input.rs` | Pointer / scroll (a wheel zooms, two fingers pan) / resize / pinch routing, the camera each gesture moves (`camera_at`, the view it was made in), the framing area (`sync_framing_area`, every frame from the chrome just laid out) |
| `pointer.rs` | What the pointer is doing: where it is, and the button held on it as a click, a double-click or a `Drag`, which keeps the camera it was started on |
| `shortcuts.rs` | Keyboard dispatch. The keys that work alone are `ui`'s `shortcut` constants, which the tooltips name too. A key press is a shortcut unless the interface needs it (`ui`'s `keyboard_use`): while a text field is typed into, none is; while another control has the focus or a menu is open, all but `Space`, `Enter` and `Esc` are |
| `flycam.rs` | The RMB-held WASD/QE flycam: held-key direction bits, integrated once per frame |
| `loading/` | The load funnel. `mod.rs`: every way of opening files (drop, Ctrl+O, File > Add Animations, Open Recent, double-click, CLI/file association) as a request with an intent — new session, attach, or drop — and the queue that parses one request at a time; `parse.rs`: a request's files parsed in parallel on a worker, one loading card for all of them; `classify.rs`: the pure rules deciding which file is the model and which attach to it; `session.rs`: the plan applied — a new model, attached files, the left-out card; `measure.rs`: what is measured once it is on screen (source capture, pick BVH, every clip's envelope, the stats table) |
| `scene.rs` | `Scene`: the model on screen, its files, and everything measured about it, replaced whole when another model takes its place |
| `ui_intents.rs` | Applying `UiOutput` intents to the renderer (invariant 2, made concrete) |
| `pick.rs` | The viewport pick: the ray, the per-view geometry, the posed-pick cache |
| `gate.rs` | The performance gate stamp (`--gate-out <file>`) |
| `dialog.rs` | Every native file dialog, and the question asked before an export replaces a file that is open |
| `texture_manager.rs` | Scene texture pool, off-thread decode, a changed texture read again |
| `watch.rs` | The files on screen watched for changes made elsewhere. The system reports whole folders; the watcher's own thread looks each change up and posts only one to a file the viewer holds, under the path it is held by |
| `imported_textures.rs` | The model's own textures, once its source capture lands: planned and decoded on a worker (`render`'s `imported_textures`), pooled and bound in one message, one card listing the ones not found. They are the file's, not an edit, so they are written into every undo step (`undo/carry.rs`) rather than recorded as one |
| `animation.rs` | The animation clock and pose evaluation, and the selected clip's motion paths while the transport's animation-curve toggle is on (sampled after the egui pass, so a click draws in its own frame; freed when the toggle goes off) |
| `window_state.rs` | Window position/size restore (saved on exit, never in a gate run), the bounds of a first launch (1440x900 points, or what the monitor has room for), the startup window's first show, monitor validation, refresh-rate query |
| `settings.rs` | The per-user `settings.cfg`: the locale, **Remember settings** and the option values it keeps, the recent-files list. A read error other than "not found" skips the next save rather than overwriting lines the viewer does not own |
| `recent.rs` | File > Open Recent |
| `update.rs` | Help > Check for Updates, over the OS `curl` on a worker (not on Windows, which updates itself: `review-update`) |
| `logging.rs` | The log from `app`'s side: where the day's file lives, the session header, the handover into the Log window |
| `docs_dir.rs` | Where the manual's images live on this install |
| `paths.rs` | Whether two paths name one file, and whether anybody has written one since (`FileStamp`). Where the viewer's own files live (settings, window placement, what was used last), and writing one whole; a test gets no folder, so none reaches the user's |
| `cli_command.rs` | Copy review3d-cli command: the command that runs the Opt stack, or checks against the audit profile, on the model on screen, quoted for the system's shells. One no file holds as it stands is saved first |
| `latest_run.rs` | Background runs of which only the newest counts, the Opt workspace's and the audit's: one worker at a time, stopped by the next request, and one more run owed for however many requests it missed |
| `last_used.rs` | The documents the next launch starts with, saved or not: the audit profile and the Opt stack, each whole in a file of the config dir, written once an edit has settled and on exit |
| `undo.rs` | The unified undo/redo snapshot stack, bounded in steps and in the memory they keep beside the state on screen. `undo/carry.rs`: what the user did, carried over to the next version of the file — a changed model, its textures landing, or a texture saved again — in every step of the history, and the card naming what had nowhere to go |
| `state_rules.rs` | Tests only: what undoing an edit and opening another model do to each value of `UiState`, decided in one place |
| `rematch.rs` | Which part and which material of a model opened again is which, by path in the hierarchy and by name |
| `opt/` | The Opt workspace: `mod.rs` (`OptSubsystem`, its state and when a run is needed), `process.rs` (scheduling runs, the worker, folding progress / previews / results back), `export.rs`, `preset.rs` (Save / Load preset, the stack used last) |
| `audit/` | The Aud workspace: `mod.rs` (`AuditSubsystem` — when a run starts, the `model-audit` worker, folding the report back), `highlight.rs` (the focused finding resolved into the triangle / edge / dot lists the renderer draws, framing-if-off-screen, offender picking, the density and overdraw views' parameters), `profile.rs` (Save / Load profile, the profile used last), `report.rs` (Save report) |

**GPU bring-up.** `Gpu::start` runs on the *first line of main*, on its own
thread — device creation needs no window and is the longest single item on the
launch path — and is joined by `GpuBringUp::attach` in `resumed`, which puts the
swapchain on the window.

**Per-frame draw order.** `begin_frame` → the renderer's offscreen passes → egui
tessellation *outside* any pass → the one swapchain pass (composite, then chrome)
→ `finish`.

**Dialogs.** Nothing in this crate may call `rfd` inline from a winit callback: on
macOS a modal run loop entered from one aborts the process. Every dialog opens on
a worker thread and answers through `UserEvent::DialogDone`, one at a time. The
exceptions are the two boxes `main` raises *after* `run_app` has returned: the
viewer could not start, or the graphics device was lost. Nothing can be drawn on a
lost device, so there is no notice for it and no recovery: the viewer closes the
way Exit does, saving what it keeps, and the box says why. A request carries its
own subject with it (the LOD chain to export, the serialized preset), so the
answer acts on what the user was looking at when they asked rather than on
whatever the state has since become. On Windows the picker is owned by the main
window (`set_parent` reads the handle on the main thread; the dialog still opens
on the worker), so it cannot fall behind it — the window takes no input while it
is up. A message box is owned by it on every OS: on macOS that makes it a sheet,
where rfd's unowned alert holds the main thread until it is answered. A request
made while a dialog is already open is dropped with a notice rather than silently.

**Model loading is staged.** The worker publishes the model as soon as it is
*drawable* and keeps measuring against the `Arc` it just sent, posting each result
as its own event. See [The staged import](#the-staged-import) below.

**Opt.** `OptSubsystem` is created only on first entry into the workspace, so a
session that never opens it pays nothing. Only the newest run counts
(`latest_run.rs`): one worker runs at a time, an edit arriving mid-run tells it to
stop and is run once when it has, with the latest stack, so dragging a slider
needs no debounce timer, and what a run that was told to stop still sends is
dropped rather than shown. Export runs on a worker of its own.

**Aud.** `AuditSubsystem` is always present — it is a handful of counters until a
model is up. A run starts once the model is on screen *and* its source-property
capture has settled (several checks read the capture), so startup and the time to
a drawn model are untouched; the worker leaves two cores to the main thread and
the import worker. Its runs are a `LatestRun` as Opt's are, and a re-run hands
the previous report back as `reuse`, so editing one threshold re-measures one
check. A new model's run waits for its own capture rather than following the old
one's. The decisions (`AuditSubsystem::wants_run`, all of `LatestRun`) are plain
methods, so they are unit-tested without an `App`. The gate waits for the audit to
go idle before its memory hold, and stamps its time and resident report size.

**Background work with a Working card is a job** (`jobs.rs`). `App::spawn_job`
starts it, on a thread of its own or on a texture decode thread, and every job ends
in one event whatever happens to it: a thread that could not be started and work
that panicked end in the event the failed work would have ended in, with the
reason in it. So one handler per job takes the card down, says what went wrong and
starts what was waiting. Every message of a job carries what it belongs to, its
card or its `CancelToken`, so two jobs running at once (a load and an Opt rebuild,
say) never write into each other's card, and one that was stopped is dropped when
it lands. Without an event loop, in a test, the work is done in place.

**Every Working card can be cancelled.** Its **Cancel** sits where the other
cards' ✕ does, and a click is an intent (invariant 2): `ui` queues the
`ActivityId`, and `App::cancel_job`, called for each after the egui pass, stops
that card's job, takes the card down and says so. `App::begin_job` is the one way
to put a card up and asks for a `JobKind`, which `cancel_job` matches exhaustively:
a job added later has an answer to its Cancel or does not compile. What stopping
means differs:

| Job | Cancel stops it by | What the user is left with |
|---|---|---|
| Model load, reading | stopping the parse, as a newer open does; the requests waiting behind it go too | the model that was on screen |
| Model load, measuring | the same token, checked before the clip envelopes and the draw-group table | the model with its capture and pick index (always made first); no clip envelopes or `GPU Verts` |
| Opt run | stopping the run, as an edit does, but owing no other | the last finished result; nothing reruns until the stack changes |
| Opt export | `export_cancellable`, checked before each file and before the first replace | no file replaced (staging files drop); a run that had already replaced everything lands as a success. Which it was is said when it lands |
| Audit | stopping the run, owing no other | no new report until the model or profile changes |
| The model's textures | `imported_textures::load_cancellable` starts no further decode | the materials untextured, as if not found; after a reload, still in the previous version's |
| A texture decode or reload | forgetting it; a decode is one call, so its result is dropped on landing | the pool as it was; the file can be asked for again at once |

A job that was cancelled must not put its card up again: an Opt run or an audit
only gets one once it is slow, and its worker goes on until it notices
(`LatestRun::is_slow`).

### `model` — `review-model`

Host-agnostic data only. Depends on `glam` and `libm` and nothing else: no GPU
API, no `egui`, no `winit`, no importer types. (`libm` is pure maths: the
pure-Rust sine and power behind `exact`, which round the same on every OS - D27.)

- `lib.rs` — `Vertex`, `Bounds`, `MaterialImportDefaults`, `TopologyFace`,
  `ModelStats`, `TriangleData` (grouped per-triangle face/material/node arrays
  plus a `validate` lockstep guard), `ModelData`, `recompute_bounds`,
  `demo_cube_model`. Plus the deform data: `SceneNode::rest_local` (the per-node
  rest TRS the clips override), `ModelData::corner_to_logical` (render corner →
  DCC vertex), `SkinData` (CSR weights over logical vertices plus the `clusters`
  table carrying each (mesh node, bone) bind matrix), `MorphData` (blend-shape
  channels / keyframes / per-logical-vertex offset CSR), `AnimationClip` (baked
  `NodeTrack`s and `MorphTrack`s and the stack's time range), and
  `ModelData::validate_deform` (the guard for all of it, and part of
  `ModelData::validate`, which checks every table of the model against the others:
  both importers and the optimizer hand a model through it before anything reads
  one). `SkinCluster`
  also carries the authored `mesh_node_to_bone` / `bind_to_world` matrices and
  the cluster name, for the export.
- `extras.rs` — `SourceExtras`, the source-property capture the exporter gives
  back (see [The source-property capture](#the-source-property-capture)), with
  `validate` and `ExtrasCounts`.
- `anim.rs` — pose evaluation. `AnimContext`, `Pose`, `evaluate_pose`
  (parents-first recomposition, hold outside keys, ufbx's in-between blend rule
  via `channel_effective_weights`), `build_palette` → `DeformPose`, and the CPU
  reference `deform_corner` / `clip_bounds` that the shader and the tests mirror.
  `anim/paths.rs` is the animation curves' half of it: `clip_paths` samples each
  moving node's **pivot** once per frame of a clip (a skinned mesh's own node,
  and a node that holds still, get none), and `selected_paths` is the rule for
  which of them a selection leaves showing — bones exactly, a mesh or group with
  its subtree (`ModelData::node_subtree_union`), every path when the selection
  names none.
- `attach/` — playing one file's clips on another file's model. `mod.rs`:
  `Binding` matches a file's nodes to the model's by name (namespaces removed,
  exact names first, one source node per model node) and its blend-shape
  channels by mesh name plus channel name; `AttachedAnimation` holds a file's
  clips **re-pointed** at the model in place (tracks with no target dropped, no
  key copied) beside the file's own node table; `ClipId { file, clip }` and the
  `Clips` view address every clip on offer, file 0 being the model's own.
  `convert.rs`: before re-pointing, a clip's keys are brought into the model's
  unit (every translation key scaled) and axes (the top-level nodes' keys turned
  by `CoordinateAxes::rotation_to`) — see GOTCHAS on where a file's unit lives.
  `report.rs`: the `BindingReport` measured as the file attaches — coverage of
  the model's bones and channels, what matched nothing either way, and the
  mismatches the viewer warns about up front (units, axes, bone offsets, copied
  meshes' vertex counts, unmatched bones). `ui`'s `binding.rs` turns its
  mismatches into the lines of the warning card `app` raises.
- `bvh.rs` — a per-mesh-part triangle BVH, used for occlusion of the dimension
  labels and by the Opt AO bake.
- The mesh facts more than one crate measures, written once: `topology.rs`
  (logical and welded vertex ids, the exact-position key they are welded by,
  `EdgeUse` with the direction each face walks an edge, `group_edge_uses`),
  `union_find.rs` (`UnionFind`, whose sets are rooted at their smallest member),
  `uv_islands.rs`, `measure.rs` (triangle world and
  signed UV area, `SurfaceMeasure::texel_density`, per-node bounds and
  triangles), `naming.rs` (`_LOD<n>` suffixes and the chains they make, the names
  that mark a collision mesh), `hierarchy.rs` (`is_synthetic`,
  the authored parent and roots that see through ufbx's helper nodes) and
  `cancel.rs` (`CancelToken`, re-exported by `import` and `optimize`). `render`,
  `optimize` and `audit` all call these rather than keeping copies.

A clip's **motion envelope is not stored here.** It is measured after the model
is on screen and lives in `UiState::clip_bounds` — see
[The staged import](#the-staged-import).

### `import` — `review-import`

The `load_model*` entry points, `ImportError` and `ImportWarning`, the unsafe FFI
(`repr(C)` mirror structs, `checked_slice`, `model_from_bridge_scene`), the
vendored ufbx C plus the bridge, and `build.rs` (`cc`). Beside it, the glTF reader
(`src/gltf/`), dispatched by extension (`gltf`, `glb`) or, for bytes, by content
(`gltf::sniff`).

Whatever is in a file, a load ends in a model or in an `ImportError`. A part that
cannot be read costs that part and one `ImportWarning`, typed so `review-labels` can
word it (`labels/src/import.rs`) for the viewer's notices, `review3d-cli` and the
render engine alike; the errors a person can do something about - a Git LFS
pointer, a compressed glTF, a file of another type - are typed for the same reason,
and only a parser's own diagnostic is a string. `src/guard.rs` runs every reader
with a panic in it caught and turned into that file's error, so a crafted file
never ends a batch or the viewer; `in_import()` is how the viewer's panic hook
knows not to end the process for one (D24).

`src/gltf/mod.rs` walks the default scene parents first and bakes each triangle
primitive into world space one vertex per corner, as the FBX path does, with
`corner_to_logical` naming the glTF vertex; as on the FBX path, the faces of a node
whose transform mirrors are turned back the right way out
([GOTCHAS](GOTCHAS.md#faces-are-wound-in-the-world-whatever-their-node-does)). V is
flipped once, into `ModelData`'s V-up. It reads every attribute through its own
accessor reader (`src/gltf/accessor.rs`), not the crate's typed ones, which assume
`f32` and would misread a quantized mesh: every component type, normalized or
not, sparse or not. Custom attributes (`_`-prefixed) land in
`ModelData::custom_attributes` as raw words; `COLOR_0`'s stored format, the
`extras` on the asset, scene, nodes and meshes, the materials, textures, samplers
and images as JSON text, and each vertex's values *as stored* go in
`ModelData::gltf` (`GltfSource`) for the glb writer. Buffers are resolved by
hand (`src/gltf/buffers.rs`: the GLB chunk, `data:` URIs, files beside a
`.gltf`), since the crate's own resolver also decodes every image. An accessor is
checked against the bytes behind it before anything is allocated for it, since its
count is only a number in the file. `src/gltf/document.rs` parses, runs the crate's
structural check, and decides itself which *required* extensions a file can be read
under: the crate refuses all but the few it has types for, a quantized or an unlit
model among them. Skins, animations, morph targets, textures, instanced copies and
colour sets past `COLOR_0` are not read yet, and a warning says which of them a file
has.

Files: `src/lib.rs` (the public API — errors, the progress and stage types,
the `load_model*` entry points over one `open`, `measure_clip_bounds`),
`src/warning.rs` (`ImportWarning`), `src/funnel.rs` (where both readers end:
`repair.rs`, then `ModelData::validate`, then the bounds, the missing tangents and
the draw count), `src/startup.rs`
(the Windows `STARTUPINFO` launch hint and the one-step show of the startup window
it asks for, which are FFI but not FBX), and `src/ffi/`, layered so the `unsafe` is
a leaf rather than a theme: `ffi/raw_scene.rs` and `ffi/raw_extras.rs` are the `#[repr(C)]` mirrors
(data only), `ffi/bridge.rs` the one call into C plus the `Drop` handles that
own the scene and the capture, `ffi/raw.rs` the unsafe pointer-to-slice and
pointer-to-string helpers and the safe accessor built on each — one method per
bridge array, returning a slice that borrows the struct owning it, which is the
last of the `unsafe`. The accessors live on `Bridged<T>`, a read-only wrapper
whose constructor is `unsafe`, so no safe code can change a pointer or a count
and then read through it. `ffi/marshal_model.rs` + `ffi/marshal_extras.rs` are the
majority of the crate by line count, which `deny(unsafe_code)` and read only
through those accessors, so no raw pointer reaches them at all. `src/repair.rs`
runs just before the guard and drops a malformed key, shape or binding on
its own rather than failing the file, recording one warning per repair on
`PendingExtras::warnings` for the caller to show. Plus `src/ufbx_bridge.c`, `src/ufbx_bridge.h`,
`src/ufbx_extras.c`, `src/ufbx_extras.h`, `build.rs`. Fixture-driven checks of
the public API live in `tests/fbx_fixtures.rs`; scenes built in code (non-uniform
and mirrored tangents, centimeter blend shapes, NaN keys) in
`tests/synthetic_scenes.rs`.

The bridge captures each node's rest local TRS; the skin cluster table (per
mesh-bearing node: `geometry_to_bone × inverse(geometry_to_world)`) with a
per-influence cluster index and deformer method; the blend shapes (offsets
pre-rotated into baked world orientation); and every animation stack baked with
`ufbx_bake_anim` (file frame rate, no key reduction; `DeformPercent` element
tracks become morph channels) — each with the same two-pass count→fill
discipline. The Rust side sorts the morph entries into a CSR, repairs and then
validates the model, synthesizes a tangent for each vertex the
file gave none (`generate_missing_tangents`, keeping authored ones), and measures
`bounds` at the rest pose.

The scene loads with `UFBX_INHERIT_MODE_HANDLING_HELPER_NODES` so `parent ×
local` recomposes `node_to_world` exactly.

Each material also records which texture feeds each of its maps
(`MaterialImportDefaults::maps`, per `MaterialMap`): ufbx's resolution of the
shading model's own property names, as an index into the capture's texture table,
which is where the file names and embedded bytes are. A classic Lambert/Phong's
`ShininessExponent` texture is recorded as glossiness, not roughness, unless
Blender wrote the file (GOTCHAS: *A classic material's shininess texture is a
gloss map*). `load_model_staged_from_bytes` is the same import over a file already
in memory — one walk, only the ufbx load call differs — for the shell extensions,
which are handed a stream rather than a path.

#### Cancelling a load

A superseded load stops rather than parsing to completion: the import worker
holds its job's `CancelToken`, the bridge's progress callback answers ufbx's
continue/cancel, and the worker checks before each post-publish measuring stage
whether the model is still on screen. Dropping the result on arrival was never
enough on its own — the parse and the measuring ran either way, which on a large
file is several seconds of work for something nobody will see.

**ufbx reports a cancelled parse two different ways, and only one of them says
"cancelled".** Stopping the plain read path fails with `UFBX_ERROR_CANCELLED`,
but the progress check inside the bit stream (`ufbxi_bit_refill`) only sets an
internal flag and feeds the inflater zeroes, so it surfaces as `Bad DEFLATE data`
— indistinguishable from a genuinely corrupt file. Most binary FBX is
deflate-compressed, so that is the common path, and reading `error.type` alone
turned a load the user had superseded into an error toast. The bridge's progress
context records our own answer and checks that first. The ufbx vendored today
reports `UFBX_ERROR_CANCELLED` from inside the inflater as well (measured
2026-11-26 by disabling our record: the cancel test still passed), so the record
is now a guard against a ufbx update regressing rather than the only thing
standing between a cancel and the toast. `a_superseded_load_is_cancelled_rather_
than_parsed` cancels on the read (the wall fixture) and inside a deflate stream
(a 4 MB binary FBX the test writes itself, almost all one compressed array).

#### The staged import

`load_model_with_progress` stops where the viewport stops caring: geometry,
materials, the scene graph, the rest-pose bounds the camera frames on, and
tangents. It reports an `ImportProgress` per stage as it goes — the `Reading`
stage carries a real fraction, taken from ufbx's own `progress_cb` through the
bridge, which is what puts a moving bar on the loading card for a large file.

Two measurements are deliberately left out, because nothing on screen needs them
and together they are the majority of a large load:

- **each clip's motion envelope** (`measure_clip_bounds`), which only framing and
  the bounding box on a *selected* clip use;
- **the per-draw-group table** (`ModelData::mesh_group_stats`), which
  `stats.gpu_vertex_count` sums — left `0`, which the stats card reads as "not
  measured yet" and simply omits.

`app` makes both on a measuring worker *after* publishing the mesh and folds each
into the UI as it lands. `load_model` is the complete import, for tests and batch
callers.

The envelopes are measured on every core (`measure_clip_bounds_of`, which also
measures the clips of an animation file attached to the model): each clip is cut
into pieces of 128 frames, the threads claim pieces one at a time, and each clip's
pieces are united. A box union is exact in any order, so the result does not
depend on the thread count. Whole clips per thread were not enough, because one
long clip is often a third of the frames: nine body clips on a 210k-triangle
character went from 9.8 s on one thread to 4.3 s with whole clips shared out, and
to 0.9 s with pieces.

On a 2.8M-triangle, 120 MB scene that is the mesh on screen in ~2.1 s, its clip
envelope at ~2.8 s and its stats at ~5.7 s, against ~5.2 s of blank viewport if
the whole thing is measured up front.

#### The source-property capture

Everything the viewer never reads but the exporter must give back is
`review_model::SourceExtras` (`crates/model/src/extras.rs`): every explicit
property of every node / attribute / material / texture / video / mesh / layer
(`Prop`, carrying ufbx's type and flags), rotation order, inherit mode, geometric
transforms, light / camera / null / LOD-group parameters, texture paths and
embedded content, layered textures, every color set, edges with their smoothing /
crease / visibility, face smoothing / holes / groups, vertex creases, subdivision
settings, the second and later skin deformers, dual-quaternion weights, authored
bind poses, display layers, selection sets, scene metadata and settings, and the
**authored animation curves** of every animated property. Every enum is our own
mirror; nothing from ufbx leaks into `model`.

The C side captures it in `ufbx_extras.c` inside the one bridge call (the same
count→fill and the same free as the geometry — invariant 7). The Rust side
marshals it *after* the mesh is published: `load_model_staged` returns the model
plus a `PendingExtras`, `app` runs `marshal` on the import worker
(`ImportStage::Extras`, "Reading source properties") and posts
`UserEvent::SourceExtrasReady`, which lands in `Scene::extras` and travels
with every Opt run and export request. `validate` drops a malformed capture with
a toast rather than publishing it. Measured cost: ≤3 % of time-to-mesh on the
largest fixtures, so the C entry was not split. A caller with no screen to put the
model on first takes it all at once with `StagedImport::finish`, where a capture
that cannot be read is one more warning.

### `render` — `review-render`

Cameras, per-view configuration, materials, geometry building, the shaders, and
the whole GPU layer.

**Configuration and cameras.**

- `config/` — `ShadingMode`, `CameraProjection`, `AntiAliasing`,
  `RendererConfig` (`mod.rs`); `EnvironmentSettings`, `GtaoSettings`,
  `TonemapSettings` (`lighting.rs`); `ActiveMaterial`, `VertexColorMode`
  (`material.rs`); `SceneDebugOptions` (`debug.rs`); `SceneLook`, all of them
  together (`look.rs`); and the colours of the overlays and the diagnostic ramps
  (`scene_colors.rs`), defined once: they are the defaults here and what the
  viewer's theme tokens refer to.
- `camera.rs` — `OrbitCamera` (framing / orbit / pan / zoom, ortho and
  perspective, reversed-Z infinite perspective, plus the flycam's `look` — which
  turns about the eye rather than the pivot — and `fly`), `FramingArea` (the
  image a camera draws and the part of it the chrome leaves, which framing fits
  into exactly, per projection — see GOTCHAS), `UvCamera`,
  `CameraTransition`
  (0.3 s ease-in-out cubic) and the shared `ease_in_out_cubic` curve the chrome's
  own animations reuse.
- `lib.rs` — the `Renderer` façade.

**One look, three hosts.** The viewer, the render engine and the file-browser
previews all draw through `Renderer::render_scene`, and one model has to look the same
in each. So everything that decides how a scene is drawn is one value, `SceneLook`,
and a frame is a model and a look (`SceneFrame::new(model, revision, &look)`),
extended with what only that host has: a selection, hidden parts, a pose, a finding.
`SceneLook::default()` is what a freshly opened viewer draws, which a test in `ui`
holds it to.

| Host | Where its look is decided |
| --- | --- |
| Viewer | `UiState::scene_look`, in `ui`'s `state/scene_look.rs` |
| Render engine | `look::scene`, in `snapshot`: one `match` over what `--look` accepts |
| Previews | `preview_look`, in `preview`'s `viewport.rs`: the default, less the grid and the background |

So a new setting is a field of `SceneLook`, or of a group in it, with the viewer's
starting value. The viewer writes every field out and does not compile until its
interface answers for the new one; the other two start from the default, and so draw
what the viewer draws until they choose otherwise. A new `--look` is one variant of
`Look`, and the compiler then asks for the rest.

**`src/rhi/` — the sole home for the drawing API and for the backend's types.**
Nothing outside `rhi` names an `sg::` type, a pixel format enum or a window
handle. Every resource goes through a wrapper, every pixel format is `Format`,
and every failure is a `GpuError`. That is what makes the renderer's shape
independent of the API underneath it.

| File | Contents |
| --- | --- |
| `mod.rs` | `Gpu` (device + swapchain), `Frame` (one frame in flight, borrowing the `Gpu` so "one frame at a time" is a compile-time fact), `SokolDevice` (the device with sokol set up on it; its `Drop` runs `sg_shutdown` before the device is released, on every path — sokol keeps the device's raw pointer without a reference of its own) |
| `job.rs` | `SwapchainJob`, a draw recorded before the swapchain pass and replayed inside it |
| `make.rs` | Creating a sokol resource validated, with the pool slot freed if creation failed |
| `sokol_log.rs` | The sokol logger — without it validation failures are silent — handing each line to the `log` facade |
| `error.rs` | `GpuError` / `GpuResult` / `ResourceKind`, `require_valid`, the `.resource(kind, label)` combinator |
| `format.rs` | `Format` and `SCENE_*_FORMAT`; its `sg()` is `pub(in crate::rhi)`, which stops an `sg::PixelFormat` leaking out |
| `present.rs` | `PresentStatus` |
| `shader.rs` | The generated `ShaderDesc` with this host's committed bytecode swapped in, and the `bytecode!` macro that picks the per-OS blob |
| `pipeline.rs`, `buffer.rs` | Pipelines; `TransientBuffer` (per-frame geometry stream), immutable `VertexBuffer`/`IndexBuffer`, `StorageBuffer<T>` for the deform tables |
| `texture.rs`, `sampler.rs` | Textures (each upload takes its decoded image's mip chain, D7), samplers |
| `target.rs` | Offscreen colour + depth attachments, plus the single-sample twin sokol resolves into at 2×+ MSAA |
| `bindings.rs` | What a draw reads, as one value re-applied after every `apply_pipeline` — sokol has no sticky slot state |
| `gpu_profiler.rs` | The `--tracy` GPU profiler: the `Zone` set, the Tracy GPU context and spans, the arming flag and the message channel |
| `bake.rs` | The offline bake's headless sokol device, `CubeTarget`, `Target2D` (feature `bake` only) |

`Gpu::headless` (feature `headless` only) is the other windowless GPU: the same
device and sokol setup as the viewer's, with the swapchain swapped for an
offscreen backbuffer that `Gpu::read_back` copies to the CPU. Everything above it
— `Frame`, the one swapchain pass, the `Renderer` — runs unchanged, which is the
point: the [`snapshot`](#snapshot--review-snapshot) tool's images and the shell
extensions' thumbnails are the viewer's own frames.

Every `Gpu`, windowed or not, takes sokol's resource pools at eight times their
default size (`POOL_SCALE`). They are fixed at setup and a resource past the end of
one is refused, and the defaults run out: the 128 images on a model with a few
dozen textures, the 32 shaders on a second renderer (a preview beside a thumbnail,
two preview panes in one host), since every pipeline owns its shader. A slot costs
bookkeeping, not GPU memory. `render/tests/gpu.rs` draws a model with 200 textures
to hold the images to it.

`Frame` carries a `Drop` guard that closes an abandoned pass, so one bad frame
cannot wedge the next. `SwapchainJob` is a draw *recorded* before the swapchain
pass exists and replayed when it opens: every `Renderer::render_*` runs before
that pass and there is only ever one of it per frame, so the composite is
deferred while the offscreen passes are issued directly.

**`src/rhi/backend/` — the device and swapchain leaf, one module per OS**, and the
only platform GPU code in the workspace. `d3d11.rs` creates the device, points
`sg_environment` at it, owns the DXGI flip-model swapchain, hands sokol a
render-target view per frame, presents, and answers `supported_sample_counts`
(sokol only reports MSAA as a yes/no). `metal.rs` does the same with a
`CAMetalLayer`, and `vulkan.rs` with a Wayland or X11 surface (D28). Each also carries the leaves for what sokol has no notion of:
`GpuTimer` (timestamp queries) and, gated on `bake` or `headless`,
`read_image_subresource`; gated on `headless`, `Swapchain::offscreen` +
`read_back`, which reuse that readback. The offscreen backbuffer differs by OS for
a reason: D3D11 hands sokol a render-target view of a plain texture, so even a
windowless frame is an ordinary swapchain pass, but sokol's Metal swapchain pass
takes only a `CAMetalDrawable` and ends in `presentDrawable:`. So Metal's is a
sokol colour-attachment image (`BGRA8`, swizzled to RGBA on read), and the frame's
one pass attaches it in place of a swapchain (`Swapchain::pass_attachment`, `None`
on D3D11) — a pass every swapchain pipeline already matches. Vulkan's follows
D3D11's shape instead, for the opposite reason: sokol can neither wrap a native
`VkImage` nor say which one is behind an image of its own, so the leaf hands an
image of its own over as the swapchain image and copies it out after the frame's
submit. The leaves are `Send`, so a windowless `Gpu` can live behind a shell's
process-wide lock.

The three modules are twins aliased as `backend`, **not a trait**: anything added
to one must be added to the others. What each has is written once, as code, at the
end of `backend/mod.rs`: every function with its signature, compiled against the
module of the OS being built, so a twin that has drifted fails that OS's build.
Vulkan's makes the device itself, to sokol's order (its feature set is
`sokol_app.h`'s), and shares the instance, device and queue through one
reference-counted context, because `Gpu` drops its device before its swapchain and
a swapchain must not outlive its `VkDevice`. Its GPU timer brackets the frame, as
Metal's does, and its bake readback reports itself unavailable (D28).

The Windows swapchain is created with `ALLOW_TEARING` where the factory offers it,
and a vsync-**off** present passes the matching flag; without that, a flip-model
`Present(0, 0)` still queues behind DWM and `finish(false)` returns the refresh
interval rather than the frame's own cost. Inert for the viewer, which always
presents with vsync on, but it is what the performance gate measures.
`dxgi_format` is deliberately exhaustive with **no** catch-all arm, and so is Vulkan's
`vk_format` — the one the first used to have made a wrong-format staging texture, and `CopySubresourceRegion`
between mismatched formats is a silent no-op.

**The rest of `render`.**

- `egui_sokol.rs` — the egui renderer. One program, one interleaved vertex
  stream, a texture per egui id with a **CPU shadow** it is recreated from (sokol
  has no sub-rectangle image update, and egui patches its atlas by sub-rect), and
  a sampler per distinct `TextureOptions`. `prepare` runs outside any pass,
  `paint` inside the swapchain pass, `free_textures` after the frame.
- `geometry/` — CPU vertex generation, one file per category: `vertex`, `grid`
  (the UV view's),
  `mesh`, `select`, `uv`, the debug views one file per view (`wireframe`,
  `markers` for the pivot and bounding box, `normal_lines`, `uv_seams`), `edges`
  (a mesh's edge list, an edge its faces share once: the wireframe's and the UV
  layout's), plus
  `deform.rs` (the per-model
  `DeformLayout`: each corner's 16-byte `deform` lane and the influence / morph
  tables it indexes).
- `material/` — the editable per-material table (the `material` uniform block,
  texture bindings 5-11, the anisotropic `material_sampler`) and its path-keyed
  LRU texture cache, which holds each upload's decoded image by `Weak` (so a model
  load, which re-decodes every map, retires the last model's uploads rather than
  matching a reused address). The GPU table is keyed on the model revision, the mode and,
  in Unique mode, the part count, so the Opt split's two meshes never share one.
- `texture.rs` — source-texture decode through fire-decode's `texture()` setup
  (every format it reads: PNG, JPEG, TGA, TIFF, PSD, DDS, OpenEXR, Radiance HDR,
  HEIC / HEIF / AVIF, WebP, JPEG XL and more), routed by content, not name. A float
  source keeps two RGBA8 readings, sRGB-encoded for colour slots and clamped for
  data slots, and each upload takes its slot's (`DecodedImage::rgba_for`). Plus
  filename channel auto-detect.
- `texture/imported.rs` (`review_render::imported_textures`) — the textures a
  model's own materials name: `plan` (which slot each map feeds; embedded bytes or
  the first authored path that exists, then the file name beside the model and in
  `textures/`), `decode` (in parallel, optionally halved to fit), and
  `TextureUse::binding`, decided once the pixels are in — a Bump-slot image binds
  as a normal map only if it is blue on average, an opacity map reads alpha if it
  has one. Binding makes the connected color's factor white (a connected texture
  *replaces* the color) and switches a glossiness map's material to smoothness.
  The viewer, the snapshot tool and the shell extensions all go through it.
- `SceneLook::transparent_background` — the composite leaves the background
  out: alpha is coverage and color the surface's own (straight alpha), what a file
  thumbnail is drawn as. `bg_top.w` carries it to `fs_post`, 1 for every viewport
  preset.
- `tex.rs` / `tex/gpu.rs` — what the Tex viewport is asked to draw, and its image
  and checker draws (two deferred `SwapchainJob`s, deliberately outside the scene
  MRT/tonemap path so the displayed texel equals the stored texel).
- `geometry/audit.rs` + `geometry/heat.rs` — the Aud highlight's edge and dot
  line lists (a dot is a zero-length line, so the line program draws it as a
  square of the line's width) and the per-face density heat values, both
  copying each corner's deform lane so they move with a playing clip.
- `geometry/trajectory.rs` — the animation curves (`SceneFrame::trajectories`):
  each shown path as a line list, a dot per frame and a current-frame marker,
  drawn always-on-top beside the skeleton. The path is world-space and static
  (`NO_DEFORM`); the marker sits at the node's rest pivot on the node's own lane,
  so the pose moves it with no CPU rebuild during playback. Each node's colour is
  keyed on its depth-first rank in the hierarchy, and the skeleton tints a bone
  whose curve is shown to match (`BoneTint::curves`). `TrajectoryStyle` (the
  Animation Curves window) picks the line's shape — straight frame to frame, or
  a centripetal Catmull-Rom through the frames, cut finer only where the path
  turns — which is the one setting that rebuilds; the width, dot size and
  opacity are uniforms (opacity is the line program's `params.w`, which every
  other line leaves at 1).
- `scene/` — `gpu.rs` (`SceneGpu`, the frame's sync and pass recording),
  `slot.rs` (`ModelSlot`: per-model GPU state — mesh buffers, derived views,
  selection/visibility draw lists, each with its bake key), `resources.rs` (the
  mesh and UV builds), `line_views.rs` (the derived line overlays),
  `draw_lists.rs` (selection / hover / visibility index orderings),
  `deform_gpu.rs` (the skinning and morph tables), `targets.rs` (`TargetSet`),
  `gtao.rs` + `ao_accum.rs` (ambient occlusion and its convergence), `uv.rs`,
  `pipelines.rs`, `uniforms.rs`, `draw.rs`, `gpu_types.rs` (the `#[repr(C)]`
  uniforms), `vertex.rs` (`SceneVertex`, packed into 32 bytes, and the deform lanes
  kept beside the vertices of what moves), `opt.rs` (the Opt split and overlay views),
  `aud.rs` (the Aud split: the model in the left half, its UV layout with the
  offending triangles filled in the right, through `uv.rs`'s `record_uv_view`),
  `overdraw.rs` (the two overdraw views — see invariant 4), `checker.rs` (the
  UV-checker material's texture: the build script's baked BC7 chain, inflated and
  uploaded as it stands — only the picked one, and only while the material is on).
  Each
  derived resource's `sync_*` sits beside the thing it builds, and every one has
  a free arm on the path that leaves its view (invariant 3).
- `ibl.rs` — HDR image-based lighting. At runtime the env cube, irradiance,
  prefilter and shared BRDF LUT are **loaded** (`IblMaps::from_baked`, a pure
  upload, no startup precompute) from offline-baked assets. The precompute lives
  in the `bake` feature and the `bake_ibl` binary.

`SceneGpu` holds an **active/idle `ModelSlot` pair** so the Opt workspace can keep
the source and processed meshes both resident and alternate between them within a
frame for one `mem::swap`; a single slot would rebuild both meshes on every
alternation. `render` and `render_uv` claim the source slot explicitly.
`render_opt` draws the split — each half into its **own** `TargetSet` sized to
half the viewport, composited into its own half via a viewport rect. Two sets, not
one: the composite is a deferred `SwapchainJob`, so both halves' passes have run
before either composite does and a shared set would show the second view in both.
Two half-width sets cost what one full-width set does, and the second is released
the moment a single view is drawn — as is everything else only Opt uses (the ghost
wireframe, the idle slot's derived views) the moment `render`, `render_uv` or the
Tex path runs (`SceneGpu::release_opt_views`). The Aud split draws through the
second set itself, so it releases only the mesh-derived half
(`release_opt_derived`), and Opt's UV view, which draws one of the two meshes, drops
what the other one derived.

**Shaders are one source**: `src/shaders/review.glsl`, all 23 programs in
sokol-shdc's annotated GLSL. `scripts/gen-shaders.{sh,ps1}` turns it into the
checked-in `src/shaders/generated/` — per-backend HLSL5 and MSL sources plus
shdc's Rust reflection (bind slots, attribute locations, a struct per uniform
block) — and `build.rs` compiles this host's half to committed bytecode beside it,
freshness-gated, with jobs *discovered* by filename rather than listed in a table.
The runtime `include_bytes!`s the bytecode; nothing compiles a shader at run time,
and a broken shader is a build error. Linux is the exception that keeps both
promises another way: SPIR-V is bytecode already, so gen-shaders compiles it with
glslang and embeds it in a reflection of its own, `generated/review_vk.rs`, which
only Linux compiles; there is nothing for `build.rs` to do there (D28).

**The UV checker is baked at build time** (`build/uv_checker.rs`, run from the same
`build.rs`). Each checker PNG in `assets/textures/` becomes its full mip chain —
built by `build/mips.rs`, compiled into the build script by path: a copy of the
runtime's filter (fire-decode's) that `tests/bake_mips.rs` holds to it byte for
byte, so it is the sRGB box filter every material map gets — BC7-encoded with the
encoder's slowest profile and deflated into `OUT_DIR`; `scene/checker.rs`
`include!`s the description the script writes beside it. Loading a checker is then
an inflate and an upload: 2-3 ms and 5.6 MB of VRAM per 2048² checker, against
21 ms (PNG decode plus building the chain) and 22 MB for the RGBA8 chain it
replaced, and 150-180 KB of binary each — barely more than deflating the RGBA8
chain, since BC7's blocks repeat as often as the checker's cells. The BC7 chain
measures 61-67 dB PSNR against the RGBA8 one. Unlike the shaders this needs no
external tool, so it runs on every host and nothing it produces is committed; the
encode (~11 s of work per checker, spread across every core) is skipped while a
digest of the PNGs and the bake's own code matches the last one.

### `ui` — `review-ui`

The egui chrome, built on egui's **native windowing**. Option tools are native
`egui::Window`s (collapsible, closable, non-resizable, multi-open via
`UiState::panels_open`); the Outliner (left) and Inspector (right) are dockable,
resizable `egui::Panel`s; the toolbar and status bar are `egui::Panel` bands.

The side panels are in **every** workspace, and each workspace shows its own
Outliner tabs. `OutlinerTab::available` (`state/outliner.rs`) is the one table:
3D shows Scene, Materials, Textures and Animations (the last only for a file with
clips); UV shows Scene and Textures; Tex shows Textures; Opt shows Scene and
Materials; Aud shows Issues and Scene. Each workspace remembers its own tab. The UV viewport lays out the
Outliner's node selection, or every node when nothing is selected, and never a
hidden one (`geometry::UvNodeScope`, part of `sync_uv_view`'s bake key).

A texture is not a scene `Selection` — nothing in the viewport highlights it. A
Textures-tab click makes it the current texture (`texture_view.selected`) and
points the Inspector at it (`UiState::texture_inspected`); any scene selection
hands the Inspector back, through the same `release_stack_selection` that already
did so for the Opt stack pane.

`draw_overlay` takes the frame's root `&mut Ui` (egui shows panels into a `Ui`,
not onto the `Context`) and carves the bands out of it; floating chrome — `Window`,
`Area`, the layer painters — still addresses `ui.ctx()`.

The 3D/UV scene and the composite are drawn by the renderer into the same frame
*before* egui, which paints its chrome over them with a transparent central
viewport. The Tex viewport (`texture_view.rs`) handles only interaction (pan,
zoom, fit, background fill, channel pick) in the central area the side panels
leave, and hands the image to the renderer: `ui` owns no GPU state. Its image is
picked in the Textures tab, and its measured properties are in the Inspector.

Modules: `theme`, `state`, `assets`, `widgets`, `overlay` (its side panels, dimension
views and legends in files of their own), `toolbar` (`layout` places it, `menu` is the
application menu),
`status_bar`, `stats`, `texture_view`, `gizmo`, `dimensions`, `help`, `keyboard`
(whose a key press is), `transport`
(the playback controls and the animation-curve toggle, drawn in the status bar's
centre span only while a clip is selected in the 3D workspace), `notifications`, plus `panels/` (one file per tool: `anti_aliasing`,
`bounding_box`, `camera` (the projection button's right-click: field of view and
gesture speeds), `environment`, `normals`, `gtao`, `tonemap`, `uv_checker`,
`vertex_colors`, `wireframe`, `material_mode`; plus `inspector`, `outliner`, and
`opt_stack` / `opt_inspector`). The Outliner is itself a directory —
`panels/outliner/{mod,tree,rows,nav,materials,textures,animations}.rs` — and so are
the settings of the Opt operations, a file per family:
`panels/opt_inspector/{mod,cleanup,simplify,rebuild,unwrap,bakes,export}.rs`. Every
row of a settings panel is one of `widgets/form.rs`'s; one that offers a set of
values is `labeled_choice`. Pooled-texture thumbnails, shared by the Textures tab and
the Inspector, are `widgets/thumbnail.rs`.

**The toolbar.** `toolbar/layout.rs` lays the bar out afresh each frame: which
groups a workspace has, how wide each is (from its number of tiles,
`widgets::icon_group_width`) and which of them fold. The five workspace buttons are
placed first, at one x for every workspace so a click never moves the next one,
and the tools either side fold until they fit beside them, in `FOLD_ORDER`. A
folded group is one button, showing what is picked or on in it, that opens the same
tiles underneath. `tests/toolbar_layout.rs` runs the real overlay from 960 pt, the
narrowest window `app` allows, and checks that the groups clear one another, that
each is as wide as its tiles, and that the workspace buttons stay put.

**The keyboard.** `Tab` moves egui's focus from control to control and `Space`
presses the one it is on, so a control this crate paints itself draws
`widgets::focus_ring`, in the stroke egui gives its own buttons; a surface with
nothing to press (the gizmo's backing, the Tex canvas) takes no focus.
`tests/keyboard.rs` presses `Tab` all the way round the real overlay and fails on
a control that looks the same with the focus and without. `keyboard_use` tells
`app` what the interface needs the keyboard for, which decides whether a press is a
shortcut.

**Notifications.** `notifications.rs` is ours, drawn on plain egui —
`egui-notify` is gone, because it slid every toast in and out with no way to stop
it, anchored only to the four screen corners, and turned a multi-part result into
one box per line. One `egui::Area` anchored bottom-centre of the free viewport
(offset by `UiState::chrome_insets`, the open side panels' widths) holds a column
of cards. A card is a header over a body: the header carries only the kind —
`Warning`, `Success`, `Error`, `Info`, or `Working` while a job runs — then a
divider edge to edge, then the message wrapped beneath it. The message used to be
the header, clipped to one line, which threw away the half of an error that said
what went wrong. `mode` notices stay a bare single line (`Notice::compact`).

The styling is egui's own throughout rather than a second look: `Frame::window`
for the card, `spacing.window_margin` for the header's and body's padding (the
card's own frame has none, which is what lets the divider span the full width),
one `TextStyle::Heading` for the header row, `window_stroke` for the divider's
colour and thickness, egui's two-stroke close glyph, `text_color` /
`weak_text_color` for the body, `egui::ProgressBar` for the bar, and
`error_fg_color` / `warn_fg_color` / `hyperlink_color` / `strong_text_color` for
the kind tints. Only `NOTICE_SUCCESS` is ours, because egui has no green. `success`/`info`/`mode` expire
after `motion::NOTIFICATION_EVENT`; `warning`/`error` and any `report(kind, title,
lines)` with a body stay until dismissed. A keyed push (`mode`, `error_keyed`)
rewrites its slot in place. Deadlines run on egui's clock and resolve on the first
frame a card is shown, hovering pauses them, and one `request_repaint_after` per
frame keeps a sticky card off the redraw loop. `begin_activity` names a background
job; `update_activity` rewrites the stage line and the bar in place. The Working
card's header carries a small egui `Button` reading **Cancel** in place of the ✕,
sized to the heading row as the ✕ is; see **Background work** above for what a
click does.

**A new value in `UiState`** has three questions to answer, and a test that takes
the state apart without a `..` asks each, so it does not compile until it has:
whether an edit to it can be undone and whether another model starts it over
(`crates/app/src/state_rules.rs`), and whether **Remember settings** keeps it
(`state/remembered.rs`). The tests then change every value and hold the undo
snapshot, the resets a load runs and the settings file to the answers.

**Aud state.** `aud_state.rs` holds the active `AuditProfile` (behind an `Arc`,
bumped through `edit_profile` so undo and `app` see one revision), the last
report, the focused finding (`AuditFocus`: a check, one object's failure of it,
or one object), the chosen diagnostic view and the Issues list's grouping and
open groups. A focused finding and a scene selection are exclusive, like the Opt
stack pane and the Outliner: `select_audit_focus` clears the selection and
`release_stack_selection` clears the focus. Only the file dialogs and the command
for `review3d-cli` travel as an `AuditIntent`. The exhaustive map from every typed audit value to catalog text
(invariant 12) is `review-labels`' `audit` module, shared with `review3d-cli`, and
the chrome reaches it as `audit_labels`; `panels/outliner/issues.rs` is the Issues
tab and `panels/aud_inspector.rs` the finding, object, summary and profile
views. `panels/opt_fix.rs` says which Opt operation puts a finding right and draws
the button that goes there with it added; the rule's `how` text in
`rules-catalog.toml` names the same operation, for the tools that print it without
a button, and `tests/opt_fix.rs` holds the two together. The Aud view group follows the 3D tools in the left cluster, and the Aud
segment widens only while it has a count to show, into room the toolbar always
keeps for it. Opt shows the same group less its Issues tile over the one
`AudUiState::view`, and `app` hands the renderer the density and overdraw views in
both workspaces.

**Scene look.** `state/scene_look.rs` turns the interface's state into the
`SceneLook` the 3D views are drawn with (`UiState::scene_look`), once a frame and
nowhere else. Most of it copies the panels' values across; the rest is what a view on
screen does to them. A focused finding is shown on neutral clay, a heat map takes the
surface over from the material and measures with the matching check's own parameters,
and Opt's UV layout puts the checker on the model in the set laid out beside it.
`UiState::debug` (`DebugToggles`) holds only the toolbar's own switches: how each
overlay is drawn stays in its panel's settings, so no value is kept twice.

**View rules.** `state/view_rules.rs` is the one table of which view settings
the view on screen overrides: an overdraw count replaces the frame, Wireframe
Only draws no surface, the flat views (Buffers, Skin Weights, the density maps)
skip lighting, tone mapping and occlusion, Unlit skips lighting and occlusion, and
the skybox (drawn only with IBL on, `EnvironmentSettings::draws_skybox`) covers the
background colour. `UiState::overridden(ViewControl)` answers it; the
toolbar and status bar draw an overridden tile dimmed and unlit through
`widgets::view_toggle` / `option_toggle` (left click withheld, right-click still
opens its options, tooltip naming the override), an option window's checkbox
greys out unticked through `labeled_checkbox` when its `Tip` is overridden, and
`app` withholds the matching keyboard shortcuts. Each rule names the renderer decision it mirrors.
The material tiles and the diagnostic views are peers rather than overrides:
`AudUiState::view` is `None` while a material paints the model, so the two
groups are one choice (`shows_material`, `shown_diagnostic`), and what
`shown_diagnostic` says is what `scene_look` draws.

**Opt state.** `opt_state.rs` holds the `OptStack` the chrome edits, the
comparison-view settings and the last run's measured figures. Ownership follows
the convention already used for selection and the hidden-mesh set: `UiState` owns
it, the chrome edits it in place, and bumping `stack_revision` is what tells `app`
to reprocess and what undo compares. Only the file-dialog actions (export, preset
load/save) and the command for `review3d-cli` travel as an `OptIntent`. Both states
keep the file they were last saved to or loaded from beside what it holds
(`state/saved_file.rs`), so the button that copies the command knows whether a file
has what is on screen.

Three modules exist for invariant 12: `labels.rs` maps every foreign enum variant
the chrome alone shows to a catalog message (an operation's name, a rule's, a
DCC unit's are `review-labels`', because `review3d-cli` prints them too),
`widgets/tooltip.rs` is the one tooltip shape (title, paragraph, manual link), and
`help.rs` is the in-app manual — a native `egui::Window` over `docs::Page`, the
page table this crate's `build.rs` generates from `docs/book/src`. Page *text* is
compiled in, so Help works on a broken install; only images are read from disk,
and one that is not there renders as its alt text.

### `audit` — `review-audit`

The model audit behind the Aud workspace, as a pure library so `review3d-cli check`
writes the same report the viewer does. `#![forbid(unsafe_code)]`; depends on
`review-model`, `glam`, `serde`, `review-prof` and `asset-rules` — deliberately
**not** on `review-optimize`, which is an FFI site the audit has no need of. Its
results are typed — rule ids, severities, measured values and skip reasons — and
`review-labels` turns them into text. The one text it holds is the rules
catalog's.

- **The rules catalog,** `rules-catalog.toml` at the repository root (asset-rules'
  format), is the one description of every rule: id, category, the release it
  came in, its parameters (kind, limits, label), its defaults in each engine's
  set, its texts (name, what, why per engine, how), and in `[rule.app]` the
  audit's own facts (which parts it looks at, element kind, marker, views).
  `build.rs` has asset-rules
  check it and generate `RuleId` (in catalog order) from it, and adds those facts
  and the parameter specs. A rule added to the catalog fails the build until its
  check exists in `checks/`. `review3d-cli rules catalog` prints it.
- `rule.rs` — `RuleId` (generated), with its stable wire name (`"uv.overlap"`,
  pinned by a test, because saved profiles and reports key on it), category,
  element kind, viewport marker, `related_view` and `see_also`; `Severity`;
  `DiagnosticView`.
- `roles.rs` — what each part is to the asset: a collision mesh, a level of a LOD
  chain, or neither. `context.rs` holds a run's shared tables and hands each check
  a `Context` that lists only the parts its rule looks at (`RuleId::parts`: `all`,
  or `rendered`, which leaves collision meshes out), so no check asks for itself.
  It also answers what a file really holds for a part (`authored`: from the FBX
  capture, or the vertices a glTF model keeps) and which corners are one point
  (`logical`) as against one vertex of the file (`source_vertex`).
- `finding.rs` — `Status`, `Measured`, `Threshold`, `Offender` (a node, an exact
  count and the elements as triangles / edges / vertices / points, capped at
  `ELEMENT_CAP` with `truncated` set), `RuleResult`, `AuditSummary`,
  `AuditReport`.
- `profile/` — `AuditProfile` (built-in Unity / Unreal / Generic, editable, the
  catalog's defaults), the parameter specs the Inspector edits (generated from
  the catalog), `sanitize`, `from_settings` (the profile Asset Check's rules give
  a file), and the versioned JSON envelope (version 2: a plain map of rule
  settings, a category's `defaults` in shape), read as asset-rules'
  `Rule::settings` reads a setting for every checker.
- `checks/` — one file per category. Work is per node and merged in node order,
  so a report does not depend on the thread count. Each result keeps a
  `measure_key` of the parameters that change what it *measures*; `run` given
  the previous report re-judges a check whose key matches instead of rescanning.
- `report.rs` — the JSON report (`3d-review.audit-report` v1), naming elements
  the way the DCC does (per-mesh polygon and control-point indices).

### `optimize` — `review-optimize`

Mesh optimization over vendored meshoptimizer. Depends on `review-model` only —
it hands back plain `ModelData` and never touches GPU or UI types.

Layers, bottom up:

1. `ffi.rs` (raw `extern "C"` declarations) and `meshopt/` (the checked safe
   wrappers) — together the entire unsafe surface for meshoptimizer. `build.rs`
   refuses a header of another release than the bindings were written for.
2. `submesh/` — splits a `ModelData` into per-(node, material) pieces, the unit
   that can survive a simplify, since meshoptimizer returns a new index buffer
   with no triangle correspondence.
3. `ops.rs` — one function per operation; `remesh/`, `hull.rs`, `shading.rs`
   and `ao.rs` for the operations too large for one function.
4. `process/` — indexes the mesh losslessly (see
   [GOTCHAS](GOTCHAS.md#every-opt-run-begins-with-a-lossless-index-pass), this is
   what makes any meshoptimizer call do anything at all), then walks the stack,
   fans out the LOD chain, reassembles a `ModelData` per level and measures it,
   alongside the source's own buffer counts so the overlay's deltas subtract like
   from like.

`shading.rs` owns the derived shading bases. meshoptimizer's normal and tangent
generators answer per corner; `Submesh::split_by_corner` turns that into vertices
on the pieces, before `assemble` (see
[GOTCHAS](GOTCHAS.md#normals-and-tangents-are-per-corner-the-split-happens-on-the-pieces)).
It holds the Recalculate Normals operation and `finish_bases`, each level's last
step: smooth normals a normal-blind weld left stale, then rebuild tangents when
any operation invalidated them.

`stack/` is the serializable operation stack the UI edits, and `stack/limits.rs`
the range every numeric setting may take — one table read by both the
inspector's sliders and `OptStack::sanitize`, which clamps a preset loaded from
disk into the same ranges (a preset is a file anyone can edit). `preset.rs` is its
versioned JSON envelope. The two operations that simplify share one
`SimplifySettings` (flattened on the wire, so older presets still load) and one
`process::simplify_submeshes` — the LOD op fans its output out into levels,
`Reduce` writes its own back in place.

**A simplify works an object at a time.** `ops::simplify_object` concatenates a
node's material pieces, simplifies them as one mesh toward one budget, and deals
the triangles back out; a material border is then an attribute seam both sides
keep. The default algorithm (`WithAttributes`, "Preserve Attributes") weighs
normals / UVs / colours beside the shape and **refits** what it keeps:
`meshopt_simplifyWithUpdate` moves each survivor to its best-fit position and
re-solves its attributes there, so a simplified level shades like its source
(`ops::simplify_appearance`). Its error limit is the shape's alone — a
position-only pass finds how far the limit allows, and the attribute-aware pass
runs to that count. See [GOTCHAS](GOTCHAS.md#a-simplifiers-survivors-must-be-refit-or-a-flat-face-shades-in-blotches)
for why each of those is load-bearing.

**Everything the stack did not change is carried through.** A `Submesh` holds,
beside its vertices, the per-vertex rows a vertex remap must follow
(`VertexRows`: skin, extra skin layers, DQ weights, blend-shape offsets; plus
extra color sets and vertex creases) and a `PolygonCarry` — the source's faces
and edges with their smoothing / crease / hole / group / visibility layers, over
local vertices. Operations keep them by class (see
[GOTCHAS](GOTCHAS.md#polygons-ride-the-pipeline-as-a-carry-and-each-operation-class-treats-it-one-way)):
a vertex remap gathers rows and rewrites corners, an operation that keeps
triangles whole reconciles the polygons by triangle content, a simplify clears
them. `assemble` hands each level back as a `ModelData` that *deforms* — its own
`SkinData` / `MorphData` over the level's vertices, the source's clips cloned,
bounds at rest — plus a `LevelCarry` of what the renderer has no use for
(polygons, color sets, creases, extra skins, DQ weights, a source-corner map).
The processed `ModelData` still leaves `faces` / `triangles.to_face` empty: the
corner-run layout the renderer assumes cannot survive a weld, so the polygons
reach only the exporter.

**Retopology** (`remesh/`) is our own: partition the surface into even regions,
collapse each to one vertex, clean up, pair triangles into quads, and project the
source's attributes back on (`remesh/solve.rs` is the per-object order; see
[Settled decisions](#settled-decisions) and [GOTCHAS](GOTCHAS.md#remesh)).
`hull.rs` replaces the objects its name patterns select with their convex hull,
grown Quickhull's way one furthest point at a time and stopped at a vertex limit
(an inner hull, as a physics engine's own limit makes one); it projects the
attributes back through the same path as Remesh, and selects objects with
`review_model::glob`, the matcher the audit's naming rules and the viewer's
collider names use too. An operation that follows the surface across a material
border or a UV seam numbers its points and finds the faces along an edge through
`welded.rs`. Remesh runs one object per core through `parallel.rs`, which also holds
`share`, the one dealer of equal-sized jobs over threads, and on it
`sweep` / `sweep_reduce`: the parallel pass the stages *inside* one object are
built from, over a **fixed** 65536-element chunk so a reduction folds per chunk
and merges in chunk order. That constant, not the thread count, is what the
arithmetic depends on — it is the whole determinism argument — so a sweep's
chunks must be whole elements (a per-vertex `[f64; 3]`, never a flat `f64`
stream, where 65536 is not a multiple of three). Each object gets its share of
the machine (`cores / objects`) for its own inner parallelism. Cancellation is
checked between passes (`cancel.rs`'s `CancelToken`, over the same generation
counter `app` supersedes runs by), so a cancelled rebuild costs at most the pass
in flight.

`notice.rs` holds what a run or an export has to say about its result as values
(`OptWarning`, `ExportNote`) rather than sentences, so `app` renders them through
the catalog (invariant 12). `replace_file.rs` writes a file by replacing it, so a
failed write never destroys what was there.

`export/` and `export_bridge.c` write a LOD chain out as FBX via vendored
ufbx_write (suffixed siblings in one file or one file per level, rebuilt or
flattened hierarchy), giving back **every source property the stack did not
change**: the authored node graph (props, pivots, rotation order, inherit type,
geometric transforms, user properties with the `U` flag; the nodes ufbx adds are
left out, and what it moved onto a scale helper goes back on its node), bones /
lights / cameras / nulls / LOD groups, materials as authored (Lambert / Phong /
custom shading model, every prop, textures with their paths as authored, embedded
content, layered textures — a source without a capture gets Phong with
`ShininessExponent = (10·smoothness)²` and `ReflectionFactor = metallic`), quads
and n-gons wherever no operation rebuilt the buffer, one control point per point of
the surface with the normals and UVs on the corners (`points.rs`,
[GOTCHAS](GOTCHAS.md#an-fbx-has-one-control-point-per-point-of-the-surface)), every
color set and topology layer, authored tangents (synthesized ones are not written), skins with their
authored cluster matrices, extra layers, DQ weights and bind poses, blend shapes,
the authored animation curves of every animated property, display layers,
selection sets, and the scene settings and metadata. The FBX version is always
7700. `ExportReport.notes` says what a file could not hold, once for the whole
export and only when the source had it: `losses.rs` compares the source with what
the file type and the layout have a place for, and a builder adds what only it
can see (an animation curve with nothing to drive). What an operation did away
with is not a loss of the export. Output is written in the source file's own
unit (`UnitScale`), since import normalizes every file to meters. A glTF source
has no capture: every node is written all the same, named and placed as the glTF
stored it, a light or a camera as an empty, and the `extras` of its nodes, meshes
and materials go out as user properties (`user_props.rs`).

`unwrap/` is the Unwrap operation, a seams / unfold / layout pipeline of our
own that uses the vendored xatlas only to pack (`xatlas/`, whose `ffi.rs` is
the only `unsafe`; `third_party/xatlas/NOTICE.txt` says what its patches change
and why). Per
object, all its material pieces in one call. **Seams:** `islands.rs` cuts each
piece by a union-find over position-matched edges, the seams being a change of
the seam key (a custom attribute's words, or a UV set's U rounded to the whole
number an id is), a reference-UV gap over `REFERENCE_SEAM_GAP` when
`ExistingSeams::Cut` (the simplifier refits each copy of a hard-edge vertex
alone, so exact comparison over-cuts; with `Prefer` the gap only marks the edge
preferred), a crease, and every border and non-manifold edge; it numbers the
islands and, by the same joins at the corners, the *cut vertices* (a seam
inside an island, a cylinder's slit, stays cut). **Nothing cuts inside a
source polygon**: the triangles of one carried polygon, and their corners at
one point, are always joined, and `Cut::face` numbers the polygons so nothing
later cuts one either (see GOTCHAS). **Charts:** seams are *placed*, top-down,
not left over from growing charts (`cuts.rs`, after Gu, Gortler and Hoppe's
geometry images and Sheffer and Hart's Seamster). An island the fixed seams
bound is tried whole — a disc, *or a disc with holes* (`flatten.rs`: an eye
socket stays a hole). One that is closed is opened by the cheapest path between
its two far ends; one with a handle by a tree-cotree cut graph. While it
stretches past the limit, branches run from the cone-like vertex (positive
angle deficit over its ring) whose triangles stretch most to the nearest seam,
along the cheapest path (`paths.rs`: directed-edge Dijkstra with a turn
penalty, so a seam follows an edge loop) — up to three at once far from the
limit — and the open end of a tube is first tried bridged to the border. A
round is kept when it brings the island nearer the limit. An edge's cost
(`cost.rs`) is its length times a weight lowered by a crease, twice by a
valley, by occlusion (16 cosine-weighted rays reaching 15 % of the object) and
by the reference UVs being cut there (`Prefer`). The island is split
(`bisect`: faces nearer each far end, or each side of an overlap, the border
slid onto cheap edges and unpinched) only when branching stalls, when a flap
within the limit lies over the rest, or when it is past `PLAN_TRIANGLES`; a
non-manifold spot or a few collapsing slivers have their faces set apart
instead. Islands and the pieces splits make run on one shared queue across
the object's share of the cores. **Unfold:** LSCM
(`lscm.rs`, Lévy et al. 2002, pinned, from a similarity-fitted projection) then,
for minimum stretch, as-rigid-as-possible passes (`arap.rs`, Liu et al. 2008:
closed-form 2x2 rotations), both on one Jacobi-preconditioned CG in `f64`
(`solve.rs`) with iteration caps that grow with the chart; four passes while
testing, the rest once a chart is kept; each chart scaled to its area. **Layout:**
`layout.rs` packs the charts through xatlas's UV-mesh packer (`ffi::pack`, each
chart its own "material" so none join, in texels so a tiny triangle is not
dropped as zero-area), or tiles them: scaled to the density, turned by
closed-form 2x2 Procrustes onto the reference UVs and centred there, or replaced
by the reference scaled to the density where that stretches less; without a
reference, packed apart at the density. A chart the reference covers in several
pieces (cut along a `_CAD_REGION` that joins CAD faces with parameters of their
own) is turned to its largest piece alone and never replaced, which would cut it
back into those pieces (`largest_reference_piece`; GOTCHAS). Every chart winds counter-clockwise, as
authored UVs do (patch P5 makes the packer's quarter turn a turn, not a mirror).
The per-corner UVs go back through `Submesh::split_by_corner`, and a set past the
model's last is added (assembly and the level's stats count it).

`export/glb.rs` writes the same chain as glb, in safe Rust (`export` picks
between the two by `ExportOptions::file_type`): the node graph with each node's
TRS or matrix and its `extras`, one mesh per mesh node with one primitive per
material, each primitive's vertices compacted in first-use order, `COLOR_0` in
the format `GltfSource` recorded (`f32` for a colour the stack made), the custom
attributes in their own types unless `strip_custom_attributes`, and a glTF
source's materials, textures, samplers and images verbatim (images in the
binary chunk are re-homed in this file's). `export/tree.rs` plans the nodes of
both kinds of file: which of the source's are written, under which parent and by
what name, and where each level goes - level roots renamed `<name>_LOD<n>`,
further levels on copies of the root-to-mesh path beside the root, the authored
lower levels of a generated chain left out. The nodes ufbx adds stay in a glb,
whose transforms are relative to them and whose format has no inherit type. A
vertex still bit-identical to its source corner (`LevelCarry::source_corner`) is
written with the values the file stored (`GltfVertices`); only one an operation
changed is taken back out of world space and turned V-down. A primitive gets a UV
set, tangents or colours only if its own source vertices had them. A non-glTF
source is rotated from its axes into glTF's at the roots (or, flat, in the
geometry). The JSON is written from structs and `BTreeMap`s and the floats as
their shortest `f32` form, so nothing about the build changes the bytes.

`ufbxw_probe.c` (non-release profiles only, `cfg(has_ufbxw_probe)`) writes a
test-only scene exercising every writer patch; `tests/ufbxw_patches.rs` reads it
back through ufbx.

### `localization` — `review-localization` and `localization-build` — `review-localization-build`

The localization system behind invariant 12, split in two because the typed
message keys have to be generated *inside* each consuming crate: an unused `pub
const` in a library warns about nothing, but an unused private one is `dead_code`,
and that is what stops the catalog filling up with messages no screen shows.

`review-localization` is the runtime — `Key`, `tr`, `tr_args`, `init`, the negotiated
bundle chain, and the embedded catalogs. Its `build.rs` embeds every locale's
`.ftl` files and cross-checks each translation against English: an id English does
not define, or a message whose variables differ from the English ones, fails the
build. Two Fluent defaults are overridden and both matter — `set_use_isolating`
is off, because the isolation marks Fluent brackets variables in have no glyph in
either bundled font, and the bundle is built with `new_concurrent`, because the
default one memoizes in a `RefCell` and a `OnceLock` cannot hold a `!Sync` value.

`review-localization-build` is the parser, used by every consumer's `build.rs`. It depends
on `fluent-syntax` alone — a build script should compile the parser and nothing
else — and it is the same parser the runtime loads through, so "it built" means
"it loads". `generate_keys` writes a `Key` const per message and attribute, plus a
typed formatter for every message that takes variables, so a missing argument is a
compile error rather than a `{$name}` left in the text. One variable makes a
function (`rows(count)`); more make a struct naming each (`Loaded { file, seconds
}.text()`). Every value of a message has the same type, so a function taking two
compiles whichever way round they are passed, and 17 calls had them swapped.

The English catalog is `crates/localization/locales/en/*.ftl`, one file per area. Every
id is prefixed with its file's stem: that is what keeps ids unique inside the one
flat bundle, what the generated const name drops, and what lets one catalog serve
several crates without handing each of them the others' keys (`ui` takes
`common-` and `ui-`, `app` takes `app-`, `shell-macos` takes `menu-`, `labels`
takes `labels-`, `batch` takes `batch-`, `snapshot` takes `snapshot-`, `cli` takes
`cli-`).

### `labels` — `review-labels`

The catalog text for the typed values the libraries hand back, written once
because two programs print them: the viewer's chrome and notices, and
`review3d-cli`. `audit.rs` is every audit value — a check's name, what it checks,
why it matters per engine and how to fix it, a severity, a category, a skip
reason, a parameter, a measured figure, a profile's name, the **Copy summary**
text and the actionable `AuditError`s. `opt.rs` is an operation's name and
description, every `OptWarning` and `ExportNote`, the actionable `OptError`s and
the notes on a preset's rebound per-object settings. `units.rs` is the DCC length
units the stats card, the dimension labels and the audit's lengths share. Every
map is exhaustive, and the crate links no egui and no GPU, which is what lets the
console tool depend on it. Its messages are the `labels-*.ftl` files.
`#![forbid(unsafe_code)]`.

### Texture decoding — fire-decode (a git dependency)

Not a workspace crate: [fire-decode](https://github.com/psmyles/fire-decode), the
decoder 3D Review shares with fire and bite, which `render`'s `texture.rs` calls
with its `texture()` setup. It replaced this repository's own `crates/psd` (the
psd_sdk bridge), the zune JPEG path and the `image` crate's decoders (fire-decode
plan, step 4). It carries:

- **psd_sdk**, compiled from source by its `psd-sdk-sys` crate, with the bridge
  3D Review had merged into it (the staged open / check / decode / read, the
  patched RLE decoder and image-data section, the same malformed-PSD suite);
- **libheif, libde265 and dav1d** for HEIC / HEIF / AVIF, prebuilt static
  libraries committed in its `heif-sys` crate, behind a C++ wrapper that catches
  every exception;
- the pure-Rust decoders for everything else, and limits checked before anything
  is allocated (30000 px and 1 GiB in `texture()`).

A panic inside a decode comes back as an error rather than unwinding into the
caller (its FD7), which is why the release profile unwinds (D24).

### `shell-macos` — `review-shell-macos`

The macOS shell pieces: the Launch Services open hook, the menu bar (the toolbar's
menu again, greyed the same way: `MenuState` is what `app` hands it), and linking
the bundled `review3d-cli` onto the PATH (`cli_install.rs` - the .dmg has no
installer to do what Setup's PATH task does on Windows, so the application menu's
Install Command Line Tool symlinks `/usr/local/bin/review3d-cli` into the bundle,
through the system's administrator prompt when the folder needs it). Every
entry point is a no-op stub off macOS, so it is depended on unconditionally with
no `cfg` at the call site.

### `preview` — `review-preview`

What a file browser shows of a model, drawn by the viewer's own `Renderer` on a
windowless GPU: the safe, host-agnostic core of the shell extensions.
`#![forbid(unsafe_code)]`, no window, no event loop, no platform types.

- `scene.rs` — `PreviewScene::load` from a path or from bytes (`SceneSource`):
  the model, its textures decoded through `imported_textures` (halved to a size
  the caller gives — a thumbnail has no use for a 4K map), its rest pose and its
  collision meshes, known by the names the viewer starts out with. The source
  capture is dropped once the textures are found. Every scene's id is also its mesh
  revision, unique across the process.
- `viewport.rs` — `Host`, the process's GPU and every `Viewport` drawing through
  it. sokol_gfx is a process singleton and a resource id from a device since shut
  down can alias the next one's, so viewports live *inside* the host: they can
  never outlive the device, and the one `&mut Host` a shell holds under its lock
  serializes every GPU call. Each viewport has its own camera (two preview panes
  in one host). `scene_frame` draws a model as the viewer opens it — at rest, its
  collision meshes as their edges — in the viewer's look less the grid. Frames are
  read back as straight-alpha `Image`s.
- `thumbnail.rs` — one still at the viewer's default angle, drawn at twice the
  size and halved alpha-weighted, AO converged.
- `interaction.rs` — pointer input to camera moves at the viewer's own rates
  (`review_render::gesture`): left orbits, right and middle pan, `Alt`+right
  zooms, the wheel and a trackpad pinch zoom. Right pans rather than looking
  around, because the viewer's look drag exists to steer a flycam a preview has no
  keys for.
- `shared.rs` — the process's one `Host` behind a lock, brought up on first use
  and dropped by a reaper thread after 30 s idle with no viewport open; a panic
  inside a draw drops the host rather than trusting a device left mid-pass. So does
  a draw that finds the device lost (`Host::is_lost`), with a preview open or not:
  the next request brings up another, and the preview opens its viewport again there.
- `session.rs` — `Session`, one interactive preview: the load on a worker (its
  callback called exactly once), the viewport opened and framed on first draw,
  pointer input, the settle ticks while a glide or AO is still changing the
  picture, and the last frame laid over the shell's backdrop.

`shared` and `Session` are the platform-neutral halves of a shell, and
`shell-quicklook` is built on them. `shell-windows` predates them and keeps its
own `host.rs` and `preview/pane.rs`, the same logic in `HRESULT` shape; moving it
onto these is a change to make — and test — on Windows.

Offscreen plus readback, not a swapchain on the pane's window: a preview pane is a
child of another process's window, two can share a host, and the host decides when
either goes away. A readback costs a millisecond or two, and a pane draws only
while something is changing.

### `shell-windows` — `review-shell-windows`

Explorer's thumbnails and preview pane for models (D23): one COM in-process DLL,
installed as `3d-review-shell.dll`, built with the `release-shell` profile (D24).
Its identity — the DLL name, both CLSIDs, the preview's AppID — is
`product.json`'s `shellExtension`, which `build.rs`, the installer and
`scripts/register-shell.ps1` all read; what it is registered for is that file's
`fileTypes`, the one list of what 3D Review opens on every system.

- `com.rs` — `DllGetClassObject` / `DllCanUnloadNow` (always `S_FALSE`: the GPU
  host, its reaper thread and the window class must never be unloaded under) and
  the class factory.
- `thumbnail.rs` — `IThumbnailProvider` + `IInitializeWithStream`: the file read
  into memory, a scene loaded from the bytes, a straight-alpha top-down DIB.
- `preview/` — `mod.rs` the `IPreviewHandler` record of what Explorer said;
  `ui.rs` the thread every pane window lives on, which the handler posts work to
  (the handler's own calls arrive on threads that never pump messages — GOTCHAS);
  `window.rs` the pane's window procedure and GDI; `pane.rs` its safe state (the
  load, the viewport, the last frame laid over the viewer's black backdrop, which
  the pane keeps in either Explorer theme rather than taking Explorer's colors -
  GOTCHAS).
- `host.rs` — the process's one `Host`, behind a lock, dropped by a reaper thread
  after 30 s idle with no pane open, so a surrogate Explorer keeps alive holds no
  GPU memory, and at once when its device is lost.
- `guard.rs` — every entry point's panic-to-`HRESULT` boundary.

Logs go to the viewer's own day file (`review_log::standard_dir`), under a session
header naming the surrogate's process. Status text is `shell-preview.ftl`, which
the localization gate scans this crate for.

It is checked without an Explorer window: `scripts/register-shell.ps1` registers a
build for the current user, `scripts/shell-thumbnail.ps1` asks the shell for a
file's thumbnail through the real thumbnail cache and surrogate, and
`scripts/shell-preview.ps1` hosts the preview handler out of process, as Explorer
does, drives it with the pointer and captures each step.

### `shell-quicklook` — `review-shell-quicklook`

Finder's thumbnails and Quick Look preview for models (D23): the macOS twin of
`shell-windows`, without COM. A C-ABI dylib over `review-preview`
(`include/review_quicklook.h`, held to the `extern "C"` functions by
`xtask/tests/c_bindings`) and two small Swift app extensions that call it
(`extension/`), built with `swiftc` and no Xcode project by
`scripts/build-quicklook.sh`:

```
3D Review.app/Contents/
  Frameworks/libreview_quicklook.dylib   the renderer and its embedded assets, once
  PlugIns/ReviewThumbnail.appex          QLThumbnailProvider
  PlugIns/ReviewPreview.appex            QLPreviewingController (view-based)
```

Both extensions find the dylib through an rpath into the containing app, so the
renderer ships once rather than per extension. Built with the `release-shell`
profile (D24) for the same reason as the Windows DLL: every entry point runs inside
`guard::guarded`, because unwinding into Swift is undefined.

- `thumbnail.rs` — `review_ql_thumbnail`: the file loaded from its *path* (the
  extension is handed a URL, not a stream), drawn by `render_thumbnail`, returned
  as straight-alpha RGBA the extension draws into Quick Look's reply context.
- `preview.rs` — a `review_preview::Session` behind an opaque handle; the load's
  callback reaches the view through a retained token that holds it weakly, so a
  preview closed mid-load is simply not woken.
- `image.rs` — `ReviewQlImage`, owned (a thumbnail, freed by
  `review_ql_image_free`) or borrowed (a preview frame, valid until the next call).
- `extension/PreviewViewController.swift` — the view: a layer showing each frame,
  a 16 ms settle timer while the picture changes, and mouse, trackpad and key
  events in pixels (left orbits, right or Control-click or middle pans,
  `Option`+right drags a zoom, the wheel and a pinch zoom, double-click / `F` /
  Home reframe). The status line comes from the catalog through the dylib.

Both extensions are sandboxed, as Quick Look requires
(`extension/QuickLook.entitlements`). The sandbox grants the file Quick Look hands
over and nothing beside it: a texture named by a relative path can be `stat`-ed
but not read (`EPERM`), so a model draws untextured unless it embeds its textures,
and a `.gltf` that keeps its mesh in a `.bin` beside it does not draw at all
(`LoadError::is_separate_file`: the preview says so).
Logs go to the extension's container (`~/Library/Containers/<extension id>/Data/
Library/Logs/3D Review`), not the viewer's folder.

It is checked without Finder: `scripts/quicklook-check.sh` drives the dylib exactly
as the extensions do — a thumbnail, then a preview loaded, orbited, zoomed and
reframed — and writes every step as a PNG. `scripts/dev-app.sh` bundles, signs
(ad hoc) and registers the extensions so `qlmanage -t` / `qlmanage -p` reach them.

### `log` — `review-log`

The viewer's log: one `log::Log` that `app` installs on the first line of `main`,
and that hands every record to the Log window's buffer, today's file, stderr in a
debug build and Tracy while it is connected. Our crates are heard from Debug up,
everyone else's from Warning up. `install_aborting` is what a release viewer
installs: a panic goes in the log and ends the process, except one inside a texture
decode or a model reader, which is an error there (D24). The file browser extensions
install it too, and write to the same file. `#![forbid(unsafe_code)]`.

### `prof` — `review-prof`

The guarded Tracy helpers every instrumented crate shares: `zone!`, `plot!`,
`frame_mark`, `thread_name`, `msg`. `tracy_client`'s own macros panic when no
client is running, so each wrapper checks `Client::running()` first. It re-exports
`tracy_client`, and the macros reach it as `$crate::tracy_client`, so a crate that
only opens zones needs no tracy dependency of its own. Each consumer's `prof.rs`
is a re-export of this crate, not a copy.

### `snapshot` — `review-snapshot`

Builds `review3d-render`, the engine `review3d-cli render` runs (D31); not part
of the viewer. It renders models, their `_LOD<n>` levels, or an Opt stack's output
to PNG through the real `Renderer` on `Gpu::headless`, so nothing opens a window,
takes focus or reads input — a change can be looked at from a script while the
machine is in use.

It has no command line. The CLI reads the options, finds the models and settles
what is written where; the engine gets one job on its standard input and answers with
events on its standard output, one JSON line each. Both are the types of
`review_batch::render`, whose module text is the protocol, with a version so that an
engine from another install is told apart from a fault.

- `subjects.rs` — what the job asks of a file, loaded and optimized through `batch` as
  every other command does it: a subject is a model plus the nodes hidden from it, and
  is a row of a sheet.
- `animation.rs` — each in the pose it rests in, as the viewer opens it
  (`anim::rest_deform`), or on a frame of a clip and framed on the whole motion, with
  the curves the viewer's own `selected_paths` rule shows.
- `look.rs` — the settings each look stands for. The looks are one table,
  `review_batch::render::Look`: a new one is an entry there (its name, and its line
  for `--help`) and the arm of `look::scene` the compiler then asks for.
- `capture.rs` — the frame loop, drawing until ambient occlusion converges as the
  viewer does. The grid, the bones, the collision parts' edges and what is selected go
  over the pictures and never over what `compare.rs` measures. `sheet.rs` lays views out as a labelled contact sheet.
- `compare.rs` and `inspect.rs` measure rather than show: how far each subject's
  shading normals are from the first's, pixel by pixel from the same cameras, and how
  its vertices relate to the first's — kept or moved, normals copied or refit. The two
  are how the simplifier's shading was matched against a commercial tool's output, and
  they are the way to check a change to it: e.g. `review3d-cli render --look matte
  --compare --out out src.fbx src.fbx@lods`.
- `draw.rs` — the run. Views framed on more than one model need every model read
  first; otherwise each is read, drawn and let go in turn. A model's rows go on the
  sheets once all its pictures are made, so one that fails leaves nothing behind.

`--chrome l,t,r,b` frames each view into what the viewer's panels and bars would
leave, at their pixel sizes, and dims the covered bands. That is how framing is
checked against a real model without the window.

Its messages are `snapshot.ftl`, and the localization gate scans it.
`#![forbid(unsafe_code)]`.

### `batch` — `review-batch`

What the command line tools share: a run over models, from the files and folders
named to the report written. Every `review3d-cli` command that works on models is
built on it, and so is the render engine's loading, so the contract in `docs/cli.md`
is kept in one place. It links no GPU, for the reason in D31.

- `inputs.rs` — files, folders and `--files-from` lists into models, each with
  its place below the argument that named it (what an output keeps).
- `load.rs` — the viewer's load: the funnel, the GPU-vertex count, the
  source-property capture, which costs the model nothing when it fails, and what
  the model opened without, in words.
- `stack.rs` — a preset read from its file, its per-object settings matched to
  each model by name, and the targets `--lods` and `--reduce` lay over it.
- `starters.rs` — the presets that come with the tool, by name. They are the files of
  the repository's `presets/`, compiled in so that a name works wherever the program is;
  a release ships the folder as well (D33), to open one in the Opt workspace.
- `notices.rs` — an import's, a stack's or an export's warnings in words. The same
  one about many objects is one line, with a count and a few of their names.
- `outputs.rs` — which model writes which file. Settled before any model loads,
  so `--if-exists` costs nothing and no model can write over another, or over a
  model being read (`--replace-models` lets a model replace itself).
- `render/` — what `render` asks of the render engine and hears back: the job, the
  events, and the table of looks (`render/look.rs`) that `--look` and `--help` read and
  the engine draws.
- `run.rs` — the run itself. Every model is worked on by a thread of its own, up
  to six at once and as many as their files' sizes leave memory for; each one's
  lines are held until its turn, so the output, the report and the results are the
  same whichever finishes first. A panic fails the model it was in and no other.
  The exit status comes from here.
- `report.rs` — the `--report` document: flat run-wide counts for a tool's
  results, an entry per model, removed before a run and written after it.
- `console.rs` — every line and the `OSC 9;4` bar, on standard error once
  `--report -` has given standard output to the report. Writes ignore a closed pipe.

Its messages are `batch.ftl`, and the localization gate scans it as it does
`cli`. `#![forbid(unsafe_code)]`.

### `cli` — `review-cli`

The console tool shipped beside the viewer as `review3d-cli` (`docs/cli.md` is
its reference; the package keeps the name `review-cli`, since a Cargo package
name cannot start with a digit, and was the binary's name up to 0.8.0):
`optimize`, `check`, `info` and `render` over any mix of models and folders, for
scripts, pipelines and Launcher. It links the libraries the viewer's Opt and Aud
workspaces call — `import`, `optimize`, `audit`, `labels` — and nothing that
draws, so a run measures and writes exactly what the viewer would, with no GPU.
What a run does around its models is [`batch`](#batch--review-batch); a command
here is what it does to one.

It is also Asset Check's model checker, providing the Models category (Lookout's
`docs/CHECKERS.md`): `check --rules / --results / --staged` and the `rules`
command. Everything about *how* a file is checked — rules format 3, matching a
file to its category and type, its settings and mode, the catalog and results
formats, the git helpers, the cache — is the external `asset-rules` crate,
shared with every checker, so they cannot drift apart; this crate only runs the
checks and words the findings. The rules are edited in Lookout; the viewer's
Aud workspace edits its own profiles.

- `args/` — the command line. A command is a type (`Command`, or `ModelCommand`
  for one that works on models, which gets the models, the report, the progress bar
  and the exit status from `OverModels`) and its line in the `COMMANDS` table; an
  option is one entry of a group (`options!`, in `options.rs`): the field it is read
  into, its name, what it takes and its `--help` text. Parsing, `--help`
  (`help.rs`, wrapped for an 80-column terminal) and every refusal, down to which
  command an option belongs to, come from those two, and an option nothing reads
  does not build. `values.rs` reads what is more than a word. Parsing is all or
  nothing: anything wrong is exit status 2 and nothing runs, and so is an option that
  would do nothing with the others (`Line::has_use_for`). An empty value is the
  option left out and a list is one comma-separated value, which is how a
  form-filled command line arrives.
- `optimize.rs` — the preset with `--lods` / `--reduce` / the export options laid
  over it, then per model the rebind, the run and the export. Every file a model
  will write is known before it loads (`export::planned_files`, the export's own
  naming), which is what `review_batch::outputs` settles `--if-exists` from. Its
  options are two groups, each model's and the run's.
- `jobs.rs` — `--jobs`: a list of models, each line read into the first of those
  groups on top of the command line's.
- `audit.rs` — `check`: each model checked against its profile (`--profile`'s,
  or the one its type's settings make), its entry carrying the
  `3d-review.audit-report` document; `--fail-on` is the run's verdict, and rules
  with an error are refused (exit status 2). Two passes: in order on the main
  thread, what each model is checked against (matching, its type's profile, the
  cache); then the loads and audits.
- `results.rs` — Asset Check's results: a finding per failing check, with the
  catalog's name / what / why / how text (through `review-labels`) and the
  profile's `note`.
- `staged.rs` — `--staged`: the staged models, through `asset-rules`' git
  helpers. A glTF is staged with the files it keeps its buffers in
  (`review_import::gltf::separate_files`): any of them brings the model in, all of
  their blobs are its cache key, and when one has changed since it was staged they
  are all read from copies laid out as they are in the repository.
- `rules.rs` — `rules check` / `rules explain`, `asset-rules`' own (`check`
  reads the Models category against the catalog), `rules catalog`, and the
  repository context matching reads.
- `info.rs` — the stats card's counts.
- `render/` — `render`: its options, what may stand behind a model's name
  (`ending.rs`, `@<stack>#<level>`), and the engine started, given its job and listened
  to (`engine.rs`). An option is its entry here, a field of the job, and what the
  engine does with it.

Its messages are `cli.ftl`, and the localization gate scans it with print macros
and `console::say` / `console::warn` as text sinks: the terminal is its screen.
`#![forbid(unsafe_code)]`.

### `update` — `review-update`

The updater shipped beside the viewer as `review3d-update` (the package keeps a
`review-` name for the same reason as `review-cli`): the external `app-update`
crate, by git tag, shared with Fire and Launcher, with 3D Review's identity from
`product.json` (`update.asset`, the installer every release carries with a
`.sha256` beside it, and `update.updater`, which build.rs holds to the `[[bin]]`
name). `app`'s `main` calls `review_update::at_launch()` (not in a gate run): on
an installed Windows copy it writes `system.toml` beside the viewer if it isn't
there and starts `review3d-update --background`, which waits 30 s, checks the
latest release at most once a day, and installs a newer one under the running
viewer by renaming its files to `.old` first, undoing any failure. Nothing on a
dev build or off Windows; `system.toml`'s `[update] enabled = false` turns it off
on one computer. Help > Check for Updates (`app`'s `update.rs`) is hidden on
Windows, where it has nothing to add. Its text is English, as app-update's: a log
line and a terminal's, not the viewer's chrome.

### Vendored trees

| Path | What |
| --- | --- |
| `third_party/ufbx` | `ufbx.c` / `ufbx.h` — FBX reading |
| `third_party/meshoptimizer` | The Opt operations |
| `third_party/ufbx-write` | `ufbx_write.c` / `.h` — the Opt FBX export. **Patched** (`review.patch`, listed in `NOTICE.txt`): property flags + explicit values, the `Null` attribute, topology layers, LOD groups + layered textures, curve nodes with only the curves asked for |
| `third_party/xatlas` | Unwrap's chart packer (D30). **Patched** (`review.patch`, listed in `NOTICE.txt`) |
| `vendor/sokol-rust` | The graphics API bindings, with a Vulkan backend added (D28) |

The build script of the crate that binds a C library compiles it: `import`'s for
ufbx, `optimize`'s for the other three.

---


### File layout

One file per concern, and a file that outgrows its concern gets split into a
directory module rather than a longer file. The parent keeps the type or entry
point the module is *for* and re-exports its children, so a split never changes a
path outside the crate — `review_model::ModelData`, `review_ui::UiState`,
`crate::process::ProcessedLod` all resolve exactly as they did when each was one
file. Tests live beside the code they exercise, not beside the code they happen
to have been written next to.

Two files are deliberately long and stay that way. `optimize/src/export/write.rs`
is one 650-line function because it is a strict lifetime chain — each `Vec` of
bridge structs borrows the storage of the one above it, so every local has to
live in one stack frame. The C bridges (`import/src/ufbx_bridge.c`,
`optimize/src/export_bridge.c`) are one translation unit each because every
helper in them is `static` and the crossing into C is meant to be one call.

## Invariants

> **Lean on the existing system; don't hand-roll another.** Before building any
> mechanism, reach for what is already there — first the platform or framework
> primitive (egui's native `Window` / `Panel` / `Grid` / `Slider`, winit
> facilities, an `rhi` wrapper), then an existing helper in this codebase (a
> `theme` token, a `widgets` primitive, an `import` or `render` funnel). The UI
> chrome was *migrated away* from a hand-rolled `egui::Area` and pixel-rect layout
> system precisely because re-implementing window management by hand made every
> new panel come out broken. If the existing system genuinely cannot do the job,
> say so and extend it in one place rather than forking a parallel one.

**1. Single source of geometry; no defensive copies.** `ModelData` owns the mesh
buffers. They are uploaded to the GPU by `bytemuck` cast and shared as
`Arc<ModelData>`. Never `.clone()` or re-`Vec` the geometry to build a debug view
— derived structures (wireframe, normal lines) index *into* the shared
vertex/index/topology data.

**2. Data and commands flow one way each.** `ui` never owns or mutates renderer or
model internals: it holds plain values plus displayed stats and emits `UiOutput`
*intents*. `app` is the only coordinator that applies those intents to the
`Renderer`. Commands go UI→app; data goes app→UI. `render` and `model` must not
depend on `ui` or `app`.

**3. Derived-on-demand, free-on-switch.** Anything a debug view needs (wireframe
edges, face-normal lines, vertex-normal lines) is built when that view turns on
and dropped when it turns off. The steady-state shaded view holds **zero** derived
buffers. Implemented for the line views by `SceneGpu::sync_line_views` in
`render/src/scene/line_views.rs`, which is where every other overlay's
`sync_*` / `release_*` pair lives too (`scene/resources.rs` keeps the mesh
upload, `scene/slot.rs` the per-model state and bake keys, `scene/draw_lists.rs`
the selection and visibility index ordering). A builder reached from only *one*
viewport still needs its free arm on the paths that leave it. The UV layout is built
for `render_uv` and the Aud and Opt splits, so `release_uv_views` runs from the plain
3D `render`, the rest of `render_opt` and `render_texture`. Everything a 3D frame
derives goes through one arm, `SceneGpu::release_scene_views`, which `render_uv` and
`render_texture` call; the Tex viewport's uploads go in `Renderer::ensure_scene`,
which every other view starts with. The mesh and its material textures are not
derived and stay uploaded across workspaces, for as long as they are the open
model's: each frame names its model's revision, and one that draws no mesh drops what
is left of any other.

**4. Heavy derived views are GPU passes and capability-gated.** Views that need
more than a recoloured mesh run as GPU passes — raster or compute — over buffers
already on the GPU, writing transient targets or storage buffers. Gate them on
what the device reports — sokol's `query_features` / `query_limits` /
`query_pixelformat` — and disable them in the UI when the active device cannot
run them. Never crash. The overdraw views (Aud and Opt) are the first such views: additive
raster passes into a single-sample `R16F` count target, one per view, pulling the mesh's own
vertex buffer, gated on `Gpu::supports_overdraw` (`Format::renders_blended`, which
asks `query_pixelformat` for render *and* blend) and surfaced to the chrome as
`Capabilities::overdraw`, which disables both view buttons with the reason. The
scene MSAA picker asks `backend::supported_sample_counts` because sokol reports
MSAA only as a yes/no; the texture path asks `query_limits` for the largest 2D
image the device takes.

**5. Faithful stats.** The Model Stats panel reads source DCC counts carried
through import in `ModelStats` (original polygon and vertex counts), **never**
post-triangulation render counts. Every stat shown must be a real measured value.
`stats_grid` shows only measured values (Draws, Polys, Tris, Verts, GPU Verts,
Vtx Splits, UV Sets, FPS); `fps` is fed from the `app` render loop. Do not
reintroduce placeholder rows. **The viewer's corner-split vertex buffer is an
internal layout, not a stat**: the panel reports the DCC count (`vertex_count`)
and the engine cost (`gpu_vertex_count`, unique vertices per draw group via
`ModelData::count_gpu_vertices`); the corner count is surfaced nowhere.

**6. The redraw loop lives in `app`.** Redraw is driven by winit events and active
camera animation — redraw-on-demand, never by UI state mutation. Continuous
redraw only while a camera transition, an interaction or a clip is live.

**7. One C extraction, one funnel.** The `ufbx_scene → flat arrays` walk is
written once in `crates/import/src/ufbx_bridge.c` and is the *only* path FBX
import takes. Any future caller of that C core must produce identical
`ModelData`. Keep the two-pass count→fill discipline and free every buffer on
every error path.

**8. No hardcoded visual values in UI components.** Every colour, font size,
border width, radius, spacing, opacity and animation duration in `crates/ui` must
come from the central semantic theme, not an inline literal. The only exception is
a value computed at runtime from state (a per-axis gizmo colour, say). Token names
are **semantic** (`panel_bg`, `selection`, `gizmo_ball`), not `dark_grey_6`.
Tokens live in `crates/ui/src/theme/` — one file per group (`color.rs`,
`size.rs`, `font.rs`, `motion.rs`) with `theme/mod.rs` holding `apply_visuals`
and the conversions; add the token there first, then reference it.
**Every `size` and `font` token is in egui points and is used raw** — a point is
already the DPI-independent unit, since egui multiplies by `pixels_per_point` when
it rasterizes, so there is nothing to convert. `theme::chrome_height()` is the one
derived value, and it takes no scale. The tokens used to be "design pixels" divided
by `pixels_per_point` at the use site; that is a second correction on top of egui's
and cancels it, pinning the hand-painted chrome to physical pixels so it halved in
apparent size on a 2× display while the native `Window`/`Panel` chrome beside it
did not. Don't reintroduce a px-to-point conversion.

**9. All unsafe and all C/FFI lives in `import` and `optimize`** — plus the
scoped GPU site below, `shell-macos`'s one Objective-C hook, `shell-windows`' COM
server and `shell-quicklook`'s C ABI, and, outside the workspace, fire-decode's PSD
and HEIF bridges. No unsafe leaks into `model` or `ui`, nor into `render`'s geometry,
material or camera modules.
Before `slice::from_raw_parts`, null-check the pointer and treat len 0 as empty
(`checked_slice`). Free the C scene on **both** success and error paths.

**The compiler enforces it.** `app`, `model`, `ui`, `audit`, `log`, `prof`,
`preview` and `localization` are `#![forbid(unsafe_code)]`. `render`, `import`,
`optimize`, `shell-windows` and `shell-quicklook` are `#![deny(unsafe_code)]` at the crate root, and each sanctioned module opts
back in with a scoped `#![allow(unsafe_code, reason = "...")]` saying why — so a
new `unsafe` anywhere else is a build error, and the list of `allow`s *is* the
list of unsafe modules:

- `import`: `ffi/bridge.rs` (the one call into C and the handles that free what
  it returns), `ffi/raw.rs` (pointer-to-slice leaves), `startup.rs` (the Windows
  launch hint and the startup window's show), `tracy_alloc.rs` (the `GlobalAlloc` wrapper). The marshallers are
  `deny`, and read only through `raw.rs`'s safe accessors.
- `optimize`: `ffi.rs` + `meshopt/`, `export_ffi.rs` + `export/write.rs`,
  `xatlas/ffi.rs` (the xatlas C API, its one checked call - pack charts
  flattened elsewhere - and the `libm` functions its patch calls back into), and the test-only `probe.rs`.
- `render`: `rhi/backend/{d3d11,metal,vulkan}.rs` and the `extern "C"` logger callback
  in `rhi/sokol_log.rs`.
- `shell-windows`: `com.rs` (the DLL exports and the class factory),
  `thumbnail.rs` (reading the `IStream`, building the DIB section),
  `preview/mod.rs` (the handler's raw rectangles and out-pointers),
  `preview/window.rs` (the pane's window procedure and GDI) and `preview/ui.rs`
  (the window thread's message loop). `host.rs`, `guard.rs` and `preview/pane.rs`
  are safe: the scene, the camera and the pixels are `review-preview`'s.
- `shell-quicklook`: `thumbnail.rs`, `preview.rs` and `image.rs` — the pointers
  the extensions pass across the C ABI. `guard.rs` is safe.

The workspace also denies `clippy::undocumented_unsafe_blocks`, which is what
makes "every unsafe carries a `// SAFETY:` rationale" a build error rather than a
convention.

A C library's structs and functions are written out in Rust by hand, and nothing
compiles the two together: a field added on one side alone builds on both, and
every field after it is read from the wrong bytes. `xtask/tests/c_bindings` reads
the header and the Rust and compares them from the functions down, through every
struct one of them reaches. A file that declares C functions and is not listed
there fails it.

The sanctioned exceptions:

- **fire-decode's PSD and HEIF bridges** (outside the workspace: its
  `psd-sdk-sys` and `heif-sys`). The C-ABI bridges to psd_sdk (C++) and libheif,
  which decode a PSD's merged composite and HEIC / HEIF / AVIF. Each checks the
  file's header against the caller's limits before the native code allocates,
  catches every C++ exception at its boundary, and keeps its `unsafe` in its own
  crate; `render`'s `texture.rs` calls fire-decode's safe API only.
- **meshoptimizer + ufbx_write FFI** (`crates/optimize`). The two libraries are
  bound differently *because their APIs differ*. meshoptimizer's is already flat
  over raw pointers, so `ffi.rs` declares its entry points directly and
  `meshopt/` holds every call — each wrapper validating the mesh preconditions
  before it (whole-triangle index buffers, in-range indices, exact stream lengths,
  `checked_mul` destination sizes) and re-validating the returned element count
  after. ufbx_write's is handle-and-setter-based, so driving it from Rust would
  spread unsafe across a hundred call sites and leak its scene lifetime into Rust;
  instead `export_bridge.c` does the whole write in one call taking flat arrays,
  validating the payload up front and freeing the scene on every path. Those
  modules plus `export/write.rs`'s single call site are the whole unsafe surface:
  `ops`, `process`, `stack`, `preset` and `submesh` are ordinary safe Rust.
- **The platform GPU leaf** (`crates/render/src/rhi/backend/`) is the only place
  the renderer's unsafe lives, and it is a few hundred lines per OS. Everything
  sokol_gfx draws with — pipelines, buffers, targets, textures, samplers — is safe
  Rust over its C API, so what used to be ~2000 lines of pervasive COM unsafe is
  now that leaf plus the one `extern "C"` logger callback in `rhi/sokol_log.rs`.
- **The Explorer shell extension** (`crates/shell-windows`). A COM in-process
  server is raw pointers by definition — out-pointers, `RECT`s, an `IStream`, a
  window procedure — so the crate holds that surface and nothing else; everything
  it draws is safe code in `review-preview` over the same `Renderer` the viewer
  uses. Every entry point runs inside `guard::guarded`, which turns a panic into an
  `HRESULT`, because a panic unwinding into a COM vtable shim aborts a process
  Explorer owns (D24).
- **The Quick Look extensions' dylib** (`crates/shell-quicklook`). A C ABI is raw
  pointers by definition — paths, out-images, an opaque handle, a callback and its
  context — so the crate holds that surface and nothing else; the Swift extensions
  are AppKit glue over it, and everything drawn is safe code in `review-preview`.

Every unsafe in `render` touches only GPU plumbing — never model geometry, camera
math or material logic, which stay safe.

**10. `model` is host-agnostic.** It depends only on `glam` and `libm` (pure
maths, for `exact`'s same-bits-everywhere functions) — no GPU API, `egui`,
`winit` or importer types. A format's own data it must carry (glTF's `extras`
and materials, in `GltfSource`) is kept as plain text and numbers, never as the
parser's types. This is what kept the renderer swappable (wgpu → D3D11
→ sokol_gfx); do not add rendering or UI dependencies to `model`.

**11. GPU structs are `#[repr(C)]` plus `bytemuck` `Pod`/`Zeroable`.** Match the
shader's uniform-block and vertex-input layout exactly (std140's 16-byte block
packing); do not reorder fields without updating `review.glsl`. Nothing about this
is caught at run time: a uniform upload is sized from the Rust struct and only
rejects a payload *larger* than the block, so a field added on one side alone
uploads happily and the shader reads every later field shifted.

Every such struct therefore carries **two** `const` assertions beside it: a
literal `size_of::<T>() == N`, and `size_of::<T>() == size_of::<generated::T>()`
against shdc's reflection. The second is what pins the invariant to the *shader*
rather than to a hand-typed number. Add both with the struct; they are the only
thing that turns this invariant into a build error. Vertex attribute locations are
pinned the same way, by a test asserting the generated `ATTR_*` constants against
the layout every program sharing `vs_main` expects. Within the scene programs
each uniform block has its own slot (scene VS 0, scene FS 1, material 2), so a
scene draw never binds one slot to two structs. The single-purpose programs —
post, GTAO, the depth chain, Tex, egui, the bake — each bind their own block at 0,
and nothing draws with two of them at once.

**12. No inline user-visible strings; one documentation source.** Every string a
user can read — a label, a tooltip, a panel title, a notice, a dialog title or
filter, the window title, a menu item — is a Fluent message in
`crates/localization/locales/<lang>/*.ftl`, reached through a **generated typed key**
(`keys::<file>::NAME`, or the typed formatter for a message that takes variables:
a function for one, a struct naming each for more), never a literal at the call site.

`review-localization-build` turns the English catalog into those keys inside each
consuming crate at build time, so a key that does not exist is a compile error and
one that nothing names is a `dead_code` warning that `-D warnings` turns into a
failed build. A message that takes variables gets no key constant at all, only its
typed formatter — so the formatter is what goes unused, and is reported, when no
screen shows the message. `crates/localization/tests/no_inline_strings.rs` parses
every crate a user reads text from (its `SCANNED` list) and fails on a literal
handed to any text sink — egui's widgets and builders, `painter.text`,
`LayoutJob`, the window title, a printed line — or routed there through a `let` or
a formatter's value; it carries self-tests for each sink, since a gate that
silently misses one is worse than none, and reports a file it cannot parse rather
than passing it. A literal that genuinely is not user-visible is marked
`// localization: exempt <reason>`.

Widgets take `impl Into<egui::WidgetText>`, into which a `Key` converts, and a
runtime value — a file name, a count — is formatted *through* a message with a
variable rather than concatenated beside one. A control's tooltip is a `Tip`: a
title, a paragraph saying what the control is for, and a link to its manual page.

**Catalog and manual are written in characters a keyboard can type**, and two
tests keep them that way (`localization/tests/typeable_characters.rs`,
`help_pages.rs::every_page_is_typeable_ascii`): a hyphen for every dash, three
dots for an ellipsis, `x` for a multiplication sign. Typographic punctuation
cannot be typed by whoever edits the line next, so it comes back mixed with the
ASCII equivalent one line up; it is invisible in a diff; and it depends on the
bundled fonts having the glyph, which is exactly what made Fluent's own isolation
marks render as tofu. Icon glyphs are not catalog text and are exempt — the Opt
stack's reorder arrows, the remove mark, the Help window's Back arrow — because
they stand in for icons and have no ASCII form that does not look broken.

**A catalog is wrapped for reading, and the runtime unwraps it.** Fluent keeps
every newline a multiline value was written with, so a description wrapped at the
file's margin arrived as hard lines and broke a tooltip a third of the way across
its width. `review_localization`'s `unwrap_source_wrapping` applies markdown's rule
instead: a single newline is the source's wrapping and becomes a space, a blank
line is a deliberate paragraph break and survives. Text reaches a widget as one
run and the widget breaks it where it actually runs out of room.

**Errors are the one deliberate exception.** `ImportError`, `OptError`
and `GpuError` keep their English `Display`: they are diagnostics, they
are what a bug report quotes, and their crates must not learn about catalogs to
say them. `app` localizes the *lead* line and passes the diagnostic through as
`{ $detail }`; the optimizer and audit errors a user can act on get their own
text in `review-labels`. What a run or an export has to *say* — a warning, a note
about what the file lost — is not an error, so it is a typed value
(`review_optimize::OptWarning` / `ExportNote`) that `review-labels` renders through
the catalog, exhaustively. Enums in `render` / `optimize` / `model` / `import` keep
`label()` as a stable English identifier for logs and reports, and get their
display name through `ui`'s `labels.rs` map — which is exhaustive, so a variant
added upstream is a compile error rather than an English word on a translated
screen.

**The manual is written once.** It is the mdBook under `docs/book/src/<lang>/`,
and that same markdown is embedded into `ui` at build time and shown by the Help
window, by every panel's `?`, and by `F1`. A page is addressed by its file path
(`Page::PanelsAmbientOcclusion`), so a panel naming a page that does not exist, or
a page linking to one, is a build error rather than a 404 on the published site.
Only images ship on disk (`docs/<lang>/images/`, found by `app`'s `docs_dir()`);
the text never depends on the install being intact.

---

## Settled decisions

These were argued once and are not worth reopening without new evidence.

**Spend development time freely to make the release runtime fast, efficient and
accurate.** Offline and bake-time cost — CPU, wall-clock, build complexity — is
*not* a constraint; the shipped binary's speed, memory and VRAM footprint, and
output accuracy are what matter. Always prefer the highest-quality,
most-precomputed option for anything done ahead of runtime: the IBL maps are baked
offline with no startup precompute, and the BC6H cubes use the encoder's slowest,
**highest-quality** profile, because that work happens once on a dev machine and
only sharpens what runs. The UV checker follows the same rule at build time: its
mip chains are BC7-encoded in `render`'s build script rather than built when the
checker is first shown.

**Native stack: direct winit plus sokol_gfx as the one drawing API on Windows,
macOS and Linux** (Direct3D 11, Metal and Vulkan underneath, D28), with one small
device and swapchain leaf per OS. Not `eframe`, not wgpu, and not a second native shell
per platform. `egui` is an overlay drawn by our own sokol renderer.

The renderer was migrated off wgpu first, to shrink the shipped binary, startup
time and baseline RAM — one device creation instead of probing every DX12 adapter.
The workspace carries **zero** wgpu, naga or egui-wgpu (`pollster` arrives on Linux
alone, as `rfd`'s way of waiting on the desktop portal, not wgpu's). That ban stands,
and so does the "no second shell" one: **do not reintroduce wgpu, and do not add a
per-OS renderer.** Anything sokol genuinely cannot do becomes a named leaf beside
the device (mips, timestamp queries, readback, exact MSAA counts), not a fork.

**UI chrome uses egui's native windowing** (`Window` / `Panel`) and stock widgets
(`Grid` / `Slider` / `DragValue` / `ComboBox`), styled from egui's default
`Visuals::dark()` plus a few theme-token overrides. The old hand-rolled
`egui::Area` and pixel-rect panel system is gone; do not bring it back. Styling
exceptions: keep the bundled Inter (proportional) and JetBrains Mono fonts, and
numeric value boxes (`DragValue`) render in monospace while everything else is
proportional.

**The internal format is our own `ModelData` superset** — flat parallel buffers
plus original face topology plus source stats. Two formats are read, each into
`ModelData` directly: FBX by vendored ufbx through a single C bridge, and glTF
(`.gltf`, `.glb`) by the `gltf` crate in safe Rust (`import/src/gltf/`, D29). Do
not convert one into the other on the way in: a glTF detour drops an FBX's quad
topology and changes its vertex counts, and an FBX one would drop glTF's extras
and custom attributes.

**Shading is one scene program** (`@program mesh`) covering the shaded, unlit,
wireframe, uv-checker and vertex-colour paths; tone mapping and sRGB encoding live
in the `post` program, and every line — the wireframe and every overlay —
is a depth-tested screen-space quad, antialiased by its own shader and so drawn
single-sample after the MSAA resolve rather than in the multisampled pass. The floor
grid draws there too, but has no geometry: `@program grid` rules the plane y = 0 per
pixel over a fullscreen triangle, which is how it has no end. The two views that draw
every edge of a mesh, the wireframe and the UV layout, are lists of its corners that
the shader looks up, and it leaves out most of the edges too short to be told apart
([GOTCHAS.md](GOTCHAS.md#a-view-of-every-edge-is-sized-for-millions-of-them)). The whole set is generated per backend by sokol-shdc and compiled
offline to committed bytecode by `build.rs`; the runtime does no shader
compilation. The Tex image is drawn by its own minimal fullscreen-triangle
pipeline, outside the scene MRT and tonemap path, so channel isolation is a
uniform swizzle and the displayed texel equals the stored texel.

**Crate boundaries are load-bearing** (invariants 2, 9, 10). Keep them.

**Retopology is ours, in Rust, and the vendored engines are gone.** Remesh was
built on Instant Meshes (triangles, mostly quads) and QuadriFlow (only quads)
behind a C++ bridge. Three things made that untenable and none was tunable: a
field extraction *synthesizes* a surface, so on the thin open shells game assets
are full of it tore holes; neither engine took a cancel hook, so an edit mid-run
waited out the object in the solver; and QuadriFlow was serial as vendored while
Instant Meshes' field solve gave a different mesh per thread count.
`crates/optimize/src/remesh/` replaces all of it: partition the surface into even
regions and **collapse** each one to a vertex. A collapse only ever removes edges
from a mesh that was already whole, so it cannot open a hole or drop a border —
which is the entire point. Its parallel stages sweep fixed chunks, it is
cancellable between passes, and it gives the same mesh at any thread count, so `Reproducible` and
`Thorough layout` are gone as settings rather than defaulted. **Do not
reintroduce a vendored retopologizer.** Two consequences are load-bearing and
documented for users in `docs/book/src/en/opt/remesh.md`: a rebuild can never
produce *more* faces than the input has, and its face sizes are less uniform than
a lattice-based extraction's ([GOTCHAS.md](GOTCHAS.md#remesh)). Quads are real:
`remesh/quads.rs` pairs the finished triangles up, guided by the cross field.

Two papers were assessed as replacement engines (2026-09-19) and neither is
adoptable. *SQuadGen* (arXiv 2604.27329, MIT, microsoft/SQuadGen) is an
802M-parameter diffusion model needing CUDA 13 and PyTorch on Linux and 30-60 s
per shape on an A100, and its stated scope is coarse, simple base layouts —
detailed geometry is filtered out of its training data. *LATO* (arXiv
2603.06357) is a mesh *generator*; even geometry-conditioned its fidelity to the
input is a Hausdorff distance of 0.08 of the shape's extent, orders of magnitude
worse than what `tests/remesh_fidelity.rs` measures here. Three classical parts
of SQuadGen are worth keeping in mind: its extraction (seeded region growing plus
feature-aware shortest-edge collapse) is structurally what `remesh/` already
does; its refinement ends with a nearest-point projection onto the input, which
we **measured as harmful** ([GOTCHAS.md](GOTCHAS.md#snapping-the-rebuild-back-onto-the-source-surface-makes-it-worse));
and its dataset-side quad recovery — rectangularity-sorted edge merging,
direction-aligned loop growing, loop shifting, a Blossom-Quad fallback — is a
licence-clean, non-neural triangle-to-quad converter and the best candidate if
the quad merge is ever extended.

**Engine-cooking workflows are intentionally not a goal**: no KTX2, no platform
texture formats, no compression settings. Artists test *source* assets (PNG, TGA,
…). A DDS is read like any other texture, because fire-decode reads it — an FBX
exported from an engine's content folder often names one — but the viewer decodes
it to plain RGBA8 and never cooks or recompresses anything. We do use GPU block
compression internally — the baked IBL cubes are BC6H and the UV checker's chains
BC7 — but those are our own bakes, not an import path.

---

## Platform decisions

The cross-platform work was planned as a numbered list of decisions, and source
comments cite them by number (`D9`) or, for the structural rules below the
table, by name (`Platform decisions: one swapchain pass`). This is what each
one settled.

| # | Decision |
| --- | --- |
| D1 | sokol_gfx is the one drawing API on both OSes, with a small device/swapchain leaf per OS — not wgpu, not a renderer per platform. |
| D2 | A measured performance gate (`--gate-out`, `scripts/gate.{ps1,sh}`): interleaved release launches of two builds compared on startup, frame time, RAM and VRAM. |
| D3 | egui is drawn by our own sokol renderer (`egui_sokol.rs`), replacing `egui-directx11`. |
| D4 | One annotated-GLSL shader source (`review.glsl`) compiled per backend by sokol-shdc. |
| D5 | Shader bytecode is committed per host and its freshness judged by **content hash**, not timestamps — mtimes stop meaning anything once two hosts commit blobs. |
| D6 | Dropping `egui-directx11` also unpinned egui, which that crate had held at 0.33. |
| D7 | Mip chains are generated on the CPU; sokol has no `GenerateMips`. sRGB is averaged in linear light so the result matches what the hardware produced. The builder is fire-decode's (its `mips` feature, FD11). Each chain is built once per decoded image and kind of upload (`DecodedImage::mips`), on the decode workers for a model's own textures and a reload, and kept with the image. |
| D8 | GPU bring-up starts on the first line of `main`, on its own thread, and is joined when the window appears. |
| D9 | Native dialogs run on a worker thread and answer through the event loop; a modal run loop entered from a winit callback aborts the process on macOS. |
| D10 | File commands chord with the **primary** modifier — `Ctrl` on Windows and Linux, `Cmd` on macOS. `app`'s `shortcuts::primary_held` matches it; `ui`'s `primary_modifier()` is the one place that names it on screen, passed into a message as a variable, so no label hard-codes "Ctrl". |
| D11 | macOS builds are Apple silicon only, so the packaging script checks the binary's architecture rather than producing a universal binary. |
| D12 | The macOS build is signed and notarized by hand on the dev Mac (`scripts/build-mac.sh`, the twin of `packaging/build-windows-installer.ps1`), and its file types are `LSHandlerRank = Alternate`: the viewer volunteers in Open With without taking one from whatever already owns it. |
| D13 | Windows first, then macOS: the shared code and the gate risk were in the Windows migration, and the Mac is leaves plus packaging. |
| D14 | A model opened from Finder arrives as an Apple event, not `argv[1]`; without the open hook the file association does nothing. |
| D15 | The macOS menu bar is a second door onto the existing commands, never a second implementation; its items route through the event loop rather than acting in the callback. |
| D16 | Trackpad pinch zooms the camera. A pinch delta is a scale *fraction*, so its constant is what a whole gesture is worth, not a per-notch step. Two fingers sliding pan it, in every viewport of the viewer; a wheel zooms. `Pointer::scrolled_by_fingers` tells them apart, by the beginning and end only fingers have (GOTCHAS, The chrome). |
| D17 | Window placement is saved under the OS config directory (`%APPDATA%\3D Review`, `~/Library/Application Support/3D Review`). |
| D18 | GPU timing is a per-OS leaf beside the device (timestamp and disjoint queries), since sokol has no notion of it. |
| D19 | The IBL precompute is offline only, behind the `bake` feature, on a headless sokol device; image readback is another per-OS leaf. |
| D20 | The swapchain is plain UNORM, not an sRGB format — the flip model disallows `*_SRGB` — so the composite, egui and Tex shaders encode sRGB themselves. |
| D21 | `vendor/sokol-rust` is a pinned upstream checkout, `exclude`d in the root manifest so `-D warnings` does not lint it. `--exclude` on the command line is not enough: cargo lints every path dependency inside the workspace directory as local. |
| D22 | Textures decode through fire-decode, a git dependency (fire-decode plan, step 4). psd_sdk still compiles from source, inside it; the HEIF stack (libheif, libde265, dav1d) arrives as prebuilt static libraries committed in its tree, built `/MT` on Windows and for macOS 11. They are the first LGPL code in the binaries (libheif, libde265), statically linked under the relink terms in `docs/THIRD-PARTY-NOTICES.md`. |
| D23 | Explorer integration is a COM DLL over a shared, safe core (`crates/preview`) that the macOS Quick Look extensions call too, through a C-ABI dylib (`crates/shell-quicklook`) and two Swift app extensions. The thumbnail provider is **stream-initialized and isolated** in Explorer's COM Surrogate, and accepts that a stream has no directory: textures beside the model reach the preview pane, not the thumbnail (measured alternatives in GOTCHAS), and a `.gltf` with its mesh in a file of its own has a preview and no thumbnail. The preview handler gets a `prevhost.exe` of its own AppID and a window thread of its own. Both render offscreen and read back. |
| D24 | Every binary unwinds on panic. The shell DLL and dylib build with the `release-shell` profile, so `guard::guarded` answers a panic with an `HRESULT` (or a fallback) instead of aborting a surrogate Explorer shares with other vendors' handlers. The viewer's `release` profile unwinds too, so fire-decode can turn a decode's panic into an error (its FD7) and `review-import` one of a model reader's; the hook `review-log` installs in a release viewer (`install_aborting`) still aborts on every other panic. `review3d-cli` installs no hook: a panic while it works on a model fails that model (`review-batch`'s `run.rs`), and one anywhere else exits with code 101. |
| D25 | Every Windows binary links the C and C++ runtimes statically (`-C target-feature=+crt-static` for `x86_64-pc-windows-msvc` in the committed `.cargo/config.toml`; FD20 in fire-decode's plan). The vendored C++ made the viewer import `MSVCP140.dll`, and no installer ships the redistributable, so a clean machine could not start it; the shell DLL also must not pick up whatever `msvcp140.dll` another vendor's handler loaded into the shared surrogate. Everything `cc` builds follows the flag (`/MT`), and the one prebuilt set, fire-decode's HEIF libraries, is built `/MT` for it (its `heif-sys` refuses a Windows build without `crt-static`). The gate is the import tables of every shipped `.exe` (D33) and `review_shell.dll`: no `MSVCP140`, `VCRUNTIME140*` or `api-ms-win-crt-*` entry. A `RUSTFLAGS` environment variable replaces the config's list, so it must repeat the flag. |
| D26 | Linux (x86_64) is a third host, added beside Windows and macOS and never in place of either: Windows stays first (D13), and every change still builds and passes there. The console tool builds on Linux unchanged, since the Windows-only code on its path was already behind `cfg` for macOS. `scripts/build-linux.sh` packages it and the viewer as a tarball with no installer (unpack anywhere; both binaries are at the folder's top, and the manual's pictures, once it has any, in `docs/` beside them), reproducible to the byte. glibc and `libstdc++` are the system's, so the binary runs on distributions at least as new as the build machine's (the script prints the glibc floor); a build for older ones is made on an older one. The viewer runs on a Vulkan leaf beside `d3d11.rs` and `metal.rs` (D28). Its settings are under `~/.config/3D Review` and its logs under `~/.local/share/3D Review/logs`, where `dirs` puts them. |
| D27 | The same input and settings write the same bytes: on every run, at any thread count and on every OS. Nothing written may depend on the clock (the FBX export pins every date to the Unix epoch), on `HashMap` order, or on how work fell across threads (`parallel.rs`'s fixed chunks), and nothing on the platform's maths library: a sine, arccosine, power or logarithm whose value reaches a file or a report goes through `review_model::exact` (the pure-Rust `libm` crate) rather than `f32::sin` and its kin, which call glibc, the Windows CRT or Apple's libm, free to round the last bit differently. The vendored C and C++ (ufbx, ufbx_write, meshoptimizer) build with `-ffp-contract=off` (MSVC: `/fp:precise`), so no compiler fuses `a * b + c` into one FMA - Clang's default on Apple Silicon - where another does not. Rust never fuses on its own. `review-cli`'s `tests/determinism.rs` runs `optimize` over the fixtures and checks every file's SHA-256 against `tests/determinism.sha256`, recorded on one OS and checked on the others; a mismatch there is a rounding difference between two compilers or maths libraries, to be found and removed, not re-recorded. The one thing that differs between versions is the version the files carry; the test pins it with `REVIEW_WRITTEN_VERSION`, so a release changes no hash. |
| D28 | The renderer on Linux is sokol_gfx's **Vulkan** backend (1.3, plus `VK_EXT_descriptor_buffer`), on a third leaf, `rhi/backend/vulkan.rs` (over `ash`), twin of the other two — not GL. Its SPIR-V is compiled by glslang inside sokol-shdc when `scripts/gen-shaders` runs, into a reflection of its own (`generated/review_vk.rs`, the only one Linux compiles, so no other OS carries it), which keeps D4/D5's promises — a broken shader fails before the build and nothing compiles one at run time — with no blob for `build.rs` to make. The vendored sokol-rust's build script gains the backend (vendor/NOTICE.txt), since upstream's has none. A device is picked the way D3D11 falls back to WARP: discrete GPU, integrated, then a software rasterizer such as Mesa's lavapipe, which is also what renders on a machine with no GPU at all. sokol names no native image here, so the IBL bake's readback (D19) is unavailable and the bake stays a Windows job; the windowless backbuffer is an image of the leaf's own. HEIC / HEIF / AVIF decode only where fire-decode vendors libheif (Windows, macOS), and are reported unsupported on Linux until it vendors a Linux stack. |
| D29 | **glTF is a first-class format, read in safe Rust** (`gltf` crate, `import/src/gltf/`) beside ufbx, into the same `ModelData`. Its application attributes (names starting `_`, any component type) are carried exactly as raw 32-bit words (`ModelData::custom_attributes`), never blended: the optimizer keeps them as a fixed-width table on every `Submesh` and in `row_ids`, so vertices that differ in one are never merged and the line between them is a seam the simplifier keeps; Remesh and Convex Hull give each new face the words of the source triangle nearest its centre, as they do its material. What glTF says that `ModelData` has no field for - `COLOR_0`'s stored type, extras, materials with their textures, each vertex as stored - is kept verbatim in `GltfSource` as text and numbers (invariant 10), for the glb writer to write back unchanged. The writer (`export/glb.rs`) writes an untouched vertex with the values the file stored rather than undoing the world bake and the V flip, neither of which is exact in floating point; so a glb through a stack that changes nothing reproduces itself byte for byte (`optimize/tests/glb_export.rs`), and CAD parts Blender wrote come back with every triangle, attribute, transform and extra as they were. |
| D30 | **UV unwrapping is our own pipeline; xatlas only packs.** Seams, seam placement, flattening (LSCM, then as-rigid-as-possible) and the tiled layout are ours, in safe Rust, deterministic in `f64`; xatlas (MIT) packs the finished charts through its UV-mesh API. It is compiled single-threaded with `XA_DEBUG=0` and `NDEBUG` in every profile, its four transcendentals redirected to `libm` (patch P1) so its bytes are the same on every OS. P5 makes the packer's 90-degree option a rotation: it was a transpose, which mirrored a chart, and a mirrored chart flips its tangent space and paints backwards. P2 (an orthogonal projection kept only when all but exact) and P4 (OpenNL's row comparator, which never returned a negative value, so MSVC's `qsort` left rows unsorted and Windows wrote different UVs) sit on xatlas's own charting and LSCM, which the Unwrap no longer calls; P3, which let that charting grow whole islands, is withdrawn. xatlas's segmentation was the slow part and the poor one: 324 s on a 614,000-triangle scan, and 148 charts on the Suzanne test model, 95 of them slivers; merged back within a stretch limit from our own atoms, Suzanne was 28 islands at the default settings with seams wherever the merging stopped, and 14-16 triangles stretched across the atlas by a seam inside a quad; with seams placed top-down (cheapest where they show least, branches only from cone-like points, a split only where branching stalls, no seam inside a polygon) it is 14 at the default limit of 1.2, none of them crossing. On scans with doubled faces and saddles everywhere it splits more than the merge did (the Triceratops fossil 445 islands to about 900); see GOTCHAS. On a kit of CAD parts (`common::cad_kit`, kept outside this repository; those tests are ignored by default), against Blender's minimum-stretch baseline, cut into CAD regions (`cad_islands("_CAD_REGION")`: faces joined across straight tangent edges, decided by the CAD exporter on the exact surfaces): stretch p95 1.000 on every mechanical part's levels and 1.18-1.31 on a doubly curved shell (Blender 1.26-1.33; xatlas's own islands were 1.16-1.25), density spread narrower everywhere, and on a filleted part 41 islands where one per CAD face gave 56; `optimize/tests/unwrap.rs` holds it. |
| D31 | **`review3d-cli render` runs a separate render engine** (`crates/snapshot`, which builds `review3d-render`) found beside the CLI - beside the binary itself, since the Mac app and the Linux install put a link to it on the PATH and macOS gives `current_exe()` as the link - and hands it one job, with every option read and every model found by the CLI as for its other commands (`review_batch::render` is what the two say to each other). Linking the renderer into the CLI would make every command load the GPU stack - on Linux, the Vulkan loader - so `optimize` on a headless build machine would need a library it never uses. |
| D32 | **On Linux, `cargo xtask register` installs a checkout's release build for the current user**, and `cargo xtask unregister` removes it; Windows and macOS keep Setup and the .dmg. It needs no root, and everything goes under `~/.local`. The folder the tarball holds (D26), laid out by `scripts/build-linux.sh --stage` so an install and the tarball cannot differ, goes to `~/.local/lib/3d-review`. It replaces the previous install by a rename, so a running viewer keeps its files. `3d-review` and `review3d-cli` are symlinks to it from `~/.local/bin`, rather than copies, because the viewer finds the manual's pictures beside its executable and the CLI finds its engine beside its own (D31), and `current_exe()` resolves the link. Under `$XDG_DATA_HOME` it adds `3d-review.desktop` (named after the window's Wayland app id, so the desktop matches the window to the entry), hicolor icons scaled from the logo, and the FBX file type: shared-mime-info has none, so the install declares `application/vnd.fbx`, the name F3D uses, so that the two share one type rather than competing over `*.fbx`. glb and glTF are shared-mime-info's `model/gltf-binary` and `model/gltf+json`. All three are made the default through `xdg-mime`, and register checks that each one took. `unregister` removes only what register wrote: a PATH link only if it points into the install, the folder only if it holds both binaries, and the entry's id from every `mimeapps.list`, so each type falls back to the desktop's next choice. The settings and logs (D26) stay. The tool is an xtask rather than a script because it scales the icons and edits `mimeapps.list`. |
| D33 | **What a release ships is one list**, `programs` in `product.json`: the cargo package, the program's name and, for one that ships on a single system, `on`. The packaging scripts of all three systems, `scripts/dev-app.sh` and the Windows installer build, check, sign and pack from it (`scripts/programs.sh` reads it for the shell scripts). `presets` beside it names the folder of starter presets, which every system's release carries. Each program is built in a cargo run of its own: built in one, they share every feature any of them turns on, and the console tool would link the interface library only the viewer needs. `xtask/tests/shipped_programs.rs` fails on a program the workspace builds that is neither listed nor named there as one that never ships, and on a system whose release leaves the presets out. Every script used to keep its own list, and the macOS app went out without the render engine (D31). |

The structural rules the decisions add up to:

| Rule | What it says |
| --- | --- |
| **`rhi` owns the backend** | Nothing outside `render/src/rhi/` names an `sg::` type, a backend pixel format or a window handle. Every resource goes through a wrapper, every format is `Format`, every failure is a `GpuError`, and invalid input (a zero dimension, a refused drawable) is an error there rather than a sokol validation abort. |
| **One swapchain pass** | Exactly one swapchain pass per frame — Metal presents inside `sg_end_pass`, so a second one would double-present. Everything a `Renderer::render_*` draws onscreen is therefore recorded as a deferred `SwapchainJob` and replayed when that pass opens; offscreen passes are issued directly. |
| **Platform leaves** | The complete inventory of per-OS code: `rhi/backend/{d3d11,metal,vulkan}.rs` (device, swapchain, GPU timer, bake readback), `crates/shell-macos` (open-file events, menu bar, CLI-on-PATH link), `crates/shell-windows` (Explorer's thumbnail provider and preview handler), `crates/shell-quicklook` (the Quick Look extensions' dylib and their Swift sources), the startup window's show state (`import/src/startup.rs` reads the Windows launch hint and shows the window in one step; `app/window_state.rs`'s `FirstShow` / `reveal_startup_window` create it hidden on Windows and hand it over), and the packaging scripts. Elsewhere an OS is named only for a convention, never a capability: the primary modifier (`app/shortcuts.rs`, `ui/lib.rs`), where per-user files live and how paths compare (`app/logging.rs`, `window_state.rs`, `paths.rs`), who centres the first window (AppKit does it on macOS; `window_state.rs`), and the file dialog's owner window on Windows (`app/dialog.rs`). |
| **Toolchain** | `rust-toolchain.toml` tracks stable rather than pinning a version, and shader edits are the only thing that needs a platform shader compiler (D5): a checkout that does not touch `review.glsl` builds from the committed bytecode. |
