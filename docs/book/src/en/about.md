# About

3D Review is a viewer for 3D models made for games, with built-in tools for
checking them and for making them lighter to draw.

It is written in the Rust programming language. It uses `winit` for the
window, `sokol_gfx` to talk to the GPU (through Direct3D 11 on
Windows, Metal on macOS and Vulkan on Linux), `egui` for the buttons and panels, and `ufbx` to
read FBX files. There is no web browser hidden inside it.

## Open source components

The viewer is built with the help of these open source projects:

- [ufbx](https://github.com/ufbx/ufbx) - reads FBX files.
- [ufbx_write](https://github.com/ufbx/ufbx-write) - writes FBX files, for the
  Opt export.
- [meshoptimizer](https://github.com/zeux/meshoptimizer) - the operations in
  the Opt workspace.
- [xatlas](https://github.com/jpcy/xatlas) - unwraps UVs, for the Opt workspace.
- [fire-decode](https://github.com/psmyles/fire-decode) - reads every texture
  format, with [psd_sdk](https://github.com/MolecularMatters/psd_sdk) for
  Photoshop files and [libheif](https://github.com/strukturag/libheif) for HEIC
  and AVIF.
- [sokol](https://github.com/floooh/sokol) - talks to the GPU.
- [egui](https://github.com/emilk/egui) - draws the buttons and panels.

The bundled typefaces are Inter and JetBrains Mono.

## Reporting a problem

If something goes wrong, please tell us the exact text of any error message,
what you were doing at the time, and which version you are running. That is
what lets us find and fix the problem.

To find the version, choose **Help > About** in [the menu](menu.md). On a Mac it is
also in the app menu, as **About 3D Review**.
