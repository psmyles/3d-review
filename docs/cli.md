# review3d-cli

`review3d-cli` runs the Opt and Aud workspaces' work without opening the viewer:
optimizing models into LODs, checking them against an engine's rules, reading
their stats and drawing pictures of them. It is a console program shipped beside
the viewer, built for scripts, build pipelines and Launcher tools. Everything it
does is a library call the viewer also makes, so a run measures and writes exactly
what the viewer would. **Copy review3d-cli command**, in the viewer's Opt list and
audit profile, gives the command for the model and the settings on screen.

Up to 0.8.0 it was called `review-cli`, and 0.9.0's pre-release builds called it
`3d-review-cli` - a name PowerShell cannot run as typed, since it reads `3d` as a
number. Scripts that call it by an old name need the new one, and so do Asset
Check's rules, which name it as the Models category's `checker` and in `requires`.
Setup removes an old `review-cli.exe` or `3d-review-cli.exe` from the install
folder, and on macOS **Install Command Line Tool...** removes an old
`/usr/local/bin/review-cli` or `/usr/local/bin/3d-review-cli` link into the app.

```text
review3d-cli optimize <models or folders>... --out <folder> [options]
review3d-cli check    <models or folders>... | --staged [options]
review3d-cli info     <models or folders>... [options]
review3d-cli render   <models or folders>... --out <folder> [options]
review3d-cli rules check <rules.json>
review3d-cli rules explain <files>... --rules <rules.json>
review3d-cli rules catalog
review3d-cli --version | --help | <command> --help
```

It is also the model half of **Asset Check**, which checks the art committed to a
Unity project against a technical artist's rules: `check --rules`, `--results`,
`--staged` and the `rules` commands (see [Asset Check](#asset-check) below). Up to
0.10.0 `check` was called `audit`; every checker now has the same commands
(Lookout's `docs/CHECKERS.md`). `audit` still runs it, with a line on standard error
saying what it is called now.

## Where it is installed

| | |
|---|---|
| Windows | `review3d-cli.exe` beside `3d-review.exe`, in the install folder the Uninstall key `{B6F4B0E9-2E1B-4C3A-9D2F-3D5E7A1C0F42}_is1` names as `InstallLocation` (`%LOCALAPPDATA%\Programs\3D Review` by default: the install is per-user only; an older all-users install was in `C:\Program Files\3D Review`). Setup's **Add 3D Review to my PATH** task, off by default, puts that folder on the user's PATH. |
| macOS | `3D Review.app/Contents/MacOS/review3d-cli`. Find the app by its bundle id, `com.psmyles.3d-review` (`mdfind "kMDItemCFBundleIdentifier == 'com.psmyles.3d-review'"`). A `scripts/dev-app.sh` bundle has it too. The .dmg cannot install anything itself, so the app does it: **3D Review > Install Command Line Tool...** symlinks `/usr/local/bin/review3d-cli` to that binary, asking for an administrator password when the folder needs one. A notice says so once, at the first launch without a `review3d-cli` on the PATH. The link follows the app's updates, and breaks if the app is moved; installing again mends it. |
| Linux | `review3d-cli` at the top of the folder `3d-review-<version>-linux-x86_64.tar.gz` unpacks to (`scripts/build-linux.sh` makes it). Unpack it anywhere, then put the folder on the PATH or have the tool that calls it name the binary's path. From a checkout, `cargo xtask register` installs that same folder for the current user in `~/.local/lib/3d-review` and links `~/.local/bin/review3d-cli` (and `3d-review`) to it; `cargo xtask unregister` takes it out. It needs glibc at least as new as the build machine's (the script prints the floor) and `libstdc++`. |

The presets that come with it (see [optimize](#optimize)) are files as well, in a
`presets` folder: beside the tool on Windows and Linux, and in
`3D Review.app/Contents/Resources` on macOS.

## The contract

These rules hold for every command, and they are what a tool calling it can rely on.

- **Long options only, no prompts, no standard input.** Nothing ever waits for an
  answer.
- **Exit status 2**: the command line could not be followed (an unknown option, an
  option with no value, a value it does not take, no models given, `--rules`
  with `--profile`, a `render` option that would do nothing with the others, such
  as `--curves` without `--clip`). Nothing ran and no report was written, and a report or
  results an earlier run left at the line's `--report` or `--results` path are
  deleted.
- **Exit status 0**: everything worked. Skipping a model under `--if-exists skip`
  counts as working.
- **Exit status 1**: anything else. A model that could not be read or written, a
  preset or profile that could not be read, no models found, an audit finding at
  `--fail-on` or worse, or a report or results that could not be written.
- **No option is ignored quietly.** One that would do nothing with the others given
  is a line `render` can't follow. `optimize` can tell only once it has read the
  preset and found the models, so it says so on standard error and goes on; it says
  which of a preset's settings this version doesn't know in the same way. A preset
  with an operation this version doesn't have (Shrinkwrap was removed in 0.12.0, and
  a newer version may have more) can't be read: what it would write is not what the
  preset is for.
- **A batch never stops early.** Every model is tried, each failure is printed and
  recorded, and the exit status gives the verdict at the end. A model that runs
  into a bug in 3D Review itself is one more failure, and the rest still go on.
- **Several models are worked on at once**, up to six on a machine with the cores
  for it, and fewer when their files are big, so a folder of scans doesn't fill
  the memory. (`render` draws one after another: there is one GPU.) Each model's lines come out together and in the models' order, so
  the output, the report and the files are the same however the work fell.
- **`--report <file.json>`** writes an account of the run (below). It is written
  whenever the command line was accepted, even when the run stopped before the
  first model, and a report left at that path by an earlier run is deleted first,
  on a refused command line too. So after any run, the file is this run's or is
  not there.
- **Plain lines.** Results go to standard output, problems to standard error,
  each a whole line in the reader's language. With `--report -` standard output
  holds the report and nothing else, and all of it goes to standard error. A line that reports a problem keeps
  its wording from one release to the next, so a tool can match on it. Writes to a
  closed pipe are ignored, never fatal. Each model's first line (`[3/12]
  chair.fbx`) is yellow in a terminal known to show colour: on macOS and Linux,
  and on Windows in Windows Terminal, ConEmu or one that sets `TERM` (Launcher's
  console). Through a pipe or into a file, and with `NO_COLOR` set, every line is
  plain.
- **Progress** is the terminal's own bar, `OSC 9;4`, sent where it is known to be
  shown: Windows Terminal, ConEmu, WezTerm and Ghostty, or anywhere with
  `--progress-bar on`. Elsewhere it is not sent, because some terminals print the
  sequence or turn it into a notification.

Two rules make it easy to fill in a command line from a form:

- **An empty value is the same as leaving the option out.** `--preset ""` means
  no preset, so a setting nobody filled in can still be passed.
- **A list is one value, separated by commas.** `--lods 0.5,0.25`. The last one
  of an option wins, but for `render`'s lists, which go on.

Option values may also be written `--option=value`. `--` ends the options, and
everything after it is a model. Relative paths resolve against the working folder.

## Models and folders

Any mix of files and folders. A model is an FBX (`.fbx`) or a glTF (`.gltf`, or
the binary `.glb`). A file is taken as given. A folder stands for the models in
it, in name order, and with `--recurse` for those in the folders
inside it too, skipping folders whose names start with `.` and never following a
symlinked folder. A model reached twice is worked on once. A model that is a Git
LFS pointer rather than the model itself is reported as one, with the command that
fetches it.

## Options every model command takes

`optimize`, `check`, `info` and `render`; the `rules` commands take none of these.

| Option | |
|---|---|
| `--files-from <list>` | Also work on the models and folders listed in this file, one per line. |
| `--recurse` | Also look in the folders inside each folder. |
| `--report <file>` | Write the run's report to this JSON file. Its folder is created if needed. `-` writes it to standard output, for a pipe (a file of that name is `./-`). |
| `--progress-bar auto\|on\|off` | `auto` (the default) shows the terminal's progress bar where it is known to be shown. |

`--files-from` exists because Windows limits a command line to about 32,000
characters, which the models of a big commit or import can pass. Each line is a
model or a folder, relative to the working folder as an argument is; blank lines
are skipped, and the file is read as UTF-8, or as UTF-16 when it starts with that
byte-order mark (what Windows PowerShell 5's `Out-File` writes). A file in the
list that is not a model is left out, as one in a folder is, since a list is often
everything an import or a commit touched. It may stand in for models on the line,
or add to them. A list that names no models is a run with nothing to do: exit
status 0, where models and folders on the line that hold none are a problem.

## optimize

```text
review3d-cli optimize props --recurse --out build/lods --lods 50%,25%,12.5%
review3d-cli optimize hero.fbx --preset presets/hero.json --out build --if-exists replace
review3d-cli optimize crate.fbx --preset collision --suffix _collision --out build
```

Runs an operation stack over each model and writes the result as FBX or glb,
as the Opt workspace's Export does.

| Option | |
|---|---|
| `--out <folder>` | Required. Where the models are written. A model found in a folder keeps its place below it: `props/crates/a.fbx` under `--out build` is written to `build/crates/a.fbx`. |
| `--jobs <file>` | Also work on the models this file lists, each with options of its own (see [A job list](#a-job-list)). |
| `--preset <name or file>` | One of [the presets that come with the tool](#the-presets-that-come-with-it), by name, or a preset saved from the Opt workspace (**Save preset**). A saved one's per-object settings are matched to each model's objects by name, as **Load preset** does. One that matches nothing is dropped, with a warning. A setting this version doesn't know, misspelt or from a newer one, does nothing, and a line names it. |
| `--lods <targets>\|none` | The LOD chain, at most 8 levels: shares of the triangles (`0.5,0.25` or `50%,25%`), numbers of triangles (`750t,375t`), or a mix. Replaces the preset's chain. A level the preset already has keeps its error limit, and a new one gets the one before it (0.01 by default, at every level). `none` turns the preset's chain off. |
| `--reduce <target>` | Simplify the model itself to this share of its triangles (`0.5`, `50%`), or to this many (`1500t`), before any LODs are made. Sets the preset's Reduce, or adds one before the chain. |
| `--target-error <limit>` | The error limit of the Reduce and of every LOD level, `0` to `1`: how far the surface may move, as a share of the model's size (`0.01` by default), or in its own units with the `error-absolute` flag. A level stops short of its target rather than go past it, so `1` lets every level reach its target whatever it costs the shape. |
| `--simplifier preserve-attributes\|standard\|sloppy` | The simplifier the Reduce and the LOD chain use. `preserve-attributes`, the default, weighs shading and texture layout beside the shape; `sloppy` is fastest and closes holes. |
| `--simplify-flags <flags>\|none` | The simplifier's flags, as the whole set: any of `lock-border`, `error-absolute`, `prune`, `regularize`, `regularize-light`, `collapse-across-seams`, `preserve-folds`, `clamp-attribute-error`, separated by commas. Replaces the preset's flags, so a flag it has on and the list leaves out goes off; `none` turns them all off. |
| `--max-volume-change <share>\|none` | The most any object's volume may change from the model as it came, as a share or a percentage (`0.05`, `5%`). A level stops above its target rather than pass it. `none` switches off a preset's limit. Off unless set. |
| `--max-distance <share>\|none` | The farthest any object's surface may move from the model as it came, as a share of the object's size (`0.01`, `1%`). The same way. |
| `--packaging single-file\|file-per-lod` | `single-file` writes one FBX holding `Name_LOD0`...`Name_LODn`. `file-per-lod` writes `name_LOD0.fbx`, `name_LOD1.fbx`... A run with no chain writes `name.fbx` either way. |
| `--hierarchy rebuild\|flat` | `rebuild` keeps the model's hierarchy; `flat` writes every mesh at the top level, in world space. |
| `--format binary\|ascii\|glb` | What to write: binary FBX, ASCII FBX, or glb (binary glTF). Without it a glTF model is written as glb, which keeps its extras, materials and custom attributes (see [glb output](#glb-output)), and any other model as the preset says, or as binary FBX. |
| `--tangents source\|mikktspace\|none` | What a glb writes as `TANGENT`: the source's own where it had them (the default), MikkTSpace tangents worked out from the written positions, normals and first UV set on every primitive with UVs, or none. |
| `--strip-custom-attributes` | Leave the custom vertex attributes (glTF names starting with `_`, such as `_CAD_FACE`) out of a glb, for the files a game loads. |
| `--suffix <text>` | Added to each file name, before the extension and any `_LOD<n>`. |
| `--if-exists fail\|skip\|replace` | When a file a model would write is already there. `fail` (the default) fails that model, `skip` leaves the model out, `replace` writes over the file. |
| `--replace-models` | Let each model's results replace the model itself, when `--out` and `--suffix` put them there: so an engine that has the model placed in its scenes picks up the new one. There is no undo; keep the models in source control. |

Without `--preset`, the stack is just what `--lods` and `--reduce` ask for, so at
least one of the three is needed. `--target-error`, `--simplifier` and
`--simplify-flags` set the Reduce's and the chain's own settings; an object the
preset gives settings of its own keeps them.

A number of triangles is a budget for the model's objects together, shared out
in proportion to their own triangles, so each keeps the same share of what it
had; a share is counted per object. Both are measured against the model the
operation starts from (for a LOD, the model after any Reduce), and both are
ceilings: the error limit stops a level short of its target rather than damage
the shape, and an object never gains triangles. `--packaging`, `--hierarchy` and `--format`
override the preset's export settings. Added operations go in front of any reorder
operation (vertex cache, overdraw, vertex fetch), which only pays off when nothing
changes the triangles after it.

### The presets that come with it

| `--preset` | What it does |
|---|---|
| `cleanup` | Merges the vertices that are the same in everything, drops empty and repeated triangles, and puts the rest in the order a GPU reads fastest. The model looks the same as before. |
| `lod-chain` | `cleanup`, then LODs with 50%, 25% and 12.5% of the triangles, at error limits of 1%, 2% and 4% of the model's size. |
| `mobile` | `cleanup`, with the model itself brought down to 25% of its triangles, at an error limit of 2% and with no object's volume changed by more than 5%. |
| `collision` | Each object replaced by its convex hull, of at most 32 vertices: a collision mesh for a physics engine. A skinned object is left as it is, with a warning. |

A level stops short of its target rather than pass its limit, so a model with little
to spare keeps more triangles than the share says. `lod-chain` and `mobile` simplify
across seams, where the texture layout or the shading breaks: without it a model with
many seams stops far above its targets. The other options go on top of a preset as
usual: `--preset lod-chain --lods 60%,30%` keeps everything but the shares.

A name is taken in any case, and a file that is called the same is reached by a path:
`./cleanup`. The same presets are files too, to open in the Opt workspace (**Load
preset**) and go on from there; see [Where it is installed](#where-it-is-installed).

### A job list

A set of parts that each need their own budget - a robot's, say - runs in one call
with `--jobs`. Each line is a model, then the options for it alone, written as on
the command line:

```text
# machine: one line per part
parts/frame.fbx --reduce 1500t --lods 750t,375t
parts/cover.fbx --reduce 1500t --lods 750t,375t
parts/hinge_block.fbx --reduce 400t --lods 200t,100t --max-volume-change 5%
"parts/hinge pin.fbx" --reduce 250t --lods 125t,63t --out build/pins
```

```text
review3d-cli optimize --jobs machine.txt --out build --target-error 1 --simplify-flags regularize
```

A line is read on top of the command line, as if its options were added to the
end of it: what the line gives replaces the command line's for that model, and
what it leaves out comes from the command line. So the run's shared settings go
on the command line once, and each line says only what differs. A line may set
`--out`, `--preset`, `--lods`, `--reduce`, `--target-error`, `--simplifier`,
`--simplify-flags`, `--max-volume-change`, `--max-distance`, `--packaging`,
`--hierarchy`, `--format`, `--tangents`, `--strip-custom-attributes` and `--suffix`; the rest
belong to the whole run.
Paths are relative to the working folder, double quotes keep one with spaces
together, and blank lines and lines starting with `#` are skipped. The file is
read as `--files-from` reads one (UTF-8, or UTF-16 with a byte-order mark).

The whole list is read before any model: a line that cannot be followed is a
problem that stops the run (exit status 1), naming the file and the line. Models
on the command line, or in a `--files-from` list, run under the command line's
options as usual, beside the jobs. A job's model that is not there fails that
model only, as an argument would.

Two checks run before a model is loaded, whatever `--if-exists` says. A model
never writes over a file another model of the same run is writing, and never over
a model the run is reading, so `--out` can be the source folder when a `--suffix`
keeps the names apart. `--replace-models` relaxes the second for a model's own
file only: the model is loaded in full before anything is written, and the export
puts each file in place only once all of it is on disk, so a failed model leaves
its source as it was. A file that is *another* model of the run is still refused,
since that model may not have been read yet. A model replaced this way is replaced
whatever `--if-exists` says; its other files (`file-per-lod`'s levels) still go by
it. Both compare files rather than spellings: links and `..`
are resolved, a folder `--out` creates during the run makes no difference, and on
Windows and macOS, whose file systems ignore case, names differing only in case
are one file. The output's extension is always lower case (`.fbx`, `.glb`), so `Rock.FBX` written
into its own folder without a suffix is refused, as are `a/Body.fbx` and
`b/body.fbx` written to one folder.

Nothing is hidden as it can be in the viewer's Outliner. To keep an object out of
an AO bake, exclude it in the preset.

### glb output

A glTF model is written as binary glTF 2.0, and with `--format glb` any other is:

- The scene graph as it was: every node, with its own translation, rotation and
  scale (or matrix) and its `extras`; each mesh's name and `extras`. A LOD chain
  in one file names each level's object `<name>_LOD<n>`, beside the original
  under the same parent; one file per level puts each level on the original
  objects.
- One primitive per material, with `POSITION`, `NORMAL`, each UV set the
  primitive had, `TANGENT` where it had tangents (or MikkTSpace tangents with `--tangents mikktspace`), `COLOR_0` in the type it came
  in (16-bit normalized from Blender, never cut to 8 bits, so a palette index in
  R survives), and the custom attributes in their own types.
- A glTF model's materials, textures, samplers and images exactly as the file
  had them.
- A vertex no operation changed is written with the very values the file stored,
  so a glb run through a stack that changes nothing comes out byte for byte the
  same as it went in, once it has been through once.
- A model from FBX is turned from its own axes into glTF's (+Y up), with its
  material factors. Its textures, custom properties, pivots, smoothing and
  creases are not written, and faces of more than three sides are split.
- Skins, blend shapes and animation are not written yet.
- A glb can hold 4 GB at most. A model that needs more fails, and none of its
  files is written: use `--packaging file-per-lod`, or an FBX.

Whatever a file leaves behind, glb or FBX, is printed once for the model and is
in the report's `notices`; nothing is mentioned that the model did not have.

The custom attributes are also what the simplifier keeps: a vertex whose
`_CAD_FACE` differs from its neighbour's is never merged with it, so no triangle
of any level reaches across two CAD faces. `--strip-custom-attributes` leaves
them out of the file once they have done that.

## check

```text
review3d-cli check Assets/Models --recurse --profile unity --report check.json
review3d-cli check hero.fbx --profile team-profile.json --fail-on warning
```

Checks each model against an engine profile, as the Aud workspace does.

| Option | |
|---|---|
| `--profile unity\|unreal\|generic\|<file>` | A built-in profile, or one saved from the Aud workspace (**Save profile**). `generic` is the default. The viewer's last-used profile is never read: a run does what its command line says, on any machine. A file literally named `unity` is passed as `./unity`. |
| `--rules <rules.json>` | Asset Check's rules instead: each model's category, type and settings come from its extension, its name and its folder. Not with `--profile` (exit status 2). |
| `--fail-on error\|warning\|info\|never` | The least severe finding that fails the run (exit status 1). `error` is the default, and `warning` with `--rules`. A model with such a finding is still checked, and its entry is `done` and `flagged`. |
| `--results <file>` | Write Asset Check's results to this JSON file. |
| `--staged` | Check the models (`.fbx`, `.gltf`, `.glb`) staged for the next commit in the working folder's repository, as staged, instead of models named on the line. |

`--rules`, `--results`, `--staged`, `--files-from` and `--progress-bar` are every
checker's; `--profile`, `--fail-on`, `--recurse` and `--report` are 3D Review's own.

Each model's lines are the Aud workspace's **Copy summary**: the counts, then
one line per failing check, worst first. With `--rules`, the lines before them
say the type the rules gave the model and why, or that it gets the Models
defaults, its mode when it's Enforce, and the later types it also meets.

### A profile file

**Save profile** writes every rule's setting, in the shape of a category's
`defaults` in Asset Check's rules, with the built-in set it started from:

```json
{
  "version": 2,
  "generator": "3D Review audit v0.12.0",
  "name": "Prop",
  "set": "unity",
  "defaults": {
    "geometry.triangle_budget": { "severity": "error", "params": { "max_per_object": 5000, "max_total": 50000 },
                                  "note": "Quest budget for props." },
    "geometry.ngons": { "severity": "off" }
  }
}
```

- `set` is the built-in the profile starts from: `unity`, `unreal` or `generic`,
  the default. It also words why each check matters for that engine.
- A rule's `severity` is `off`, `info`, `warning` or `error`. A severity or a
  parameter a hand-written setting leaves out is the set's, as is every rule the
  file does not list.
- `note` is the technical artist's word on the rule. The viewer's profile editor
  does not show or edit notes, but keeps them: a profile loaded and saved again
  from the viewer still has every one.
- Rules this version does not know are skipped, a parameter value it can't take
  is the set's, and numbers are brought back into the range the editor allows.
- A version 1 file, saved by 3D Review 0.10.0 or earlier, isn't read: make the
  profile again in Aud and save it.

## Asset Check

```text
review3d-cli check --staged --rules rules/rules.json --results .git/asset-check/results-review3d-cli.json
review3d-cli check --files-from changed.txt --rules rules/rules.json --results results.json
review3d-cli rules check rules/rules.json
review3d-cli rules explain Assets/Art/Props/SM_Crate.fbx --rules rules/rules.json
```

Asset Check checks the art committed to a Unity project against a technical
artist's rules, from a git `pre-commit` hook, a Fork command, the Unity editor or
CI, and shows the artist what is wrong, why, and how to fix it. `fire-cli` checks
the textures and `review3d-cli` the models. Every checker decides how a file is
checked through one shared crate, [`asset-rules`](https://github.com/psmyles/asset-rules),
so they always give a file the same answer, and they all write one results
format. The rules format, the catalog and the results are defined in Lookout's
design documents (`docs/FORMAT.md` and `docs/CHECKERS.md`), and the rules are
edited in Lookout.

### --rules

The rules (`rules.json` and one file per category in `categories/`) live in the
rules repository, a submodule only the technical artist writes. For each model
they give:

1. **Its category**, from its extension. A file no category takes, or one in a
   category another checker provides, is left out: it is a `skipped` entry in the
   report and not in the results. So is a file outside the paths Check lists, or
   one a Skip entry takes.
2. **Its type**: the first of the category's types, in order, whose conditions
   all hold (its name, its folder). A model no type takes gets the category's
   defaults.
3. **Its settings**: the category's defaults with the type's changes, worded for
   the category's `set` (`unity`, `unreal` or `generic`).
4. **Its mode**: the type's own, else the category's, else the project's. The
   Asset Check window offers Commit anyway unless an Error finding is in a file
   whose mode is Enforce.

Rules with an error are refused whole: nothing is checked, the errors are listed
on standard error, and the exit status is 2. When `requires` asks for a newer
`review3d-cli`, the run has one more finding, `tool.too_old`, saying what to
update. Rules too new to read at all are refused the same way, and the results
still carry that finding when it can be made.

### --staged

The models staged for the next commit (added, changed or renamed in the index;
never deleted ones), read as they are staged. A model whose working file has
changed since it was staged is read from a temporary copy of what is staged, or of
its Git LFS object; one that has not is read in place. Every other staged file is
left out. A commit with no models in it is a run with nothing to do: exit status
0, with no files in the results.

A `.gltf` that keeps its geometry in a `.bin` is both files. A commit that touches
only the `.bin`, or takes it away, checks the model, and the two are read as they
are staged. A `.bin` that isn't in the commit is a problem, since the model would
open for nobody else: the model is `unreadable` and the run fails.

With `--rules`, each model's results are cached in `.git/asset-check/cache/`
(the repository's common git folder, shared by its worktrees), keyed on the staged
content of every file it is made of, its path, the rules and this tool's version. A
model already checked is not checked again: the Fork command's check fills the cache,
and the hook's check of the same commit is then all but instant. A cached model's
report entry says `"cached": true` and has no `audit` document; its lines say it
is unchanged. Entries unused for 30 days are removed.

git is run as the `git` on the PATH, inside a hook as everywhere else, so the
index a hook reads is the one git itself is committing.

### --results

```json
{
  "schema": "asset-check.results",
  "version": 2,
  "tool": { "name": "review3d-cli", "version": "0.12.0" },
  "rules": { "commit": "1a2b3c4", "digest": "sha256:..." },
  "context": { "branch": "main" },
  "findings": [],
  "files": [
    {
      "path": "Assets/Art/Props/SM_Crate.fbx",
      "category": "models",
      "type": "Prop",
      "matched": [
        { "attribute": "name", "operator": "starts_with", "values": ["SM_"], "tested": "SM_Crate" }
      ],
      "also_matches": [],
      "mode": "advise",
      "status": "checked", "problem": null,
      "findings": [
        {
          "rule": "geometry.triangle_budget", "severity": "error", "title": "Triangle budget",
          "what": "Parts, or the whole file, with more triangles than the profile allows. Found in one object. Measured 8200; the profile allows at most 5000.",
          "why": "Triangles cost memory and draw time on every frame the asset is seen.",
          "how": "Reduce the mesh, or split detail into LODs. In the Opt workspace, Reduce does the first and Generate LODs the second.",
          "note": "Quest budget for props.",
          "measured": { "value": 8200, "unit": "count", "total": 1 },
          "limit": { "max": 5000, "unit": "count" },
          "objects": ["SM_Crate"],
          "fix": null
        }
      ]
    }
  ]
}
```

The format is `asset-rules`', shared with `fire-cli`; it is written by replacing
the file, so a reader never sees half of one, and the file an earlier run left at
the path is removed first, on a refused command line too, as `--report` is.

- **`files`**: one entry per model, in the order checked. `path` is the model's
  path in the repository, with `/` separators (outside one, the path as reached).
  `category` and `type` are what the rules gave it (`type` is `null` for a model
  no type takes), `matched` is why, `also_matches` the later types it also meets,
  and `mode` its mode. `status` is `checked`, or `unreadable` with `problem`
  saying why: an FBX that would not load, a Git LFS pointer, staged content that
  could not be read.
- **One finding per failing check**, worst first. `title` is the check's name;
  `what` says what was found, how much of the model it is in, and the figure
  measured against the limit; `why` and `how` are the Inspector's own text for the
  check, `why` worded for the profile's engine; `note` is the technical artist's.
  `measured` has the figure as `value` and `unit` when the check states one, and
  `total`, how many triangles, edges, vertices or objects were found; `limit` has
  `max`, `min`, both, `equals` or `patterns`. `objects` names the offending
  objects. `fix` is reserved for automatic fixes and is always `null`.
- **`findings`** at the top are the run's own, such as `tool.too_old`.

Without `--rules`, results are written all the same, for a tool showing a
`--profile` run: `category` is `models`, `type` is `null`, the mode is `advise`,
and `rules.digest` is the profile file's (a built-in's saved form for a
built-in).

### rules check, rules explain and rules catalog

For the technical artist. `rules check` lists the problems in the rules, as
Lookout's `docs/FORMAT.md` lists them, each with its file and where in it -
errors, which make every checker refuse the rules, and warnings - reading the
categories review3d-cli checks against its catalog: a rule review3d-cli doesn't
have, a parameter of the wrong kind or out of range, a set it doesn't offer. It
exits 2 on an error and 1 on a warning, so a CI step can stop on either. `rules
catalog` prints the category review3d-cli provides and every rule it checks - its
rule set, description, parameters, defaults per set and texts - as JSON, with the
tool's version, for Lookout. `rules explain` says, for each file given, how it is
checked: its category, whether Check or a Skip entry leaves it out, every type
tried in order and the condition that decided it, the later types it also meets,
and its mode; the files need not exist. Their text is `asset-rules`', in English.

### Building against unreleased asset-rules

The workspace depends on `asset-rules` by tag. To build against a checkout beside
this one, patch it for that one command:

```sh
cargo build --config 'patch."https://github.com/psmyles/asset-rules".asset-rules.path="../asset-rules"'
```

Nothing outside this repository is involved - no `.cargo/config.toml` above it -
so no other build picks the patch up, and this repository's own config (committed:
it carries the static CRT, D25) stays as it is. The path is relative to the folder
cargo runs in. The build writes the local checkout into `Cargo.lock`, so
`git checkout Cargo.lock` afterwards; never commit a lock it wrote.

## info

```text
review3d-cli info hero.fbx --report stats.json
```

What each model holds, as the Model Stats panel shows it: polygons, triangles and
vertices as the modelling program counts them, GPU vertices as an engine would
build them, draws, materials, UV sets, bones, animations, the file's unit and up
axis; and its size in metres.

A glTF file's unit is always the metre and its up axis +Y: the format fixes both.
Its vertex count is the sum of its primitives' vertices, which is what an engine
uploads, and the same as its GPU vertex count unless the file repeats a vertex.

## render

```text
review3d-cli render parts --frame each --views "iso;front" --look matte,uv-stretch --out sheets --report sheets/render.json
review3d-cli render hero.fbx hero.fbx@lods:50%,25% --look shaded-wire --compare --out compare
```

Pictures of models, drawn without a window through the viewer's own renderer: one
contact sheet per look, a row per model (labelled with its size in metres) and a
column per view. It needs a GPU, or on Linux a software Vulkan driver such as
Mesa's lavapipe; one call starts it once for every model given.

Each model is drawn as the viewer opens it. A skinned one stands in the pose its
file leaves it in, not the pose it was bound to its bones in, unless
`--clip <n>[:<frame>]` poses it on a frame of one of its animations.

The drawing is done by the render engine, `review3d-render`, installed beside
`review3d-cli`; every other command works without it, and without a GPU. It has no
command line of its own.

### What to draw of a model

| Behind its name | |
|---|---|
| `@<preset>` | What this preset makes of it, a row per level: a file, or the name of one that comes with the tool, as `optimize --preset` takes them. A saved preset's per-object settings are matched to the model's objects by name, as `optimize` does. |
| `@lods[:<targets>][/<error>]` | LODs of it at these targets, as `optimize --lods` takes them, and an error limit: `chair.fbx@lods:50%,1500t/0.02`. `0.5,0.25,0.125` when it names none. |
| `#<n>` | One level: that LOD of what the preset or `@lods` makes, or the file's own `_LOD<n>` parts. `#LOD2` is the same as `#2`. |
| `#all` | Each of the file's own levels, a row each. |

A file or folder that is there under its whole name, `@` or `#` and all, is that
file or folder. The same endings work in a `--files-from` list.

A row's number, from 0, is what `--frame <n>` and the report call it by.

### The pictures

| Option | |
|---|---|
| `--out <folder>` | Where they go. Needed, except with `--no-render`. |
| `--name <text>` | What their names start with: `snap` gives `snap_wire.png`, and `snap_wire_2.png` once a sheet is over 16,384 pixels tall. |
| `--look <looks>` | How the models are drawn, separated by commas (below): a sheet for each. `shaded` by default. |
| `--views <views>` | Where from, separated by `;`: `iso`, `iso-back`, `front`, `back`, `left`, `right`, `top`, `bottom`, or `yaw,pitch[,zoom[,x,y,z]]` in degrees, with `x,y,z` the point to look at, from 0 to 1 across what is framed. `iso;iso-back` by default. |
| `--size <WxH>` | The size of one view, `800x600` by default. |
| `--frame all\|each\|<n>` | What each view is framed on. `all`, the default, is every model together, which keeps their sizes comparable. `each` frames each on its own, so parts of every size fill their cells, and reads the models one after another however many there are. A number frames every row on that one. |
| `--singles` | Also write each view of each row as a picture of its own: `snap_wire_s0_v1.png`. |
| `--if-exists fail\|skip\|replace` | When a sheet is already there: stop before anything is drawn (the default), leave that look out, or replace it. |

The looks:

| | |
|---|---|
| `shaded` | As the viewer opens it: its own materials, lit. |
| `matte` | Lit, in one plain grey. |
| `normals` | The direction the surface faces, as a color, always on black. |
| `wire`, `shaded-wire` | Its edges, alone or over plain grey. |
| `checker` | A checker over its texture layout, sized by `--checker-square`. |
| `texel-density`, `uv-stretch` | The heat maps of the UV checks. The first goes by `--uv-density`. |
| `palette` | A vertex color channel read as a palette index (`--index`), in the viewer's built-in palette, with magenta where a value is no index. |
| `red`, `green`, `blue` | That vertex color channel alone as grey, as a bake into it reads. |

### What is in them

| Option | |
|---|---|
| `--background <name>` | `black`, `grey25` (the default), `grey50`, `grey75`, `white` or `gradient`. |
| `--transparent` | Leave the background out, so a view's alpha is the model's coverage. Sheets stay solid, so it goes with `--singles`. |
| `--grid`, `--skeleton` | Draw the ground grid, or the bones. |
| `--colliders none\|<names>` | The collision parts, by name patterns (`*` and `?`) separated by commas. They are drawn as their edges, faint where the model hides them, as the viewer draws them, and each model says which they are. Left out, it is the names engines and tools give them, the viewer's own list (`*_box`, `*_hull`, `UCX_*` and so on). `none` draws every part as it is. |
| `--select <names>` | Mark these parts or bones, as a click in the Outliner does. A bone is marked on the skeleton, which is drawn for it. With `--curves`, only the curves of the marked ones are drawn. |
| `--chrome <l,t,r,b>` | The pixels of each view something else will cover. The model is framed in the rest, and what is covered is dimmed. |
| `--checker-square <m>`, `--uv-density <n>` | The `checker` look's squares at a size in metres, for a layout made at `n` UV units per metre; `--uv-density` also sets the `texel-density` look's target. |
| `--index <r\|g\|b\|a>[:srgb]` | The vertex color channel the `palette` look reads (index / 255; red to start with). `:srgb` when the index was painted as an sRGB color and stored linear. |
| `--clip <n>[:<frame>]` | Pose every model on this frame of this animation, both counted from 0, and frame it on the whole motion. A model without that animation didn't work. |
| `--attach <files>` | With `--clip`: animation files to attach to every model first, as **File > Add Animations** does. Their clips are counted after the model's own. |
| `--curves`, `--curve-style <style>` | With `--clip`: draw the animation curves, `straight` or `smooth`, then `:<width>:<opacity>:<dot size>`. |

`--look`, `--views`, `--colliders`, `--select` and `--attach` go on when they are
given again (`--look wire --look matte`), where any other option's last value wins.

### Measuring against the first

| Option | |
|---|---|
| `--compare` | Measure how far each row's shading normals are from the first one's, in the pixels both cover from the same cameras, and draw where on a sheet of its own, `snap_compare.png`. |
| `--inspect` | Measure how each row's vertices relate to the first one's: which are on its positions, how far the others moved, and whose normals they carry. |
| `--no-render` | Draw nothing, and need no GPU: only the counts, and `--inspect`. No option about the pictures goes with it. |

Exit status 2 also stands for a missing render engine. Everything else is as in
[the contract](#the-contract): a model that can't be read or drawn is left off the
sheets, the rest are drawn, and the exit status is 1.

## The report

```json
{
  "schema": "3d-review.cli-report",
  "version": 1,
  "generator": "review3d-cli 0.12.0",
  "created_unix": 1791907669,
  "command": "optimize",
  "ok": false,
  "problem": null,
  "models": 4,
  "done": 3,
  "skipped": 0,
  "failed": 1,
  "written": 3,
  "outputs": ["build/a.fbx", "build/b.fbx", "build/props/c.fbx"],
  "results": [
    { "file": "props/a.fbx", "status": "done", "notices": [], "...": "..." },
    { "file": "props/d.fbx", "status": "failed", "problem": "...", "notices": [] }
  ]
}
```

Keys are ids and never prose, and their order means nothing. A version only ever
adds fields; a change to what one means is a new version.

### Every command

| Field | |
|---|---|
| `ok` | The exit status as a field: `true` exactly when it is 0. |
| `problem` | Why the run stopped before working on any model (an unreadable preset or profile, no models found), or `null`. |
| `models` | How many models the run set out to work on, counting arguments that turned out not to be there. Always `done + skipped + failed`. |
| `done`, `skipped`, `failed` | How many models came to each. |
| `results` | One entry per model, in the order they were worked on: `file` (the path as reached), `status` (`done`, `skipped` or `failed`), `problem` (why, when it was not `done`), `notices` (warnings and notes that did not stop it, as printed: the same one about many objects is one notice, with how many and the names of a few). |

### optimize

Top level: `written` (files written) and `outputs` (every file written, in order,
so a next step can pick them up).

Each entry, when `done`: `outputs`; `source` (`triangles`, `vertices`, and the
`acmr` / `atvr` / `overdraw` / `overfetch` figures of the model as it came, after
the lossless indexing every engine does); `levels` (per LOD, level 0 first:
`level`, `polygons`, `triangles`, `vertices`, the same four figures,
`simplify_error`, and for a simplified level `target_triangles` (what it was asked
for), `error_limit` (the limit it ran under) and `stopped_by`, which is `null` when
it reached its target and otherwise says what held it above it: `error_limit` (the
shape could go further only past the limit), `topology` (the model's seams and
borders allow no further simplifying at any limit), `volume_limit` or
`distance_limit` (`--max-volume-change` or `--max-distance`). Then how far the level
is from the model as it came: `volume_change` (a share, `-0.05` for 5% lost; `null`
for a model that encloses no volume), `distance_mean` and `distance_max` (shares of
the model's size, sampled both ways) and `normal_deviation_mean` and
`normal_deviation_p95` (the shading normals' turn, in degrees). All of these are
`null` for a level that was not simplified, and the level's line says why it
stopped short in words:
`LOD2: 224 triangles, 242 vertices (target 100, held back by the error limit 0.01)`.
When the preset
had per-object settings, `overrides` gives `rebound`, `by_position` and `dropped`.
These are the figures the Opt workspace's stats cards show, against the same
baseline.

### check

Top level: `profile` (`unity`, `unreal`, `generic` or the file as given; `null`
with `--rules`), `rules` (the `rules.json` as given, with `--rules` only),
`fail_on` (`error`, `warning`, `info`, or `null` for `never`), `flagged` (models
with a finding at `fail_on` or worse), and `errors`, `warnings`, `infos` (failing
checks of each severity, over every model).

With `--rules`, every entry also has `category`, `type`, `matched` (why, in
words), `also_matches` and `mode`, as the results have them; a model no type takes
is checked against the category's defaults. A model in another checker's
category, or one the rules leave out, is `skipped`.

Each entry, when `done`: `flagged`, `worst` (the worst severity found, or `null`),
`errors`, `warnings`, `infos` (this model's failing checks of each severity),
`cached` (`true` when a `--staged` run took it from the cache, which leaves out
the next three),
`passed`, `not_evaluated`, and `audit`, the full `3d-review.audit-report` document
the Aud workspace's **Save report** writes, with every finding's objects, faces and
points numbered as the modelling program numbers them. Its `source.unit_meters` and
`source.up_axis` are written as `info`'s `unit_meters` and `up_axis` are, and its
`source.collision_meshes` names the parts read as collision meshes, by their names
and the profile's: the checks on UVs, shading and budgets leave those out, since
they are never drawn.

### info

Top level: `polygons`, `triangles`, `vertices`, `gpu_vertices`, summed over every
model, so a single-model run's are that model's.

Each entry, when `done`: `counts` (`polygons`, `triangles`, `vertices`,
`gpu_vertices`, `draws`, `materials`, `uv_sets`, `bones`, `clips`, `nodes`),
`unit_meters` (the file's unit in meters, `0` when it declares none, written as the
shortest number that is it: `0.01` for centimeters) and `up_axis` (`positive_x`,
`negative_x`, `positive_y`, `negative_y`, `positive_z` or `negative_z`, the words
an audit profile's up-axis target uses, or `null` when the file names none; a
glTF file's is always `positive_y`),
`bounds_m` (the model's box: `min`, `max` and `size`, each `[x, y, z]` in metres and
in the file's own axes, which `up_axis` names; `null` for a model with no
geometry) and `node_bounds` (the same box for each object that owns triangles, with
its `node` index and `name`, in node order).

### render

Top level: `written` (pictures written), `outputs` (every one, in order),
`pictures` (the same with what each shows: `file`; `look`, or `compare`; `view`, or
`null` for a sheet, which has them all; and `subjects`, the numbers of the rows on
it) and `framing` (`all`, `each`, or the number of the row all are framed on). With
`--no-render`, none of these.

Each entry, when `done`: `subjects`, one for each row it gave: `index` (its number
in the run), `label`, `triangles`, `gpu_vertices`, `bounds_m` (as `info` has it),
and against the first row, `comparison` with `--compare` (`mean_degrees`,
`median_degrees`, `p90_degrees`, `past_10_percent`, `past_20_percent`,
`silhouette_percent`) and `inspection` with `--inspect` (`on_a_position_percent`,
and the spread - `count`, `mean`, `median`, `p90`, `p99`, `max` - of
`kept_normal_degrees`, `moved_distance` as a share of the first one's size,
`moved_normal_degrees` and `own_faces_degrees`).
