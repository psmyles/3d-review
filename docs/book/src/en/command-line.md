# The command line tool

3D Review comes with a second program, `review3d-cli`, that does the work of the
[Opt](opt/index.md) and [Aud](aud/index.md) workspaces without opening a window.
Set a model up once in the viewer, then let the tool do the same to a whole folder,
from a terminal, a script or a build machine. It measures and writes exactly what
the viewer would.

## Getting a command from the viewer

You do not have to write the first command yourself:

- In **Opt**, **Copy review3d-cli command** is under **Save preset** and **Load
  preset**. The command runs the list of operations on the model you have open.
- In **Aud**, click the **Profile** row at the top of the Issues list. The button is
  under **Save profile** and **Load profile**. The command checks the model you have
  open against the profile.

Paste the command into a terminal and press **Enter**.

The tool reads your operations from a saved preset, and your checks from a saved
profile. If you have changed something since you last saved, the button asks where
to save first and copies the command after that. A built-in audit profile needs no
file.

## Running a preset on many models

The copied command looks like this, with the full path of each file:

```text
review3d-cli optimize chair.fbx --preset props.json --out optimized
```

Put more models in place of `chair.fbx`, or a folder. Add `--recurse` to include the
folders inside it.

The results go into the folder named after `--out`; a copied command uses one called
`optimized`, beside the model. Your models are not changed, and if a result is
already there from an earlier run, the tool leaves it alone and says so. Add
`--if-exists replace` to write over it.

You can also ask for a LOD chain without a preset:

```text
review3d-cli optimize props --recurse --lods 50%,25% --out optimized
```

## The presets that come with it

Four presets for common jobs come with 3D Review. The tool takes each by its name, in
place of a file:

```text
review3d-cli optimize props --recurse --preset cleanup --out optimized
```

- **cleanup** merges duplicate vertices, drops empty and repeated triangles and puts
  the rest in the order a GPU reads fastest. The model looks the same as before.
- **lod-chain** does that, then makes LODs with a half, a quarter and an eighth of the
  triangles.
- **mobile** does that, and brings the model itself down to a quarter of its
  triangles.
- **collision** replaces each object with a simple convex hull, for a physics engine.
  Add `--suffix _collision` to tell the file from the model.

**lod-chain** and **mobile** stop sooner on an object whose shape would change too
much, so a simple model may keep more triangles than that.

To see what one does, or to start your own from it, open it in **Opt** with **Load
preset**. They are in the `presets` folder where 3D Review is installed. On a Mac,
that folder is inside the app: in the window that asks for the preset, press
**Shift+Cmd+G** and type `/Applications/3D Review.app/Contents/Resources/presets`.

## Checking many models

```text
review3d-cli check props --recurse --profile studio.json
```

This prints what **Copy summary** gives you for every model in the folder. In place
of a file, `--profile` also takes `unity`, `unreal` or `generic`.

A script can tell from the result whether the models passed. The check counts as
failed when it finds an error; add `--fail-on warning` to be stricter.

## What else it does

- `review3d-cli info` prints the counts of the Model Stats panel, and the model's
  size.
- `review3d-cli render` saves pictures of models.
- `review3d-cli rules` works with the rules files of Asset Check, which checks the
  models and textures of a Unity project as they are committed.

`review3d-cli --help` lists every command, and `review3d-cli optimize --help` lists
what one of them takes. The
[full reference](https://github.com/psmyles/3d-review/blob/main/docs/cli.md) covers
everything, including reports for other programs to read.

## If the terminal cannot find it

The terminal has to know where the program is.

- **Windows.** Run the installer again and tick **Add 3D Review to my PATH**, then
  open a new terminal.
- **macOS.** In the viewer, choose **3D Review > Install Command Line Tool...** in
  the menu bar, then open a new terminal window.
- **Linux.** Add the folder you unpacked 3D Review into to your PATH, or type the
  whole path to `review3d-cli` in it.
