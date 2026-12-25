# Windows and macOS

3D Review is the same program on both systems, and the picture it draws is
the same on both for the models we have checked. Only a few small things
differ:

- **Anti-aliasing levels.** A Windows GPU usually offers 1x up to
  16x. A Mac with Apple silicon offers 1x, 2x and 4x. The menu only lists what
  your card can actually do.
- **The Mac menu bar.** On macOS the entries of the toolbar's menu are also in
  the menu bar at the top of the screen, where a Mac keeps them: About,
  Remember Settings and Reload Changed Files in the app menu, File with New,
  Open and Open Recent, Debug, Window, and Help. A Workspace menu there switches
  between the [workspaces](workspaces.md). The app also works with Finder, so
  double-clicking a file, using `open`, or dropping a file on the Dock icon all
  open it.
- **How it is installed.** Windows gets an installer that also teaches the
  system that `.fbx` files belong to 3D Review. macOS gets a signed `.dmg`.
- **Updates.** On Windows 3D Review updates itself. Half a minute after it
  starts, at most once a day, it asks GitHub for the latest release and, when
  there is a newer one, installs it in the background while you keep working.
  Nothing is closed and nothing is asked: the next time you open 3D Review it is
  the new version. `update.log`, in the folder 3D Review is installed in, says
  what happened. To turn updates off on one computer, set `enabled = false`
  under `[update]` in `system.toml` in that same folder. On macOS, Help > Check
  for Updates tells you when a new version is out.
- **File browser pictures.** File Explorer on Windows and Finder on macOS show
  `.fbx` [thumbnails and a live preview](explorer.md). On a Mac the preview is
  Quick Look's, and neither shows textures that sit beside the model.
- **Where settings are kept.** Window position and preferences are saved in
  `%APPDATA%\3D Review` on Windows and
  `~/Library/Application Support/3D Review` on macOS.

The Mac version runs on Apple silicon only.
