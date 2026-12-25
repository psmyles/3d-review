# 3D Review

3D Review is a viewer for 3D models made for game development workflows. You drop
an FBX or glTF file on the window, turn the model around, and look closely at how
it was built: its shape, its texture layout, its materials and textures, its
skeleton and its animations. It checks the model for the problems a game engine
would trip over, and when you are happy with what you see, it can make the model
lighter for a game to draw and save it back out. A command line tool does the
checking, the optimizing and the pictures for whole folders at a time.

If you have used tools like Autodesk FBX Review or F3D, this will feel
familiar. If you are new to 3D, that is fine too: the manual explains things
as it goes.

It runs on **Windows, macOS and Linux** from one shared codebase. It is written in
Rust, using `winit` for the window, `sokol_gfx` to talk to the rendering backend
(Direct3D 11 on Windows, Metal on macOS, Vulkan on Linux), `egui` for the buttons
and panels, and `ufbx` to read FBX files. It is built to be quick: quick to start,
quick to open a file, and quick to show you the result of a change.

**[Read the manual](https://psmyles.github.io/3d-review/)** - or press `F1`
in the app, which opens the same pages right next to your model.

---

## What it does

|                                                                      | |
| -------------------------------------------------------------------- | --- |
| **[Getting a model in](docs/book/src/en/getting-a-model-in.md)**     | Drag and drop, a file dialog, a double-click, or the command line. The model appears as soon as it can be drawn, while the rest loads in the background. FBX, glTF and glb. |
| **[Five workspaces](docs/book/src/en/workspaces.md)**                | 3D for the model, UV for the texture layout, Tex for the images, Opt for making it lighter, Aud for finding what is wrong with it. |
| **[The 3D viewport](docs/book/src/en/viewport.md)**                  | Orbit, slide, zoom and fly the camera, in a natural or a flat technical view, with framing that follows what you select. |
| **[Shading and review modes](docs/book/src/en/shading.md)**          | Wireframe, unlit or fully lit; the file's own materials, plain grey clay or one color per part; a checkerboard; vertex colors; a bone-weight heat map; and a view of each shading ingredient on its own, for tracking down a bad normal map. |
| **[Debug overlays](docs/book/src/en/overlays.md)**                   | Face and vertex normals, a bounding box with its size on the edges, texture seams, the pivot and the skeleton. Every one of them moves with an animated model. |
| **[Rendering quality](docs/book/src/en/rendering-quality.md)**       | Lighting from real photographed environments, soft shadows in corners that clean themselves up while the view is still, five tone-mapping recipes, and edge smoothing. |
| **[Outliner and Inspector](docs/book/src/en/outliner-inspector.md)** | The list of parts, materials and animations on the left; facts about the selection and a live material editor on the right. |
| **[Materials and textures](docs/book/src/en/materials.md)**          | Seven material slots with per-channel routing, a shared texture pool, and PNG, JPEG, TGA, TIFF, PSD, DDS, OpenEXR, HDR, HEIC, AVIF and more read directly. The textures a file names are found and loaded with it, and reload by themselves when you save them. |
| **[Skinning and animation](docs/book/src/en/animation.md)**          | Bone-driven bending done on the GPU, whole-part animation and blend shapes, every animation in the file as a clip, with playback controls. |
| **[Model statistics](docs/book/src/en/stats.md)**                    | Only real measured numbers: the artist's own point count next to what a game really has to store, and the gap between them. |
| **[Opt](docs/book/src/en/opt/index.md)**                             | A list of [meshoptimizer](https://meshoptimizer.org/) operations you can reorder, plus remeshing, wrapping, unwrapping and baking of our own; per-part exclusions, a side-by-side or ghosted comparison, and an FBX or glb export that keeps everything you did not change. |
| **[Aud](docs/book/src/en/aud/index.md)**                             | Every model you open is checked against the engine it is going to, Unity, Unreal or a profile of your own. Each problem is listed, shown on the model and explained, with what to do about it. |
| **[File Explorer and Finder](docs/book/src/en/explorer.md)**         | On Windows and macOS, thumbnails of your models, and a live preview you can orbit and zoom - drawn by the viewer's own renderer. |
| **[The command line](docs/cli.md)**                                  | `review3d-cli` optimizes, checks, measures and renders models without opening the viewer, for scripts, build pipelines and commit hooks. |

This tool is for looking at the original artwork, so formats made for a game engine
are deliberately left alone. KTX2 textures are not read, and while a DDS is shown like
any other picture, nothing is ever compressed or cooked for an engine.

## Keyboard and mouse

The full list is in [the manual](docs/book/src/en/keyboard.md). The ones worth
knowing before you start:

| Key             | What it does                                                   |
| --------------- | -------------------------------------------------------------- |
| `F`             | Frame the model, or the selected part                          |
| `1` / `2` / `3` | Wireframe only / Unlit / Shaded                                |
| `` ` ``         | Show or hide the wireframe on top of the model                 |
| `F1`            | Open the manual, at the page for whatever is under the pointer |
| Primary + `O`   | Open a model                                                   |

Primary is `Ctrl` on Windows and Linux and `Cmd` on macOS.

---

## Building

This section is for people who want to build the viewer from its source code.
If you just want to use it, download a release and skip ahead.

**Every platform:** the 3D models and textures are stored in
[Git LFS](https://git-lfs.com), so install it (`git lfs install`) before you
clone. Without it you get small pointer files where the files should be, and
the build fails, because it reads the UV checker textures.

**Windows:** build from an **x64 Native Tools Command Prompt for VS 2022**, so
the Microsoft C compiler (`cl`) is available and the bundled C code can
compile.

**macOS:** the Xcode Command Line Tools are enough for a normal build. The
full Metal toolchain (`xcodebuild -downloadComponent MetalToolchain`) is only
needed if you want to _edit_ shaders.

**Linux (x86_64):** GCC (or Clang), the usual build tools, and the Vulkan
headers and loader: `vulkan-headers` and `vulkan-loader-devel` on Fedora,
`libvulkan-dev` on Debian and Ubuntu. `vulkan-validation-layers` is worth having
too: a debug build turns the validation layer on when it is installed. The viewer
draws through Vulkan 1.3, so it needs a GPU driver that offers it (any current
NVIDIA, AMD or Intel one) or Mesa's software lavapipe. HEIC, HEIF and AVIF
textures are not read on Linux yet.

```
cargo run -p review-app            # launch the viewer
cargo check --workspace            # fast type check
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
cargo test --workspace             # every crate's tests
cargo build --release
```

`scripts/check.ps1` (or `check.sh`) runs every check in one go: formatting,
lints, tests and the shader freshness check. It sets
`REVIEW_REQUIRE_FIXTURES=1`, so a test that cannot find its sample file or its
bundled library fails instead of quietly skipping. Pass `-AllowSkips` /
`--allow-skips` on a checkout that genuinely lacks them, and `-NoGpu` / `--no-gpu`
on a machine with no graphics device. GitHub runs the same script on Windows, macOS
and Linux for every push to `main` and every pull request.

You need Rust 1.99 or newer, edition 2024.

On macOS, `scripts/dev-app.sh [--debug] [model.fbx]` wraps the built binary in
an unsigned `.app` and launches it. That is the only way to try the menu bar,
the Dock and opening from Finder, because a bare executable gets none of them.

### Bundled code

These libraries are in the repository, and the build scripts compile them from
source. Textures decode through [fire-decode](https://github.com/psmyles/fire-decode),
a git dependency: psd_sdk compiles from source inside it, and the HEIF stack
(libheif, libde265, dav1d) arrives prebuilt with it, so there is still nothing to
install.

| Tree                        | What it is                                                                                    |
| --------------------------- | --------------------------------------------------------------------------------------------- |
| `third_party/ufbx`          | Reads FBX files                                                                               |
| `third_party/ufbx-write`    | Writes FBX files for the Opt export (with a documented set of patches - see its `NOTICE.txt`) |
| `third_party/meshoptimizer` | The Opt operations                                                                            |
| `third_party/xatlas`        | Cuts and flattens UV islands for the Unwrap operation (patched - see its `NOTICE.txt`)        |
| `vendor/sokol-rust`         | Talks to the GPU                                                                              |

### Shaders

There is one shader source file, `crates/render/src/shaders/review.glsl`, holding all
of them. `scripts/gen-shaders.sh` (or `.ps1`) turns it into the checked-in
per-platform sources, and the build script compiles this machine's half to committed
bytecode (`fxc` on Windows, `xcrun metal` on macOS), but only when one is out of date
and the compiler is available. Linux has nothing left to compile: its SPIR-V comes out
of the first step. Nothing compiles a shader while the viewer runs, and a broken shader
is a build error.

Because Windows and macOS each commit their own bytecode, a shader edit made on one
leaves the other's stale until that machine rebuilds. A manifest records a hash of
each generated source and of the bytecode built from it, and the packaging scripts
refuse to build a release on a mismatch.

### Text and the manual

Every piece of text a user can read is a message in
`crates/localization/locales/en/*.ftl`, reached from code through a key generated at
build time. A key that does not exist is a compile error; one that nothing
uses is a warning; and a plain string written at a call site fails
`cargo test`. English is the only language so far. Adding another is a new
directory beside `en`, and the build script reports what is not translated
yet.

The manual is the mdBook under `docs/book/`. The same pages are published to
GitHub Pages by CI **and** compiled into the viewer, which is what the Help
window and every panel's `?` show. Adding a page means adding a `.md` file
and a line in `SUMMARY.md`; naming it from code is then checked by the
compiler.

```
cargo install mdbook --locked
mdbook serve docs/book              # preview the site at localhost:3000
```

### Baked assets and packaging

The lighting maps and the environment preview pictures are committed and
built into the binary, so they must exist before `cargo build`. The scripts
under `packaging/` regenerate them, and the Windows installer build runs them
for you.

`cargo run --release -p review-render --features bake --bin bake_ibl` rebuilds
the lighting maps. It needs a real GPU.

- `packaging/build-windows-installer.ps1` builds the Windows installer, File
  Explorer extension and updater included, as
  `dist/3d-review-setup-windows-x64.exe` with its `.sha256`: upload both to the
  GitHub release, and publish it only once they are up. Installed
  copies update themselves from the latest release (`crates/update`, on
  [app-update](https://github.com/psmyles/app-update)); a pre-release is never
  offered.
- `scripts/register-shell.ps1` registers a development build of the File
  Explorer extension for the current user (`-Unregister` removes it). Build it
  first with `cargo build --profile release-shell -p review-shell-windows`.
- `scripts/build-mac.sh` builds, signs, notarizes and packages the macOS
  `.dmg`. It is run by hand on the development Mac, so the signing certificate
  never leaves that machine.
- `scripts/build-linux.sh` packages the Linux build as a tarball,
  `dist/3d-review-<version>-linux-x86_64.tar.gz`. Unpack it anywhere: the
  programs are at the top of the folder it holds.
- `cargo xtask register` installs the release build on Linux for the current
  user, with no root: it builds, puts the folder the tarball holds in
  `~/.local/lib/3d-review`, links `3d-review` and `review3d-cli` into
  `~/.local/bin`, adds a menu entry, and makes the viewer the default
  application for `.fbx`, `.glb` and `.gltf` files. Run it again after a
  rebuild to update the install (`--no-build` reuses the binaries in
  `target/release`). `cargo xtask unregister` takes it all out, leaving the
  settings and logs.
- What a release ships is one list, `programs` in `product.json`, and the version
  is set there too. All three packaging scripts read it.
- `scripts/gate.ps1` and `scripts/gate.sh` measure the startup time, frame
  time and memory of two builds against each other, to catch a slowdown before
  it ships. There is no cross-platform comparison: a Mac and a PC are two
  machines, not two builds.

Optional Tracy profiling is compiled in but stays off unless you ask for it:
pass `--tracy` to start the client. A normal run opens no network socket and
costs essentially nothing. The bundled client is **Tracy 0.14.1**, and Tracy
checks that the two ends match: an older profiler GUI refuses the connection
instead of showing partial data, so download that version of the server.

## Architecture

The code is split into crates (Rust's word for a library or program), and the lines
between them matter.

| Crate                | Role |
| -------------------- | --- |
| `app`                | The viewer itself: the event loop, input handling, graphics startup, the order things are drawn in each frame, model loading, the texture pool, the animation clock, undo, and the Opt and Aud workers. Contains no unsafe code. |
| `model`              | The mesh, scene, skinning, morph and animation data, and the mesh facts several crates measure, with no knowledge of the GPU or the UI. Depends only on maths libraries. |
| `import`             | FBX loading through the bundled ufbx and a single C bridge, and glTF (`.gltf`, `.glb`) loading in Rust. |
| `render`             | Cameras, settings, materials, geometry building, the shaders, and the graphics layer over `sokol_gfx`. The only platform-specific graphics code is a small device and swapchain file per OS. |
| `ui`                 | The egui interface, built on egui's own windows and stock widgets. Owns no graphics state and sends requests instead of changing the renderer itself. |
| `optimize`           | The Opt operations, the operation list, presets, and the FBX and glb export. |
| `audit`              | The checks behind the Aud workspace and `review3d-cli check`, and the engine profiles they run against. |
| `cli`                | `review3d-cli`, the command line tool: its commands and their options. |
| `batch`              | What the command line tools share: finding the models, working on several at once, and the output, the report and the exit status. |
| `snapshot`           | `review3d-render`, the engine `review3d-cli render` draws with: the real renderer with no window. |
| `preview`            | What a file browser shows of a model - a thumbnail and an interactive preview - drawn by the real renderer on a windowless GPU. Safe and platform-neutral, shared by the shell extensions. |
| `shell-windows`      | The File Explorer extension: a COM DLL providing thumbnails and the preview pane over `preview`. |
| `shell-quicklook`    | Finder's thumbnails and Quick Look preview over `preview`: a small library the two Swift extensions call. |
| `shell-macos`        | The macOS shell pieces: the Finder open hook, the menu bar and the link that puts the command line tool on the PATH. Does nothing on other platforms. |
| `labels`             | The text for the values the viewer and the command line tool both show, such as a check's name or an export's warnings. |
| `localization`       | The message catalogs and the runtime that looks them up. |
| `localization-build` | The build-time half: turns the English catalog into typed keys. |
| `log`                | The viewer's log - the Log window's and the file on disk - which the file browser extensions write too. |
| `prof`               | Guarded Tracy helpers shared by every instrumented crate. |
| `update`             | `review3d-update`, which keeps an installed Windows copy up to date. |

Data flows one way: input and dropped files reach `app`, which drives `import`
into `model`, which `render` turns into graphics resources; `app` draws the
scene and then `ui` paints its panels on top; requests from the UI come back
to `app`, which is the only place that acts on them.

For the file-by-file map, the rules those boundaries enforce, and the reasoning
behind the stack:

- **[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)** - data flow, crate map,
  invariants, settled decisions, and the platform decision index the source
  comments cite by number.
- **[docs/GOTCHAS.md](docs/GOTCHAS.md)** - the traps that have already cost
  someone a day: rest pose versus bind pose, GPU struct layout, the
  multi-target scene pass, the FBX libraries' sharp edges, and the baked
  assets.
