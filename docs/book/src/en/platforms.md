# Windows, macOS and Linux

3D Review is the same program on all three systems, and draws the same picture on
them. Only a few small things differ:

- **Anti-aliasing levels.** A Windows GPU usually offers 1x up to
  16x. A Mac with Apple silicon offers 1x, 2x and 4x. On Linux it depends on the
  GPU and its driver. The menu only lists what your card can actually do.
- **The Mac menu bar.** On macOS the entries of the toolbar's menu are also in
  the menu bar at the top of the screen, where a Mac keeps them: About,
  Remember Settings, Reload Changed Files and Colliders in the app menu, then File,
  Debug, Window and Help. A Workspace menu there switches
  between the [workspaces](workspaces.md). The app also works with Finder, so
  double-clicking a file, using `open`, or dropping a file on the Dock icon all
  open it.
- **How it is installed.** Windows gets an installer that also teaches the
  system that 3D Review opens `.fbx`, `.glb` and `.gltf` files. macOS gets a signed `.dmg`. Linux
  gets a `.tar.gz`: unpack it anywhere and start `3d-review` from the folder. There
  is nothing to install, so it adds no menu entry and no file types.
- **Updates.** On Windows 3D Review updates itself. Half a minute after it
  starts, at most once a day, it asks GitHub for the latest release and, when
  there is a newer one, installs it in the background while you keep working.
  Nothing is closed and nothing is asked: the next time you open 3D Review it is
  the new version. `update.log`, in the folder 3D Review is installed in, says
  what happened. To turn updates off on one computer, set `enabled = false`
  under `[update]` in `system.toml` in that same folder. On macOS and
  Linux, Help > Check for Updates tells you when a new version is out.
- **File browser pictures.** File Explorer on Windows and Finder on macOS show
  [thumbnails and a live preview](explorer.md) of models. On a Mac the preview is
  Quick Look's, and neither shows textures that sit beside the model. Linux file
  managers show no pictures of models yet.
- **Dropping files.** On Linux, some desktops do not let a file be dropped on the
  window (those that run it through Wayland). **Open File...** in the
  [menu](menu.md) does the same.
- **HEIC, HEIF and AVIF textures** are read on Windows and macOS, and not yet on
  Linux.
- **Where settings are kept.** Window position and preferences are saved in
  `%APPDATA%\3D Review` on Windows, `~/Library/Application Support/3D Review` on
  macOS and `~/.config/3D Review` on Linux.

The Mac version runs on Apple silicon only. The Linux version is for 64-bit Intel
and AMD processors, and needs a graphics driver with Vulkan 1.3, which every current
one has.
