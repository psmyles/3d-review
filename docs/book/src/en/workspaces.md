# Workspaces

A workspace is a way of looking at your model. There are five of them, and you
switch between them with the buttons in the middle of the toolbar, or with
`Ctrl` and the keys `1` to `5` (`Cmd` on a Mac). The toolbar changes its tools to
match the workspace you are in.

- **3D** - looking at the model itself: turning it around, changing how it is
  lit and drawn, checking materials, playing animations.
- **UV** - looking at the [texture layout](uv.md), the flat map that says which
  part of a picture goes on which part of the model.
- **Tex** - looking at the [texture images](tex.md) themselves, one at a time,
  up close.
- **Opt** - [making the model lighter](opt/index.md) for a game to draw, with a
  side-by-side view of before and after.
- **Aud** - [checking the model for problems](aud/index.md) before it goes to
  an engine, and showing where they are.

Most of your time will be spent in the 3D workspace. The others are
close-ups of one part of the same model. Whatever you select or hide is shared
across all of them, so hiding a part in the Outliner hides it everywhere.

The Opt workspace does not do any work until you open it for the first time, so
if you never use it, it costs you nothing.

## In a narrow window

When the window is too narrow for every tool, some groups of buttons fold into
one button each, with a small triangle in its corner. Click it to open the group
underneath; the buttons in there work as they do on the toolbar. A folded button
shows what is picked in its group, and is lit while something in it is on. Make
the window wider and the buttons spread out again.
