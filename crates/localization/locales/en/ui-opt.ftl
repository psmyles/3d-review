### The Opt workspace's chrome: the operation stack pane and the Inspector's
### retargeted parameter view.
###
### An operation's *name* and its one-line explanation live in `ui-enums.ftl`
### beside the other `optimize` values, because the stack pane, the Inspector and
### the export report all name the same operations.

## The stack pane

ui-opt-add-operation-button = + Add operation
ui-opt-empty = No operations yet.
    .description = Add one above to start optimizing.
ui-opt-enable-operation = Include this operation when processing
    .description = Turning an operation off keeps it in the list, so you can compare the
        result with and without it instead of setting it up again.
ui-opt-move-up = Move up
    .description = Operations run from top to bottom, so this one will run earlier.
ui-opt-move-down = Move down
    .description = Operations run from top to bottom, so this one will run later.
ui-opt-remove-operation = Remove this operation
ui-opt-one-lod-only = A stack can hold only one LOD operation
ui-opt-save-preset = Save preset...
    .description = Saves this list of operations, along with any per-object settings and
        the export settings, to a small file you can share or reuse. The review3d-cli
        command can run it on any number of models.
ui-opt-load-preset = Load preset...
    .description = Replaces this list with one loaded from a saved preset file.
# The tooltips of Copy review3d-cli command (common-copy-command).
ui-opt-command-ready = Copies a command that runs this list on this model without
    opening 3D Review. Paste it into a terminal, or use it in a script.
ui-opt-command-unsaved = Copies a command that runs this list on this model without
    opening 3D Review. The command reads the list from a preset file, so you choose
    where to save it first.
ui-opt-command-not-yet = Open a model and add an operation first.

## The Inspector, retargeted

ui-opt-no-settings = This operation has no settings.
ui-opt-operation-gone = This operation no longer exists.
ui-opt-object-overrides = How this object is treated differently from the rest.
ui-opt-exclude = Exclude from optimization
    .description = Leaves this object exactly as it is, at full detail, in every output
        level. It still casts shadows during an ambient-occlusion bake; it just does not
        get changed itself.

## Simplifier options

ui-opt-simplifier-options = Simplifier options
ui-opt-algorithm = Algorithm
    .description = Preserve Attributes, the default, keeps the model's shape connected,
        weighs the shading, texture layout and colors as well as the shape, and moves the
        points it keeps to where they best fit the original surface, so the shading stays
        clean. Standard only watches how far the surface moves and leaves every point it
        keeps exactly as it was, which can leave dark patches on flat faces. Sloppy does
        not care about keeping the shape connected: it is much faster and nearly always
        reaches the target, but it can close up holes.
ui-opt-target-mode = Target
    .description = How the target is given - as a share of what each object has, or as a
        number of triangles for the objects together, shared out so each keeps the same
        share of what it had. An object with its own setting for this operation keeps
        exactly its own count.
ui-opt-triangles = Triangles
    .description = What share of the triangles to keep.
ui-opt-quality-limits = Quality limits
ui-opt-limit-volume = Limit volume change
    .description = Stop simplifying any object before its volume changes by more than a
        set share of what it had in the model as it came. A level then keeps more
        triangles than its target, and its Target figure says the volume limit held it.
        Read only for an object that encloses a volume.
ui-opt-max-volume-change = Volume change (%)
    .description = The most an object's volume may change, as a percentage of what it had.
ui-opt-limit-distance = Limit distance
    .description = Stop simplifying any object before its surface moves farther than a set
        share of its size from the model as it came. A level then keeps more triangles
        than its target, and its Target figure says the distance limit held it.
ui-opt-max-distance = Distance (%)
    .description = The farthest the surface may move anywhere, as a percentage of the
        object's size (the longest side of its bounding box).
ui-opt-triangle-count = Triangle count
    .description = How many triangles to keep, for every object together. It is a ceiling:
        the error limit can stop the simplifier short of it, and no object gains
        triangles it did not have.
ui-opt-error-limit = Error limit
    .description = How far the surface is allowed to move. If reaching the triangle target
        would mean going past this, the simplifier stops early instead.
ui-opt-lock-border = Lock border
    .description = Never moves points that sit on an open edge of the model.
ui-opt-absolute-error = Absolute error
    .description = Reads the error limit as a real distance in the scene, instead of as a
        fraction of the model's size.
ui-opt-prune-while-simplifying = Prune while simplifying
    .description = Lets the simplifier throw away small loose pieces as it works.
ui-opt-regularize = Regularize
    .description = Tries to keep the triangles evenly sized and nicely shaped, even if that
        means the surface drifts a little more.
ui-opt-regularize-light = Regularize (light)
    .description = A gentler version of the same idea.
ui-opt-collapse-across-seams = Collapse across seams
    .description = Lets the simplifier work across texture seams and hard edges. If a
        simplify seems stuck and barely removes anything, this is usually what frees it.
ui-opt-preserve-folds = Preserve folds
    .description = Keeps the edge where two surfaces meet back to back, such as the rim of a
        double-sided leaf or cloth, from wearing away as the model gets simpler. Slightly
        slower.
ui-opt-clamp-attribute-error = Clamp attribute error
    .description = Stops the shading, texture layout and colors from counting for more than
        the shape itself when the simplifier chooses what to remove, so a busy texture area
        does not keep all the detail to itself.
ui-opt-attribute-weights = Attribute weights
    .description = How hard each kind of data pushes back against being changed. A higher
        number protects it more, at the cost of a less accurate shape. At zero it no longer
        decides what is removed, but it still follows the points that move.
ui-opt-normals = Normals
ui-opt-uvs = UVs
ui-opt-colors = Colors

## LOD chain

ui-opt-levels = Levels
ui-opt-add-level = Add a level
ui-opt-lod-level = LOD { $level }

## Weld and prune

ui-opt-tolerance = Tolerance
    .description = How close two points need to be before they are joined into one. Zero
        joins only points that match exactly.
ui-opt-compare-normals = Compare normals
ui-opt-compare-uvs = Compare UVs
ui-opt-compare-colors = Compare colors
ui-opt-size-threshold = Size threshold
    .description = Loose pieces smaller than this are removed: stray shells, and single
        faces left floating on their own.
ui-opt-cache-tolerance = Cache tolerance
    .description = How much of the vertex-cache benefit the overdraw reorder is allowed to
        give up.

## AO bake

ui-opt-ao-quality = Quality
    .description = How many rays are cast from each point. More rays take longer but give a
        smoother result.
ui-opt-ao-max-distance = Max distance
    .description = How far away a surface can be and still cast a shadow, in meters. Zero
        means there is no limit.
ui-opt-ao-intensity = Intensity
    .description = How dark the shadows get. This works the same way as the viewport's own
        ambient-occlusion panel.
ui-opt-ao-write-to = Write to
    .description = Which part of each point's color the baked shadow goes in. The alpha
        channel is always stored as-is; the color channels can be stored in sRGB.

## Remesh

ui-opt-remesh-topology = Made of
    .description = What the rebuilt surface is made of. Quads are what a modelling package
        expects to be handed - they subdivide, they carry edge loops, and they are what a
        rig deforms well. Where the surface folds too sharply for a flat quad to describe
        it, that part stays as triangles.
ui-opt-remesh-density = Density
    .description = How the target number of faces for each object is worked out - as a
        share of what it has now, or as one budget shared out across the objects by size.
ui-opt-remesh-ratio = Amount
    .description = The share of each object's current triangle count to aim for. 100% keeps
        about the same level of detail; lower numbers rebuild it coarser.
ui-opt-remesh-faces = Faces
    .description = How many faces to produce in total, shared out between the objects by
        surface area. The result lands near this number rather than exactly on it.
ui-opt-remesh-sharp-edges = Keep sharp edges
    .description = Lay the new edges along the model's own creases instead of running the
        pattern straight over them. Worth turning on for hard-surface and CAD parts; on
        organic shapes it only breaks the flow up.
ui-opt-remesh-crease-angle = Sharp above
    .description = How sharp a fold has to be, in degrees, before it counts as a crease.
ui-opt-remesh-align-boundaries = Follow open borders
    .description = Hold the new edges against any open border, so it comes back as one
        clean edge loop rather than a ragged fringe.
ui-opt-remesh-smoothing = Smoothing
    .description = How many rounds of evening-out to run over the rebuilt surface. A little
        makes the faces more uniform; a lot rounds off detail.
ui-opt-remesh-adaptive = Vary face size
    .description = How much smaller the faces get where the shape is detailed, and larger
        where it is flat. At 0 every face is the same size. Raising it does not add faces,
        it moves them: the flat parts give up what the curved parts take. 0.5 spends the
        same error everywhere; 1 gives every face the same turn, which is stronger and is
        what a hand retopology looks like.

## Shrinkwrap

ui-opt-normal-source = Normals
    .description = Where the new surface's shading comes from. From the original reads it
        off the model it was built from, which keeps the artist's smooth and hard edges.
        Worked out fresh builds it from the new surface itself, which avoids odd shading
        where overlapping parts were fused, at the cost of the original's smoothing.
ui-opt-normal-crease-angle = Crease angle
    .description = Where two faces meet at a sharper angle than this, in degrees, the edge
        stays hard; gentler edges are smoothed. 180 smooths everything.
ui-opt-normal-smoothing = Smoothing
    .description = Relaxes the result over neighbouring faces. Zero leaves it as worked out;
        a little hides the small steps on a surface built from a grid.
ui-opt-shrinkwrap-method = Method
    .description = How the skin is made. Distance field measures how far every point is
        from the surface and which side it is on; it seals holes and ignores parts turned
        inside out, but loses anything thinner than one grid step. Voxel keeps thin sheets
        such as leaves, cloth and wings at any detail, snaps to sharp features and is much
        faster, but a hole wider than a grid step lets the outside in.
ui-opt-shrinkwrap-voxel-resolution = Detail
    .description = How many grid steps across the object's longest side, from 4 to 256.
        Higher keeps more of the shape; the triangle target below decides how many
        triangles are kept.
ui-opt-shrinkwrap-fit-surface = Fit to surface
    .description = Moves the new points onto the original's surface, so edges and corners
        stay crisp. Untick for a more regular grid of triangles.
ui-opt-shrinkwrap-two-sided = Two-sided skin
    .description = Wraps every surface in a thin skin of its own instead of filling the
        object solid. Keeps inner surfaces, but doubles the triangles and can make the
        skin pass through itself.
ui-opt-shrinkwrap-target = Triangles
    .description = How far to simplify the new skin before the materials, texture layout
        and colors are copied back. Simplifying first works much better than a Reduce
        below, which the copied texture seams would hold back.
ui-opt-shrinkwrap-target-ratio = Share
    .description = Triangles to keep, as a share of the object's own before the wrap. 1.0
        keeps as many as it had.
ui-opt-shrinkwrap-target-triangles = Count
    .description = Triangles to keep, for each object.
ui-opt-shrinkwrap-even-triangles = Even triangles
    .description = Simplifies toward evenly sized, well-shaped triangles, at a small cost
        to how closely the shape is kept.
ui-opt-shrinkwrap-resolution = Detail
    .description = How many grid steps across the object's longest side. Higher keeps more
        of the shape and takes longer; lower rounds it off and bridges wider gaps.
ui-opt-shrinkwrap-offset = Offset
    .description = How far to push the skin out from the object, in meters. A small push
        closes gaps a tight wrap leaves open; a negative one pulls the skin inside, for a
        collision shape.
ui-opt-shrinkwrap-largest-shell = Keep largest piece only
    .description = Throw away every closed piece but the biggest. Wrapping a messy object
        leaves small blobs around stray specks of geometry, and none of them is wanted.

## Export

ui-opt-export-settings = Export settings
    .description = Where and how the processed model is saved.
ui-opt-export-button = Export...
ui-opt-export-packaging = Packaging
ui-opt-export-hierarchy = Hierarchy
ui-opt-export-format = Format
ui-opt-export-file-type = File type
ui-opt-normal-weighting = Weighting
ui-opt-normal-weighting-description = How much each face around a point counts toward its normal. Face area keeps large flat faces flat right up to their edges and lets narrow fillets and chamfers bend instead, which hard-surface parts need at low triangle counts. Corner angle ignores how finely a face is cut.
ui-opt-bake-source = Bake from
ui-opt-bake-source-description = This level measures the mesh as it stands here, each LOD level its own. Original model measures the model as it came in, before any operation, and gives each level's points the value of the nearest point on the same object there: every level then shades alike and keeps detail the simpler meshes have lost.
ui-opt-hull-objects = Object names
ui-opt-hull-objects-description = Name patterns of the objects replaced by their hull, separated by commas: * matches any run of characters and ? any one. * takes every object.
ui-opt-hull-max-vertices = Most vertices
ui-opt-hull-max-vertices-description = The most vertices a hull keeps. One with more is built from the points that stick out furthest.
ui-opt-wear-angle-start = Start angle
ui-opt-wear-angle-start-description = An edge whose faces turn less than this, in degrees, wears nothing.
ui-opt-wear-angle-full = Full angle
ui-opt-wear-angle-full-description = An edge whose faces turn this much or more, in degrees, wears fully.
ui-opt-wear-falloff = Falloff
ui-opt-wear-falloff-description = The bend of the ramp between the two angles: 1 is straight, more keeps the wear to the sharpest edges, less brings it on early.
ui-opt-wear-concave = Concave edges too
ui-opt-wear-concave-description = Count edges that turn inward as well as those that stick out. Crevices are usually what AO darkens instead.
ui-opt-unwrap-uv-map = UV index to write
ui-opt-unwrap-uv-map-description = The UV map the unwrap writes: one of the model's own, replaced, or a new one added after its last.
ui-opt-unwrap-uv-set = { $index }: { $name }
ui-opt-unwrap-new-uv-set = { $index }: new set
ui-opt-unwrap-existing = Use existing UVs from
ui-opt-unwrap-existing-description = Which of the model's own UV maps to learn from, where they mean something: their seams can guide the new ones or cut outright, and tiled islands can be turned to lie as they did. None for a model whose UVs are missing or no use.
ui-opt-unwrap-existing-none = None
ui-opt-unwrap-section-seams = Seams
ui-opt-unwrap-section-unfold = Unfold
ui-opt-unwrap-section-layout = Layout
ui-opt-unwrap-existing-seams = Existing seams
ui-opt-unwrap-existing-seams-description = What the existing UVs' seams do. Prefer places the seams the unwrap needs along them where it can, and cuts nowhere else for them. Cut cuts wherever the existing UVs are cut, so their islands stay apart. Ignore places seams as if the model had no UVs.
ui-opt-unwrap-sharp-edges = Cut sharp edges
ui-opt-unwrap-sharp-edges-description = Cut along every edge sharper than the angle below, as a hard-surface model wants.
ui-opt-unwrap-sharp-angle = Sharp angle
ui-opt-unwrap-sharp-angle-description = In degrees: an edge whose two faces meet sharper than this is cut.
ui-opt-unwrap-attribute = Cut along attribute
ui-opt-unwrap-attribute-description = Also cut wherever this changes between two faces: a custom attribute such as a CAD face id, or the U of a UV set that carries one.
ui-opt-unwrap-max-stretch = Max stretch
ui-opt-unwrap-max-stretch-description = How far an island may stretch the texture, on average, before the unwrap adds seams to it; a single triangle may go five times as far past 1. Seams are added where they show least - along creases, in hollows, along the existing seams - and an island is split only when seams cannot bring it within this. Lower gives less stretch and more seams, higher gives fewer, larger islands.
ui-opt-unwrap-method = Method
ui-opt-unwrap-method-description = Minimum stretch keeps the texel density even across curved islands, giving up a little angle. Conformal keeps angles exactly and lets the density drift.
ui-opt-unwrap-layout = Layout
ui-opt-unwrap-layout-description = Pack into 0-1 places every island in the square without overlapping, for baking and painting. Tile at texel density keeps every island at one density, turned to lie as the existing UVs did, for textures that repeat; islands may overlap.
ui-opt-unwrap-texture-size = Texture size
ui-opt-unwrap-texture-size-description = The texture the UVs are made for, in texels a side. The padding is counted in its texels.
ui-opt-unwrap-padding = Padding
ui-opt-unwrap-padding-description = Texels left between islands, so filtering never reads one island's colour into another.
ui-opt-unwrap-rotate = Rotate islands
ui-opt-unwrap-rotate-description = Let the packing turn islands, a quarter turn at a time and each along its longest side, to fit them tighter.
ui-opt-unwrap-density = Texel density
ui-opt-unwrap-density-description = UV units per metre: at 1, a texture tiles once per metre of surface.
ui-opt-unwrap-align = Match existing orientation
ui-opt-unwrap-align-description = Turn each island, or mirror it, to lie as the existing UVs did, centred where they were. Off, the islands are packed apart.
ui-opt-unwrap-keep-better = Keep existing where better
ui-opt-unwrap-keep-better-description = Per island, keep the existing UVs, scaled to the density, wherever they stretch less than the fresh unwrap.
ui-opt-export-tangents = Tangents
ui-opt-export-tangents-description = What the glb carries as tangents: the source's own, where it had them; MikkTSpace tangents worked out from the written mesh and its first UV set, which is what a glTF reader would compute and what a normal map baked in MikkTSpace expects; or none.
ui-opt-export-keep-custom = Keep custom attributes
ui-opt-export-keep-custom-description = Write the source's custom vertex attributes (glTF names starting with _), such as a CAD face id, each in its own type. Turn it off for the files a game loads, which have no use for them.
ui-opt-packaging-single-explained = One file, with each mesh repeated as MeshName_LOD0 ... _LOD{ $last }
ui-opt-packaging-single-one-level = One file, with each mesh under its source name
ui-opt-hierarchy-rebuild-explained = The original tree of parts is rebuilt, with each part placed back where it belongs.
ui-opt-hierarchy-flat-explained = Each mesh becomes a top-level part, positioned in world space.
ui-opt-export-nothing = Nothing processed yet
    .description = Add an operation first. Right now there is no processed model to save.
ui-opt-export-waiting = Waiting for the current run to finish

## Fallbacks

ui-opt-unnamed-node = Node { $index }
ui-opt-packaging-file-per-lod-explained = { $count } files, one per level (..._LOD0.fbx, ...)

## The overlay comparison's legend

ui-opt-legend-solid = { $side } - shaded
ui-opt-legend-ghost = { $side } - { $style }
ui-opt-ao-srgb = sRGB encode
    .description = Stores the baked shadow in the color channels the way a picture would
        be stored. The alpha channel is always stored as-is, because that is how a game
        engine expects to read a mask.

## Longer explanations, shown above a group of parameters

ui-opt-weld-explained = Two points only join if they sit in exactly the same place; the
    tolerance applies to the other things being compared. Untick one of them to join
    across that kind of seam. For example, unticking normals joins the hard edges of a
    flat-shaded model, and those edges will then look smooth.
ui-opt-prune-explained = A fraction of the model's overall size. Loose pieces smaller than
    this are removed.
ui-opt-overdraw-explained = How much vertex-cache benefit may be traded away to reduce
    overdraw. 1.05 allows a 5% loss; 1.0 allows none.
ui-opt-remesh-explained = The surface is rebuilt from scratch, so the materials, texture
    layout and colors are read back off the original and copied across. Anything tied to
    the old points is not: bones, shape keys and per-point creases. Objects that bend are
    skipped and left as they are.
ui-opt-shrinkwrap-explained = The new skin is a fresh surface, so the materials, texture
    layout and colors are read back off the original and copied across. Anything tied to
    the old points is not: bones, shape keys and per-point creases. Objects that bend are
    skipped and left as they are.
ui-opt-recalculate-normals-explained = Objects that bend with bones are recalculated too.
    Objects with blend shapes are skipped, because their shapes store shading changes
    relative to the old normals.
ui-opt-bake-ao-explained = Objects whose names end in _LOD and a number are shaded only by
    objects in their own level (plus objects with no such ending), so you can bake a whole
    set of levels in one go. Hidden objects neither cast shadows nor receive them, so hide
    things like collision shapes in the Outliner first. Max distance is how far away a
    surface can be and still cast a shadow, in meters; 0 means no limit. Intensity above 1
    makes the shadows darker. The alpha channel is always stored as-is. To see the result,
    switch to the Vertex Colors material. If a Preserve Attributes simplify runs after
    this bake, raise its Colors weight above zero so it keeps the detail of the baked
    shadows; at zero it only carries them along.
ui-opt-attribute-weights-explained = A higher weight protects that kind of data more, at
    the cost of a less accurate shape. At zero it no longer decides what is removed, but
    it is still moved along with the points, so textures and colors stay in place.
ui-opt-reduce-explained = Triangles is a share of this object's count at this point in the
    list. The simplifier stops early rather than go past the error limit. Unlike Generate
    LODs, this changes the model itself: every operation below it works on the reduced
    model, and an export with no LOD chain saves it in place of the original.
ui-opt-lod-explained = Triangles is a share of this object's count at this point in the
    list. Every level is made from that same model, not from the level above it, so one
    level's mistakes never pile up into the next. The simplifier stops early rather than
    go past the error limit.
ui-opt-export-explained = Where and how the processed model is saved, along with its
    levels if the list makes any. Everything the operations did not touch is saved just
    as it was in the original: faces, materials and textures, skins, blend shapes,
    animation curves and properties. Material changes made in the viewer are only a
    preview and are not saved.

ui-opt-remove-level = Remove this level
ui-opt-select-something = Pick an operation in the list to change its settings, or pick a
    part in the Outliner to give it settings of its own.
