### What the render engine says of the models `review3d-cli render` draws, and writes on
### the sheets. `review3d-cli` prints it under each model's name.
###
### As in `cli.ftl`, option names and file extensions are the command line's own syntax
### and stay as they are in every language, and a message that reports a problem keeps
### the same wording from one release to the next.

# Said to someone who starts the program itself.
snapshot-by-hand = This is the part of review3d-cli that draws, and does nothing by itself. See: review3d-cli render --help

## The graphics device

snapshot-no-gpu = There is no graphics device to draw with ({ $reason }). On Linux, Mesa's lavapipe is one that needs no graphics card.
snapshot-gpu-failed = The graphics device stopped drawing: { $reason }
# { $reason } says what of it did not fit, and how big that is.
snapshot-model-too-big = This model is too big to draw: { $reason }
snapshot-no-frame = The graphics device has no picture to draw on.

## A model

# `$number` counts from 0: it is how other options name this one.
snapshot-subject = [{ $number }] { $subject }: { $triangles ->
        [one] 1 triangle
       *[other] { $triangles } triangles
    }, { $vertices ->
        [one] 1 GPU vertex
       *[other] { $vertices } GPU vertices
    }.
snapshot-no-such-level = There is no LOD{ $level } in it.
snapshot-nothing-made = The preset leaves nothing of it to draw.
snapshot-colliders = { $count ->
        [one] One collision part is drawn as its edges
       *[other] { $count } collision parts are drawn as their edges
    }: { $names }. To draw it like the rest, use --colliders none.
snapshot-textures-missing = { $count ->
        [one] A texture wasn't found
       *[other] { $count } textures weren't found
    }: { $names }.
snapshot-texture-unreadable = Couldn't read the texture { $file }: { $reason }

## Its pose

snapshot-attach-failed = Couldn't open { $file } to attach it: { $problem }
snapshot-attached = Attached { $file }: { $clips ->
        [one] 1 clip
       *[other] { $clips } clips
    }, for { $animated } of its { $bones } bones.
snapshot-attach-mismatch = { $file } does not fully match { $model }. The viewer's File > Add Animations shows what differs.
snapshot-no-such-clip = There is no clip { $clip }. { $count ->
        [0] It has none.
        [one] It has one, which is clip 0.
       *[other] It has { $count }, counted from 0.
    }
snapshot-no-such-part = Nothing in it is called { $name }.
snapshot-posed = Posed on clip { $clip }, { $name }, at frame { $frame } of { $last }.
snapshot-curves = { $shown } of { $count ->
        [one] 1 animation curve
       *[other] { $count } animation curves
    } shown.

## What the views are framed on

snapshot-no-such-subject = There is no model { $number } to frame on. { $count ->
        [one] There is one, which is number 0.
       *[other] There are { $count }, counted from 0.
    }
snapshot-nothing-to-frame = There is nothing in it to draw.

## The pictures

snapshot-folder-failed = Couldn't make the folder { $folder }: { $reason }
snapshot-picture-failed = Couldn't write { $file }: { $reason }
# Beside a model's name on a sheet: its size.
snapshot-size = { $x } x { $y } x { $z } m
# Beside a model's name on the sheet of --compare.
snapshot-compared-label = { $subject }  { $mean } degrees apart  outline { $silhouette }% apart

## Measuring one against another (--compare, --inspect)

snapshot-no-first-subject = There is nothing to measure against: the first model did not load.
snapshot-only-one-subject = There is nothing to measure against: only one model was drawn.
# `$number` is the subject's, as in `snapshot-subject`.
snapshot-compare-figures = [{ $number }] against { $reference }: normals { $mean } degrees apart (half within { $median }, nine tenths within { $p90 }, { $past }% past 20), outlines { $silhouette }% apart.
snapshot-nothing-in-common = { $subject } covers nothing the first one does.
snapshot-nothing-shown = { $subject } has no vertices to measure.
snapshot-inspect-shared = [{ $number }] against { $reference }: { $shared }% of corners are on one of its positions.
snapshot-inspect-kept-normal = Their normals against the ones there, in degrees: { $spread }
snapshot-inspect-moved-distance = The other corners' distance to its nearest vertex, as a share of its size: { $spread }
snapshot-inspect-moved-normal = Their normals against that vertex's, in degrees: { $spread }
snapshot-inspect-own-faces = Every normal against the one its own faces give, in degrees: { $spread }
snapshot-spread = mean { $mean }, half within { $median }, nine tenths within { $p90 }, at most { $max }.
