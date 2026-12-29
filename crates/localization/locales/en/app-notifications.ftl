### The notice cards `app` raises.
###
### Library error text is deliberately *not* localized (invariant 12): an
### `ImportError` or `OptError` is a diagnostic, it is what a bug report quotes,
### and its crate must not know about text. So the lead line is a message here and
### the diagnostic rides in as `{ $detail }`.

## Loading

app-notifications-loading = Loading { $file }...
app-notifications-loading-files = Loading { $count } files...
app-notifications-loaded = Loaded { $file } in { $seconds }s
app-notifications-reloaded = Reloaded { $file } in { $seconds }s, as it changed on disk
app-notifications-couldnt-load = Couldn't load { $file }: { $detail }
# The model's file changed on disk (Reload Changed Files), and what is in it now is
# not a model.
app-notifications-couldnt-reload =
    { $file } changed, but the new version could not be read. The model on screen is
    still the one from before. { $detail }

# The loading card's Cancel was clicked while the file was still being read...
app-notifications-load-cancelled = Loading cancelled
# ...and once the model was on screen, while the viewer was still measuring it.
app-notifications-measuring-cancelled =
    Stopped measuring the model. It is open, but some numbers in the stats stay empty until
    you open it again.
app-notifications-couldnt-measure =
    Couldn't finish measuring the model: { $detail }
    It is open, but until you open it again some numbers stay empty and clicking its parts
    may not select them.

# Animation files attached to the model on screen, so their clips play on it.
app-notifications-attached = { $clips ->
        [one] Added one animation from { $file }
       *[other] Added { $clips } animations from { $file }
    }
app-notifications-attached-files = Added { $clips } animations from { $count } files
# An attached animation file that does not line up with the model everywhere, as
# the title of a card listing what differs.
app-notifications-attached-mismatch = { $file } does not fully match { $model }

# Files opened together that were left out, as the title of a card listing them.
app-notifications-not-loaded = { $count ->
        [one] One file was not loaded
       *[other] { $count } files were not loaded
    }
app-notifications-not-loaded-second-model =
    { $file } is a second model. Only one model is shown at a time, so open it on its own
    to look at it.
app-notifications-not-loaded-no-match = Nothing in { $file } matches { $model }.
# A model exported again while it is open keeps what the user did to it here. The
# title of a card listing what could not be kept, one line per part or material.
app-notifications-changes-dropped =
    Some of your changes could not be kept. { $file } no longer has these, or has them
    under another name:
app-notifications-changes-dropped-material = Material { $name }: your edits and textures
app-notifications-changes-dropped-opt = { $name }: its optimize settings
app-notifications-changes-dropped-hidden = { $name }: was hidden
app-notifications-changes-dropped-selected = { $name }: was selected
# A part the file gives no name, as the Outliner calls it.
app-notifications-unnamed-node = Node { $index }
# The model itself is fine and already on screen; what failed is the capture the
# exporter writes back, so the notice has to say that rather than read as a load
# failure.
app-notifications-couldnt-read-properties =
    Couldn't read the file's extra properties: { $detail }
    The model itself is fine and you can keep working with it. But if you export it,
    the extra settings the viewer does not show (such as custom properties) would be
    lost.
# A file that loaded with parts the importer could not read left out - a malformed
# animation key, blend shape or skin binding is dropped on its own rather than
# failing the file. Each line under it says what one of them was (labels-import).
app-notifications-loaded-with-repairs =
    { $file } loaded, but some of it could not be read and was left out.

# Import stages, shown on the loading card as the worker moves through them.
# `import` keeps its own English `label()` for the profiling channel; these are
# what the card says.
app-notifications-stage-reading = Reading
app-notifications-stage-building = Building mesh
app-notifications-stage-extras = Reading source properties
app-notifications-stage-measuring = Measuring animation
app-notifications-stage-finishing = Measuring stats

# The stage line under the loading card's title: what the import is doing, and a
# percentage for the one stage that has a real denominator.
app-notifications-stage-line = { $stage }...
app-notifications-stage-line-percent = { $stage }... { $percent }%

## Textures

app-notifications-decoding = Decoding { $file }...
app-notifications-reloading = Reloading { $file }...
app-notifications-texture-loaded = Loaded { $file }
app-notifications-texture-reloaded = Reloaded { $file }
app-notifications-texture-failed = Couldn't load { $file }
app-notifications-texture-cancelled = Loading the texture was cancelled
# The textures the model's own materials name, found where the file says they are
# (or beside it) or embedded in it, and bound as the model loads.
app-notifications-loading-textures = Loading the model's textures...
app-notifications-model-textures-cancelled =
    Loading the model's textures was cancelled. Open the model again to load them.
app-notifications-model-textures-failed = Couldn't load the model's textures: { $detail }
# A card listing the textures the model names that could not be loaded, one per
# line under it.
app-notifications-textures-not-loaded = { $count ->
        [one] One texture { $model } uses could not be loaded
       *[other] { $count } textures { $model } uses could not be loaded
    }
app-notifications-texture-not-found = { $file } was not found where the model says it is, or beside it
app-notifications-texture-unreadable = { $file } could not be read: { $detail }

## Opt

app-notifications-optimizing = Optimizing mesh...

# The stage line under the optimizing card's title: which step of the run is
# going, and - for a step that works through a list - how far through it is. The
# operations that rebuild one object at a time name the object, because on a
# dense mesh a single one can take a while and its name is what says the run is
# still moving.
app-notifications-opt-stage = { $stage }...
app-notifications-opt-stage-count = { $stage }... { $done } of { $total }
app-notifications-opt-stage-object = { $stage }: { $object } ({ $done } of { $total })
app-notifications-opt-stage-preparing = Preparing the mesh
app-notifications-opt-stage-measuring = Measuring the source
app-notifications-opt-stage-assembling = Rebuilding the mesh
app-notifications-exporting = Exporting FBX...
app-notifications-export-failed = Export failed: { $detail }
app-notifications-optimization-warning = Optimization warning
app-notifications-optimization-warnings = { $count } optimization warnings
app-notifications-couldnt-save = Couldn't save { $file }
app-notifications-couldnt-read = Couldn't read { $file }
app-notifications-preset-loaded = Loaded { $file }
app-notifications-palette-loaded = Loaded the palette { $file }: { $count } colors
app-notifications-palette-not-read = Couldn't read the palette { $file }: { $why }
app-notifications-palette-why-file = the file could not be opened.
app-notifications-palette-why-json = it is not JSON holding a list of colors.
app-notifications-palette-why-entry = entry { $entry } (counting from 0) is not a color.
app-notifications-palette-why-empty = it holds no colors.
app-notifications-palette-why-too-many = it holds { $count } colors, and an index can name only 256.
app-notifications-palette-why-image = it is not an image this viewer can read.

## Updates

app-notifications-checking-for-updates = Checking for updates...
app-notifications-update-available = Version { $version } is available. Opening the releases page...
app-notifications-update-latest = You have the latest version ({ $version }).
app-notifications-update-check-failed = Couldn't check for updates: { $detail }

## The command-line tool (macOS)

# Once, at the first launch without a review3d-cli on the PATH. The menu path is the
# application menu's own item (menu-install-command-line-tool).
app-notifications-cli-not-on-path =
    To use { $product } from a terminal or a script, choose { $product } > Install
    Command Line Tool... It adds the { $command } command.
app-notifications-cli-installed =
    Installed the { $command } command at { $link }. Open a new terminal window to use it.
app-notifications-cli-install-not-bundled =
    There is no command-line tool to install: this is not a packaged build of { $product }.
app-notifications-cli-install-not-in-applications =
    Move { $product } to your Applications folder and open it from there first: a link
    to this copy would stop working.
app-notifications-cli-install-occupied =
    { $link } already exists and is not a link to { $product }. Remove it and try again.
app-notifications-cli-install-failed = Couldn't install the { $command } command: { $detail }

## Tracy

app-notifications-tracy-on-next-launch = Tracy profiling will be on from the next time you start the viewer.
app-notifications-tracy-off-next-launch = Tracy profiling will be off from the next time you start the viewer.

## The graphics device

app-notifications-gpu-scene-failed = Some of the view could not be drawn: { $detail }
# { $detail } says what of it did not fit, and how big that is.
app-notifications-gpu-model-too-big = This model is too big for all of it to be drawn: { $detail }
app-notifications-gpu-ui-failed = UI render failed: { $detail }
# The title of a card listing the textures the device had no room for, one per line.
app-notifications-gpu-textures-refused = { $count ->
        [one] One texture did not fit in graphics memory, so it is not shown
       *[other] { $count } textures did not fit in graphics memory, so they are not shown
    }

## Mode notices

# Named after the key that switched the view, so it is one word and always fits.
app-notifications-buffer-mode = Buffer: { $buffer }

## The export's own report

app-notifications-exported-one = Exported { $file } ({ $triangles } triangles)
app-notifications-exported-many = Exported { $files } files ({ $triangles } triangles)
# When the export wrote nothing named - a chain with no file to point at.
app-notifications-exported-fallback = the mesh

app-notifications-export-incomplete = Export incomplete
app-notifications-export-incomplete-file = { $file } could not be replaced: { $reason }
app-notifications-export-nothing-changed = Nothing on disk was changed.
app-notifications-export-replaced = These files were replaced by this export:

## The rest of the notices

app-notifications-dialog-failed = Couldn't open the file dialog
# After Copy review3d-cli command in Opt or Aud.
app-notifications-command-copied = Command copied. Paste it into a terminal to run it.
# Asked for a second file dialog while one is still open, which may be behind
# another window.
app-notifications-dialog-already-open = A file dialog is already open. Finish or cancel it first.
app-notifications-optimization-failed = Optimization failed: { $detail }
# The optimizing card's Cancel was clicked; the view goes back to the last result
# that finished, and nothing runs again on its own.
app-notifications-optimization-cancelled = Optimization cancelled. Change anything in the list to run it again.
# The export card's Cancel was clicked, and the export stopped before it replaced
# any file.
app-notifications-export-cancelled = Export cancelled. Nothing on disk was changed.
app-notifications-nothing-to-export = Nothing to export yet - add an operation to the list first.
app-notifications-preset-build-failed = Couldn't build the preset: { $detail }
app-notifications-preset-saved = Saved { $file }
app-notifications-preset-load-failed = Couldn't load that preset: { $detail }
app-notifications-last-stack-reset = The Opt operations you used last couldn't be read, so
    the list starts empty: { $detail }
# `$operations` holds the names as the kept list spells them.
app-notifications-last-stack-shortened = The Opt operations you used last include some this
    version doesn't have, so they were left out: { $operations }
app-notifications-watcher-unavailable = Files will not reload on their own (the file watcher could not start)
    .description = Normally a texture refreshes by itself when you save it in your paint
        program, and the model when you export it again. That will not happen this time;
        reopen the model to pick up a change.
app-notifications-watch-failed = { $file } will not reload on its own when it changes
