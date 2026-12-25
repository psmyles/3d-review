### What a run over models prints whichever command of `review3d-cli` makes it: the
### models it finds, the files it writes and the report.
###
### As in `cli.ftl`, option names and file extensions are the command line's own
### syntax and stay as they are in every language, and a message that reports a
### problem keeps the same wording from one release to the next, so a script or a
### tool can match it.

## The models

batch-no-models = Found no models to work on.
batch-not-there = { $file } isn't there.
# A model with something behind its name that can't be followed: `$problem` says why.
batch-ending-of = { $file }: { $problem }
batch-folder-unreadable = Couldn't look in { $folder }: { $reason }
batch-files-from-unreadable = Couldn't read the list { $file }: { $reason }
batch-preset-unreadable = Couldn't read the preset { $file }: { $reason }
# The `$reason` for a preset given by a name that is no file and none that comes with 3D
# Review. `$names` lists those.
batch-no-such-starter = there is no such file, and the presets that come with 3D Review are { $names }.
# The `$reason` for a preset with operations this version does not have: removed from it,
# or newer than it. `$operations` holds their names as the file spells them.
batch-preset-unknown-operations = this version of 3D Review doesn't have an operation it uses: { $operations }. Open the preset in 3D Review and save it again to go on without it.
# `$note` is a sentence about the preset: one of its settings could not be used.
batch-preset-note = { $file }: { $note }

## What a model comes to

batch-warning = Warning: { $text }
batch-note = Note: { $text }
# One warning for all the objects it is the same for. `$text` is the warning about the
# first of them and `$names` lists the rest, or a few of them.
batch-same-for-more = { $count ->
        [one] { $text } The same goes for { $names }.
       *[other] { $text } The same goes for { $count } more: { $names }.
    }
# `Arm, Leg, Hand and 2 others`
batch-and-others = { $names } and { $count } others
# What the viewer says with the names of its own controls.
batch-simplifier-stalled =
    The simplifier removed almost nothing: this mesh has an attribute seam at nearly every
    edge, which it does not cross unless it is told to. Add collapse-across-seams to
    --simplify-flags, or use a preset with a Weld operation that has 'Compare normals' off.
# A model whose work stopped on a mistake in the program. `$fault` is what the program
# says about it, in English, for whoever fixes it.
batch-fault = This model runs into a bug in 3D Review ({ $fault }). Please report it.

## The files a run writes

batch-skipped = Skipped: { $file } is already there.
batch-exists = { $file } is already there. Use --if-exists skip or --if-exists replace to go on.
batch-is-a-model = { $file } is one of the models being optimized. Choose another --out folder, or add a --suffix.
batch-is-this-model = { $file } is one of the models being optimized: this one. Choose another --out folder, add a --suffix, or replace it with --replace-models.
batch-written-twice = { $file } is also where { $other } goes. Give the two models different names, or optimize them into different --out folders.
batch-report-failed = Couldn't write the report { $file }: { $reason }

## The presets that come with 3D Review, as `--help` lists them

batch-starter-cleanup = Merges duplicate vertices, drops empty and repeated triangles and puts the rest in the order a GPU reads fastest. It looks the same as before.
batch-starter-lod-chain = cleanup, then LODs with a half, a quarter and an eighth of the triangles, each stopping sooner where the shape would change too much.
batch-starter-mobile = cleanup, with the model brought down to a quarter of its triangles, stopping sooner where the shape would change too much.
batch-starter-collision = Replaces each object with its convex hull, of at most 32 vertices: a collision mesh for a physics engine.

## The looks `review3d-cli render` draws a model in, as `--help` lists them

batch-look-shaded = As the viewer opens it: its own materials, lit.
batch-look-matte = Lit, in one plain grey: the shape and the shading alone.
batch-look-normals = The direction the surface faces, as a color, with no lighting, always on black.
batch-look-wire = Its edges alone (wireframe works too).
batch-look-shaded-wire = Its edges over plain grey (shaded-wireframe works too).
batch-look-checker = A checker over its texture layout: stretched squares are stretched textures. See --checker-square.
batch-look-texel-density = Each face by how many texture pixels it gets: green at --uv-density, blue below it, red above.
batch-look-uv-stretch = Each face by how much its texture layout stretches it.
batch-look-palette = A vertex color channel read as colors of a palette, magenta where a value is none. See --index.
batch-look-red = The red channel of its vertex colors alone, as grey, as a bake into it reads.
batch-look-green = The green channel alone, as grey.
batch-look-blue = The blue channel alone, as grey.
