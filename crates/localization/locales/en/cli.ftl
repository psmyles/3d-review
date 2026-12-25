### `review3d-cli`: what the console tool prints.
###
### Option names (`--out`, `--if-exists`) and the words a choice takes (`skip`,
### `file-per-lod`) are the command line's own syntax and stay as they are in every
### language. So do the program's name and the `.fbx` extension. Every line is read
### in a terminal, in Launcher's run log, or by a script matching it, so a message
### that reports a problem keeps the same wording from one release to the next.

## Help

cli-help-about = Optimizes, checks and draws 3D models without opening 3D Review.
cli-help-usage = Usage:
cli-help-commands = Commands:
cli-help-options = Options:
cli-help-models = Give any mix of models (.fbx, .gltf or .glb) and folders. A folder stands for the models in it.
cli-help-more = Run review3d-cli <command> --help to see a command's options.
cli-help-usage-main = review3d-cli <command> <models or folders>... [options]
cli-help-usage-optimize = review3d-cli optimize <models or folders>... --out <folder> [options]
cli-help-usage-audit = review3d-cli check <models or folders>... | --staged [options]
cli-help-usage-info = review3d-cli info <models or folders>... [options]
cli-help-usage-render = review3d-cli render <models or folders>... --out <folder> [options]
cli-help-usage-rules-check = review3d-cli rules check <rules.json>
cli-help-usage-rules-explain = review3d-cli rules explain <files>... --rules <rules.json>
cli-help-usage-rules-catalog = review3d-cli rules catalog
cli-help-command-optimize = Simplify models, make LODs and save them as FBX or glTF.
cli-help-command-audit = Check models against an engine's built-in rules, or against Asset Check's.
cli-help-command-info = Show what a model holds: polygons, triangles, vertices and more.
cli-help-command-render = Draw pictures of models, from any side and in any of the viewer's looks.
cli-help-command-rules = Check Asset Check's rules for mistakes, say how a file is checked and why, or print every check review3d-cli has.

# What heads a group of options. The first is what a line of a `--jobs` list may set too.
cli-help-group-each-model = For each model (a line of a --jobs list can set these too):
cli-help-group-whole-run = For the whole run:
cli-help-group-pictures = The pictures:
cli-help-group-scene = What is in them:
cli-help-group-animation = The pose:
cli-help-group-measured = Measuring each model against the first:
cli-help-group-starters = Presets that come with 3D Review, for --preset:
cli-help-group-looks = Looks, for --look:
cli-help-group-endings = Behind a model's name, for what to draw of it (chair.fbx@lods#1):
cli-help-group-models = Options of every command that works on models:

# What an option takes, shown after it: `--out <folder>`.
cli-help-value-folder = folder
cli-help-value-file = file
cli-help-value-targets = targets
cli-help-value-target = target
cli-help-value-limit = limit
cli-help-value-flags = flags
cli-help-value-share = share
cli-help-value-text = text
cli-help-value-looks = looks
cli-help-value-views = views
cli-help-value-size = WxH
cli-help-value-number = number
cli-help-value-names = names
cli-help-value-colliders = names or none
# The left, top, right and bottom edge.
cli-help-value-edges = l,t,r,b
cli-help-value-metres = metres
cli-help-value-clip = clip[:frame]
cli-help-value-files = files
cli-help-value-style = style
# Asset Check's configuration file, which keeps this name in every language.
cli-help-value-rules = rules.json
cli-help-value-preset = name or file

cli-help-option-out = The folder the optimized models go in. Models found in a folder keep their subfolders.
cli-help-option-preset = The operations to run: a preset saved from 3D Review's Opt workspace, or the name of one of those below.
cli-help-option-lods = The LODs to make, as shares of the triangles (0.5,0.25 or 50%,25%) or as numbers of triangles (750t,375t), in any mix. none makes no LODs.
cli-help-option-target-error = The error limit of the Reduce and of every LOD level: how far the surface may move, as a share of the model's size (0.01 by default), or in the model's own units with the error-absolute flag. A level stops short of its target rather than go past it.
cli-help-option-simplifier = The simplifier the Reduce and the LOD chain use: preserve-attributes (the default), standard or sloppy.
cli-help-option-simplify-flags = The simplifier's flags, the whole set, in place of the preset's: any of lock-border, error-absolute, prune, regularize, regularize-light, collapse-across-seams, preserve-folds and clamp-attribute-error, separated by commas, or none.
cli-help-option-jobs = Also work on the models listed in this file, one per line, each followed by options for it alone (such as --reduce 1500t --lods 750t,375t), which take the place of the command line's for that model.
cli-help-option-max-volume-change = The most any object's volume may change from the model as it came, as a share or a percentage (0.05 or 5%): a level stops above its target rather than pass it. none switches the preset's limit off. Off unless set.
cli-help-option-max-distance = The farthest any object's surface may move from the model as it came, as a share of the object's size (0.01 or 1%): a level stops above its target rather than pass it. none switches the preset's limit off. Off unless set.
cli-help-option-reduce = Simplify the model itself to this share of its triangles (0.5 or 50%), or to this many triangles (1500t), before any LODs are made.
cli-help-option-packaging = single-file puts every LOD in one file; file-per-lod writes name_LOD0, name_LOD1 and so on, a file each.
cli-help-option-hierarchy = rebuild keeps the model's hierarchy; flat writes every mesh at the top level.
cli-help-option-format = Write binary FBX, ASCII FBX, or glb (binary glTF). Without it, a glTF model is written as glb, and any other as the preset says, or as binary FBX.
cli-help-option-tangents = What a glb writes as tangents: the source's own (the default), MikkTSpace tangents worked out from the written mesh, or none.
cli-help-option-strip-custom-attributes = Leave the custom vertex attributes (glTF names starting with _) out of a glb.
cli-help-option-suffix = Add this to the end of each file name.
cli-help-option-if-exists = When a file it would write is already there: fail that model (the default), skip it, or replace the file.
cli-help-option-replace-models = Let each model's results replace the model itself, when --out and --suffix put them there.
cli-help-option-profile = The rules to check against: unity, unreal, generic (the default), or an audit profile saved from 3D Review.
cli-help-option-fail-on = The lowest severity that makes the run fail: error (the default, or warning with --rules), warning, info, or never.
cli-help-option-rules = Asset Check's rules.json: each model's category, type and settings come from its extension, name and folder. Not with --profile.
cli-help-option-rules-file = The rules.json to check, or to explain from.
cli-help-option-results = Write Asset Check's results to this JSON file: what is wrong with each model, why it matters and how to fix it.
cli-help-option-staged = Check the models staged for the next commit, as they are staged, instead of models named here.
cli-help-option-pictures-out = The folder the pictures go in: a sheet for each look, with a row for each model and a column for each view.
cli-help-option-name = What the pictures' names start with (snap by default): snap_wire.png.
cli-help-option-look = How the models are drawn, separated by commas: a sheet for each. They are listed below (shaded by default).
cli-help-option-views = Where they are seen from, separated by ; - any of iso, iso-back, front, back, left, right, top and bottom, or your own as yaw,pitch[,zoom[,x,y,z]] in degrees, with x,y,z the point to look at, from 0 to 1 across the model (iso;iso-back by default).
cli-help-option-size = The size of one view in pixels (800x600 by default).
cli-help-option-frame = What each view shows: all the models together (the default), so that their sizes compare, each one filling its own, or the model with this number, counted from 0, for every one.
cli-help-option-singles = Also write each view of each model as a picture of its own.
cli-help-option-pictures-if-exists = When a picture it would write is already there: stop (the default), leave it and skip that look, or replace it.
cli-help-option-background = What is behind the models (grey25 by default).
cli-help-option-transparent = Leave the background out, for a picture to put on something else. Sheets stay solid, so use it with --singles.
cli-help-option-grid = Draw the ground grid.
cli-help-option-skeleton = Draw the bones.
cli-help-option-colliders = The collision parts, by name with * and ?, separated by commas. They are drawn as their edges, faint where the model hides them. Without it, the names engines and tools give them (*_box, UCX_* and the like). none draws every part as it is.
cli-help-option-select = Mark the parts or bones with these names, separated by commas, as a click in the Outliner does. With --curves, only the curves of the marked ones are drawn.
cli-help-option-chrome = How much of each view something else will cover, in pixels from the left, top, right and bottom. The model is framed in the rest, and what is covered is dimmed.
cli-help-option-checker-square = How big the checker look's squares are on the model, in metres, for a texture layout of --uv-density. Without it, there are 128 across a texture.
cli-help-option-uv-density = How many times a texture is meant to repeat over a metre (1 by default). What the texel-density look goes by, and --checker-square.
cli-help-option-index = The channel the palette look reads (r by default), with :srgb when it was painted as an sRGB color.
cli-help-option-clip = Draw the models at this frame of this animation, both counted from 0 (its first frame by default). The views show the whole motion.
cli-help-option-attach = Animation files to add to each model, as File > Add Animations does, separated by commas. Their clips are counted after the model's own.
cli-help-option-curves = With --clip: draw the path each animated part takes.
cli-help-option-curve-style = How --curves draws them: straight (the default) or smooth, then the line's width, its opacity from 0 to 1 and the size of the dots, as smooth:2:0.5:4.
cli-help-option-compare = Measure how far each model's normals are from the first one's, and draw where, on a sheet of its own.
cli-help-option-inspect = Measure which of the first model's vertices and normals each other model kept.
cli-help-option-no-render = Draw nothing: only count the models' triangles, or measure them with --inspect.
cli-help-ending-preset = What this preset makes of it: a file, or a name that optimize --preset takes.
cli-help-ending-lods = LODs of it, with the targets of optimize --lods and an error limit. Either can be left out.
cli-help-ending-level = One level: its LOD<n> parts, or that LOD of what a preset or @lods makes.
cli-help-ending-all = Every level, a row each.
cli-help-option-files-from = Also work on the models and folders listed in this file, one per line.
cli-help-option-recurse = Also look in the folders inside each folder.
cli-help-option-report = Write what happened to this JSON file, for a script or a tool to read. - writes it to standard output, and everything else to standard error.
cli-help-option-progress-bar = Show progress on the terminal's tab or taskbar button. auto (the default) does where the terminal is known to show it.
cli-help-option-help = Show this help.
cli-help-option-version = Show the version.

## A command line it cannot follow (exit status 2, before anything runs)

cli-usage-hint = Run { $help } to see what it takes.
# `$commands` is every command, as `cli-usage-list` lists them.
cli-usage-no-command = Give a command. The commands are { $commands }.
cli-usage-unknown-command = There is no command { $command }. The commands are { $commands }.
# Several words in a row: `optimize, check and info`.
cli-usage-list = { $most } and { $last }
cli-usage-unknown-option = There is no option { $option } here.
# An option of other commands. `$commands` is which, as `cli-usage-list` lists them.
cli-usage-option-elsewhere = { $option } is an option of { $commands }, not of { $command }.
cli-usage-needs-value = { $option } needs a value.
cli-usage-takes-no-value = { $option } takes no value.
cli-usage-bad-choice = { $option } takes { $choices }, not "{ $value }".
cli-usage-bad-ratio = { $option } takes a share between 0.01 and 1, or a percentage, such as 0.5 or 50%, not "{ $value }".
cli-usage-bad-error = { $option } takes an error limit between 0 and 1, such as 0.01, not "{ $value }".
cli-usage-bad-limit = { $option } takes a percentage between { $min }% and { $max }%, a share such as 0.05, or none, not "{ $value }".
cli-usage-bad-count = { $option } takes a whole number of triangles between 1 and { $max } followed by t, such as 1500t, not "{ $value }".
cli-usage-too-many-lods = { $option } makes at most { $max } LODs.
cli-usage-no-models = Give at least one model or folder.
cli-usage-needs-out = optimize needs --out, the folder the optimized models go in.
cli-usage-nothing-to-do = Say what to do to the models: --preset, --lods or --reduce.
cli-usage-pictures-need-out = render needs --out, the folder the pictures go in.
# `$needed` is the option it goes with, and a value for it where that matters: `--look checker`.
cli-usage-idle = { $option } does nothing without { $needed }.
# Two options, either of which will do.
cli-usage-either = { $one } or { $other }
cli-usage-draws-nothing = { $option } is about the pictures, and --no-render makes none.
cli-usage-chrome-covers-all = --chrome leaves nothing of a view to draw in.
# `$views` lists the views there are.
cli-usage-bad-view = { $option } takes { $views }, or yaw,pitch[,zoom[,x,y,z]] in degrees, not "{ $value }".
cli-usage-bad-size = { $option } takes a width and a height between { $min } and { $max }, such as 800x600, not "{ $value }".
cli-usage-bad-chrome = { $option } takes the pixels covered on the left, top, right and bottom, such as 260,40,300,30, not "{ $value }".
cli-usage-bad-frame = { $option } takes all, each, or a model's number, counted from 0, not "{ $value }".
cli-usage-bad-clip = { $option } takes an animation's number and a frame of it, both counted from 0, such as 0:12, not "{ $value }".
cli-usage-bad-curve-style = { $option } takes straight or smooth, then a width, an opacity and a dot size, such as smooth:2:0.5:4, not "{ $value }".
cli-usage-not-above-zero = { $option } takes a number above 0, not "{ $value }".
cli-usage-bad-name = { $option } takes the start of a file's name, not "{ $value }".
cli-usage-bad-pattern = { $option } can't read the name { $value }.
# `$ending` is what was written behind a model's name on the command line.
cli-usage-bad-ending = Behind a model's name goes @<preset> or @lods, then #<level> or #all, not "{ $ending }".
cli-usage-rules-and-profile = Give --rules or --profile, not both: with --rules, each model's profile comes from the rules.
cli-usage-staged-and-models = --staged checks the models staged for the next commit, so give no models or --files-from with it.
cli-usage-rules-no-command = Say what to do: rules check, rules explain or rules catalog.
cli-usage-rules-unknown-command = There is no command rules { $command }. The commands are rules check, rules explain and rules catalog.
cli-usage-rules-catalog-alone = rules catalog takes no files and no --rules.
cli-usage-rules-check-one = rules check takes one rules.json.
cli-usage-rules-explain-needs-rules = rules explain needs --rules, the rules.json to explain from.
cli-usage-rules-explain-no-files = Give at least one file for rules explain to explain.

## What a run says

# A command run by the name it had before, which still works.
cli-old-command = { $old } is called { $word } now. Both names work.
cli-results-failed = Couldn't write the results { $file }: { $reason }
cli-jobs-unreadable = Couldn't read the job list { $file }: { $reason }
cli-jobs-bad-line = { $file }, line { $line }: { $problem }
cli-jobs-needs-model = A job starts with its model, then its options.
cli-jobs-one-model = A job is one model; give each its own line.
cli-jobs-not-per-model = { $option } is for the whole run, so it goes on the command line rather than on a job's line.

## optimize

cli-optimize-start = { $count ->
        [one] Optimizing one model into { $out }.
       *[other] Optimizing { $count } models into { $out }.
    }
cli-optimize-nothing-enabled = The preset has nothing switched on, and no --lods or --reduce was given.
cli-optimize-level = LOD{ $level }: { $triangles } triangles, { $vertices } vertices
cli-optimize-level-held-by-limit = { $line } (target { $target }, held back by the error limit { $limit })
cli-optimize-level-held-by-seams = { $line } (target { $target }, held back by the model's seams and borders)
cli-optimize-level-held-by-volume = { $line } (target { $target }, held back by the volume limit { $limit })
cli-optimize-level-held-by-distance = { $line } (target { $target }, held back by the distance limit { $limit })
cli-optimize-wrote = Wrote { $file }
cli-optimize-failed = Couldn't optimize { $file }: { $problem }
cli-optimize-done = Done: { $done } optimized, { $skipped } skipped, { $failed } didn't work.

## check

cli-audit-start = { $count ->
        [one] Checking one model against the { $profile } profile.
       *[other] Checking { $count } models against the { $profile } profile.
    }
cli-audit-profile-unreadable = Couldn't read the audit profile { $file }: { $reason }
# Heads the lines saying what an audit profile sets that review3d-cli can't use.
cli-audit-passed-over = { $file }: review3d-cli passes over what it can't use here, and goes by the defaults instead:
cli-audit-failed = Couldn't check { $file }: { $problem }
cli-audit-done = Done: { $done } checked, { $failed } didn't work.
cli-audit-flagged = { $count ->
        [one] One model has findings at { $severity } or worse.
       *[other] { $count } models have findings at { $severity } or worse.
    }

## check with Asset Check's rules (--rules, --staged)

cli-audit-start-rules = { $count ->
        [one] Checking one model against the rules in { $file }.
       *[other] Checking { $count } models against the rules in { $file }.
    }
# The type the rules gave a model, and why: `$kind` is the type's name as the rules give it,
# `$why` its conditions, as asset-rules words them (name starts with "SK_").
cli-audit-checked-as = Checked as { $kind }: { $why }
# A model no type takes. `$category` is the category's name, e.g. Models.
cli-audit-checked-defaults = No type takes it, so { $category }' defaults apply.
cli-audit-enforced = Its mode is Enforce: an error stops the commit.
# Later types whose conditions also hold. `$types` is their names.
cli-audit-also-meets = It also meets { $types }, but the first type wins.
# A finding said on one line: `$severity` is Error, Warning or Info.
cli-audit-finding = { $severity }: { $text }
cli-audit-cached = Unchanged since it was last checked against these rules, so these are the results from then.
cli-audit-ignored = Left out: no category in the rules takes its extension.
# `$category` is the category it's in, `$checker` the program that checks that category.
cli-audit-other-tool = Left out: it's in { $category }, which { $checker } checks.
cli-audit-not-in-check = Left out: it isn't in the paths the rules check (Check).
# `$label` is what the rules call the files they skip, e.g. Third-party.
cli-audit-skipped-labelled = Left out: the rules skip it ({ $label }).
cli-rules-unreadable = Couldn't read the rules { $file }: { $reason }
cli-rules-refused = Can't use the rules { $file }: they have errors, so nothing was checked.
cli-staged-failed = Couldn't list the staged files: { $reason }
cli-staged-unreadable = Couldn't read what is staged: { $reason }
cli-staged-buffer-missing = { $file } holds part of this model and isn't in the commit, so the model won't open for anyone else. Stage it too.
cli-staged-none = No models are staged.

## info

cli-info-counts = Polygons: { $polygons }, triangles: { $triangles }, vertices: { $vertices }, GPU vertices: { $gpu_vertices }
cli-info-parts = Draws: { $draws }, materials: { $materials }, UV sets: { $uv_sets }, bones: { $bones }, animations: { $clips }
cli-info-unit = Unit: { $unit }
cli-info-up = Up: { $axis }
cli-info-size = Size: { $x } x { $y } x { $z } m
cli-info-failed = Couldn't read { $file }: { $problem }
cli-info-done = Done: { $done } read, { $failed } didn't work.

## render

cli-render-start = { $count ->
        [one] Drawing one model into { $out }.
       *[other] Drawing { $count } models into { $out }.
    }
cli-render-measuring = { $count ->
        [one] Measuring one model.
       *[other] Measuring { $count } models.
    }
cli-render-wrote = Wrote { $file }
cli-render-failed = Couldn't draw { $file }: { $problem }
cli-render-done = Done: { $done } drawn, { $skipped } skipped, { $failed } didn't work. { $pictures ->
        [one] 1 picture written.
       *[other] { $pictures } pictures written.
    }
cli-render-measured = Done: { $done } measured, { $failed } didn't work.
cli-render-engine-gone = The render engine stopped before it was done.
cli-render-engine-of-another-version = The render engine beside review3d-cli is from another version. Reinstall, or build both (cargo build --bin review3d-render).
cli-render-no-engine = The render engine is missing: review3d-render should be beside review3d-cli. Reinstall, or build it (cargo build --bin review3d-render).
cli-render-engine-failed = Couldn't start the render engine ({ $engine }): { $error }
