# Keyboard and mouse

File commands use the key your computer normally uses for them: `Ctrl` on
Windows and Linux, and `Cmd` on macOS. We call that the primary modifier, and the
labels on screen show whichever one applies to you.

## Mouse

**3D viewport** - left-drag turns the camera around the model. Right-drag
looks around, and while you hold it you can fly with `W` `A` `S` `D` and `Q`
`E`; the wheel changes the flying speed. Middle-drag slides the view, and so
does Shift with right-drag. The wheel zooms, and so does Alt with right-drag.
Double-clicking an empty spot frames the model, as `F` does. Before a model is
open, it opens a file.

In [Select mode](selection.md) a left **click** - a press and release that does
not move - picks whatever is under the pointer, while left-**drag** still turns
the camera. Primary-click adds or removes a part, and Shift-click adds one.

**UV and Texture viewports** - left-drag slides, right-drag zooms, and the
wheel zooms. Double-clicking fits the layout or the image to the view.

**Trackpad** - on a Mac, sliding two fingers slides the view and pinching zooms, in
all three. On Windows, two fingers do what the mouse wheel does.

**Outliner** - Primary-click adds a row to the selection or takes it out, and
Shift-click takes every row up to the one you click. Primary-click on a part's eye
shows only that part; the same again brings the others back.

**Tool buttons** - right-click one to open its options. Not every button has some:
those that do say so when you point at them.

## Keys

### The view

- `` ` `` - show or hide the wireframe on top of the model.
- `1` / `2` / `3` - wireframe only, unlit, or shaded.
- `I` - show or hide the stats card.
- `G` - show or hide the grid.
- `F` - frame the model, or the selected part. In Aud, with a finding picked,
  frame the parts it marks. In UV and Tex, fit the layout or the image to the
  view.
- `Q` - switch between turning the camera and
  [selecting by clicking](selection.md). While the right mouse button is held it
  keeps its flying meaning instead, and moves you down.
- `R` - put the camera back where it started. In UV and Tex, the same as `F`.
- `W` `A` `S` `D` `Q` `E` - fly the camera, while the right mouse button is
  held.

### Animation

- `Space` - play or pause the selected animation.
- `,` / `.` - step one frame back or forward.

### The Outliner

These work after you click a row, or while the pointer is over the panel.

- Up / Down arrow - select the row above or below.
- Left arrow - fold the selected row, or go up to the one it is attached to.
- Right arrow - unfold the selected row, or go down to the first one inside it.

### Everything else

- `X` - in the Opt overlay, swap which model is solid.
- `F1` - open this manual, at the page for whatever is under the pointer.
- `Tab` - go to the next button, row or box, and `Shift` + `Tab` to the one
  before. A white outline shows where you are: `Space` presses it, and `Esc`
  lets go of it. Every other key keeps its meaning on this page unless you are
  typing in a box.
- `Esc` - clear the selection, in the viewport or the Outliner. In UV it also
  takes away the texture behind the layout. In Aud it lets go of the picked
  finding.
- Primary + `1` to `5` - switch to the 3D, UV, Tex, Opt or Aud
  [workspace](workspaces.md), in the order of their buttons.
- Primary + `N` - start over with an empty viewer.
- Primary + `O` - open a model.
- Primary + `W` - close the viewer.
- Primary + `Z` - undo.
- Primary + `Y`, or Primary + Shift + `Z` - redo.
- Primary + `+` or `-` - make the buttons, panels and text larger or smaller.
  Primary + `0` brings them back to their normal size.

## What undo covers

Undo covers the things you *edit*: what is selected - in the Outliner or by
clicking in the viewport, including selections of several parts at once - which
parts are hidden, material settings, which texture is in which slot, the texture
pool, the list of operations in Opt, and the audit profile in Aud. Dragging a
slider or a color picker counts as one step, however long you drag.

It goes back up to 128 steps. Textures you have taken out of the scene stay in
memory so they can come back, and when that adds up to a lot the oldest steps are
let go sooner.

Undo does not touch how you are *looking* at the model: the camera, the grid,
the shading mode, anti-aliasing, ambient occlusion, tone mapping, the
environment, the UV and Tex views, animation playback, whether clicking
selects, and which finding is picked in Aud.
