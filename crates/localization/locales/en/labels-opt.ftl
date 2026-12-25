### The optimizer's typed values, as every surface that prints them names them:
### the viewer's Opt workspace and `review3d-cli optimize` alike (`crates/labels`).
###
### The optimizer hands these over as values (`OpKind`, `OptWarning`, `ExportNote`,
### `OptError`). A `{ $detail }` is the library's own diagnostic, kept in English as
### every error is (invariant 12); an `{ $operation }` is the operation's name as
### the stack shows it.

## Opt operations

# Each operation's name and what it does. Shown on the stack row, in the
# "Add operation" menu, and as the heading over its parameters - one message, so
# the three cannot describe it differently.
labels-opt-op-weld = Weld Vertices
    .description = Joins points that sit in the same place. Every run already joins points
        that match in every way; this operation widens what counts as a match - for
        example ignoring normals or texture layout, or allowing a small gap - which does
        change the model.
labels-opt-op-filter-triangles = Filter Triangles
    .description = Removes broken triangles (ones squashed into a line) and exact copies of
        other triangles. Copies that face the other way are kept, since they are how
        double-sided surfaces are made.
labels-opt-op-prune-components = Prune Components
    .description = Removes small loose pieces below a size you choose - stray shells and
        single faces left floating around by mistake.
labels-opt-op-reduce = Reduce
    .description = Simplifies the model in place, using the same simplifier that makes LOD
        levels. Instead of making extra copies, it replaces the model, so everything
        below it in the list works on the simplified version, and the export saves it in
        place of the original.
labels-opt-op-remesh = Remesh
    .description = Rebuilds each object's surface out of evenly sized faces, triangles or
        quads, sized to follow the shape's own curves. Unlike Reduce it does not take away what is there -
        it lays down a new surface and copies the materials, texture layout and colors
        across, which is what turns a scan or a CAD part into something a game can use.
        Open borders and sharp edges are kept where they were. Works on still objects
        only.
labels-opt-op-shrinkwrap = Shrinkwrap
    .description = Replaces each object with a single closed skin that hugs it. The shape is
        measured onto a grid and a new surface pulled back out of it, which fuses a pile of
        overlapping parts into one solid and seals holes; the Voxel method also keeps thin
        sheets such as leaves. What comes out is dense and
        irregular, so a Remesh below it is what makes it even. Materials, texture layout
        and colors are copied across. Works on still objects only.
labels-opt-op-convex-hull = Convex Hull
    .description = Replaces each object whose name matches the object names (to start
        with the usual collision mesh names, *_hull and UCX_*) with its convex hull: the
        smallest shape with no dents that holds all of it, as a physics engine wants a
        collision mesh. A hull with more vertices than the limit is built from the points
        that stick out furthest. Materials, texture layout and colors are copied across.
        Works on still objects only.
labels-opt-op-recalculate-normals = Recalculate Normals
    .description = Works out fresh shading directions from the shape itself. Edges sharper
        than the crease angle stay hard and the rest are smoothed, and the hard and soft
        edge markings saved with the model are rewritten to match. Objects with blend
        shapes are left as they are. Does not change the shape.
labels-opt-op-simplify-lod = Generate LODs
    .description = Makes a set of simpler copies of the model (levels of detail) for a game
        to show at a distance. Each level is made from the model as it stands at this
        point in the list.
labels-opt-op-unwrap = Unwrap UVs
    .description = Makes a fresh set of UVs, as an unwrap in Blender or Maya does. The
        surface is cut into islands where the seam settings say, and further wherever an
        island would stretch more than the limit; each island is flattened, then packed into
        the square without overlapping, for baking, or laid out at one texel density, for
        textures that repeat. Runs on every level when it comes after Generate LODs. Does
        not change the shape.
labels-opt-op-bake-ao = Bake AO to Vertex Colors
    .description = Works out how much light reaches each point of the model and stores it
        as a color on that point. Objects whose names end in _LOD and a number are shaded
        only by their own level, so a whole set of levels can bake in one go. Hidden
        objects are left out, so hide collision shapes first. Does not change the shape.
labels-opt-op-bake-wear = Bake Edge Wear to Vertex Colors
    .description = Works out how sharply the surface turns at each point, from the edges
        around it, and stores it as a color on that point: full where an edge turns past
        the full-wear angle, none below the start angle. Only edges that stick out count,
        unless told otherwise. Does not change the shape.
labels-opt-op-vertex-cache = Optimize Vertex Cache
    .description = Reorders the triangles so the GPU can reuse work it has just
        done. Does not change the shape; watch the ACMR and ATVR numbers on the stats
        card to see the effect.
labels-opt-op-overdraw = Optimize Overdraw
    .description = Reorders the triangles so nearer ones tend to be drawn first, and the
        GPU wastes less effort on parts that end up hidden. Does not change the
        shape.
labels-opt-op-vertex-fetch = Optimize Vertex Fetch
    .description = Reorders the points into the order they are read, and removes any point
        nothing uses. Does not change the shape.

## Warnings from a run

labels-opt-warning-deform-dropped =
    The processed mesh's skin and blend-shape data did not match up ({ $detail }), so it
    was left out of this level and its export.
labels-opt-warning-measure-failed =
    Couldn't measure part of the mesh: { $detail }. The cache, overdraw and fetch figures
    cover only the parts that measured.
labels-opt-warning-index-failed = Couldn't index the mesh for processing: { $detail }
labels-opt-warning-operation-failed = { $operation }: { $detail }
labels-opt-warning-bake-before-simplify =
    Bake AO runs before a simplifier, so the baked occlusion describes the pre-simplified
    geometry. Move the bake below the simplifier - or below Generate LODs to bake every
    level.
labels-opt-warning-wear-before-simplify =
    Bake Edge Wear runs before a simplifier, so the wear sits on edges the simplified model
    may no longer have. Move the bake below the simplifier - or below Generate LODs to bake
    every level.
labels-opt-warning-quads-lost =
    A simplifier runs after Remesh and rebuilds its faces as triangles, so the quads it
    produced are lost. Move Remesh below the simplifier to keep them.
labels-opt-warning-shrinkwrap-below-shape-change =
    Shrinkwrap runs below an operation that changes the shape, and it replaces the whole
    object - so that operation's work is thrown away. Move Shrinkwrap to the top of the
    list.
labels-opt-warning-lod-empty =
    LOD { $level } simplified away completely. Raise its target ratio, or lower its error
    limit so the simplifier stops sooner.
labels-opt-warning-authored-lods-replaced = { $objects ->
        [one] This model already has LOD levels, so Generate LODs built its levels from each chain's _LOD0 and left out the one existing lower-detail object, which the generated levels replace.
       *[other] This model already has LOD levels, so Generate LODs built its levels from each chain's _LOD0 and left out the { $objects } existing lower-detail objects, which the generated levels replace.
    }
labels-opt-warning-simplifier-stalled =
    The simplifier removed almost nothing: this mesh has an attribute seam at nearly every
    edge, which a topology-preserving collapse cannot cross. Add a Weld operation with
    'Compare normals' off, or turn on 'Collapse across seams' in the simplifier options.
labels-opt-warning-tangents-failed = Couldn't rebuild the tangents: { $detail }
labels-opt-warning-normals-kept-for-blend-shapes =
    Recalculate Normals: '{ $object }' has blend shapes, so its normals were left as they
    are. Its shapes store normal changes relative to the old normals, which new ones would
    contradict.
labels-opt-warning-normals-failed = Recalculate Normals: '{ $object }': { $detail }
labels-opt-warning-unwrap-failed = Unwrap: '{ $object }' kept its UVs: { $detail }
labels-opt-warning-unwrap-seam-attribute-missing =
    Unwrap: '{ $object }' has no attribute { $attribute }, so it was unwrapped without those seams.
labels-opt-warning-shrinkwrap-kept-deforming =
    Shrinkwrap: '{ $object }' is skinned or has blend shapes, so it was left as it is.
    Wrapping replaces the surface entirely, and no skin weight authored against the old
    vertices can follow it.
labels-opt-warning-shrinkwrap-too-few-triangles =
    Shrinkwrap: '{ $object }' has too few triangles to wrap ({ $triangles }), so it was left
    as it is.
labels-opt-warning-shrinkwrap-empty-field =
    Shrinkwrap: '{ $object }' came back empty - at resolution { $resolution } the object is
    thinner than one voxel. Raise the resolution, or add a small offset to give it some
    thickness.
labels-opt-warning-shrinkwrap-empty-voxels =
    Shrinkwrap: '{ $object }' came back empty at voxel resolution { $resolution }. Raise the
    resolution, or switch to the distance-field method.
labels-opt-warning-shrinkwrap-voxel-failed =
    Shrinkwrap: '{ $object }' could not be voxel remeshed ({ $detail }), so it was left as it
    is.
labels-opt-warning-shrinkwrap-failed = Shrinkwrap: '{ $object }' was left as it is - { $detail }
labels-opt-warning-hull-kept-deforming =
    Convex Hull: '{ $object }' is skinned or has blend shapes, so it was left as it is.
labels-opt-warning-hull-flat =
    Convex Hull: '{ $object }' is flat, so it has no hull and was left as it is.
labels-opt-warning-hull-failed = Convex Hull: '{ $object }' was left as it is - { $detail }
labels-opt-warning-hull-bad-pattern =
    Convex Hull: a pattern in its object names does not parse, so nothing was replaced.
labels-opt-warning-shrinkwrap-resolution-lowered =
    Shrinkwrap: '{ $object }' would need more memory than a wrap is worth at resolution
    { $requested }, so it ran at { $resolution } instead.
labels-opt-warning-shrinkwrap-heavy-scene =
    Shrinkwrap makes about { $millions } million triangles from these { $objects } objects.
    That takes a while and a lot of memory. Lower Detail, or set Triangles to a share or a
    count.
labels-opt-warning-remesh-kept-deforming =
    Remesh: '{ $object }' is skinned or has blend shapes, so it was left as it is.
    Remeshing rebuilds the surface from scratch, and no skin weight authored against the
    old vertices can follow it.
labels-opt-warning-remesh-too-few-triangles =
    Remesh: '{ $object }' has too few triangles to rebuild ({ $triangles }), so it was left
    as it is.
labels-opt-warning-remesh-failed = Remesh: '{ $object }' was left as it is - { $detail }
labels-opt-warning-remesh-budget-above-input =
    Remesh: '{ $object }' already has fewer faces ({ $triangles }) than the { $asked } asked
    for, and a rebuild only ever merges - it cannot add detail that is not there. It came
    back at about its current density.
labels-opt-warning-remesh-empty =
    Remesh: '{ $object }' came back empty. Ask for more faces, or check that the object is
    not a handful of disconnected slivers.
labels-opt-warning-remesh-stubborn = { $parts ->
        [one] Remesh: one part of '{ $object }' could not be simplified as far as asked without breaking the surface, so it came back denser there.
       *[other] Remesh: { $parts } parts of '{ $object }' could not be simplified as far as asked without breaking the surface, so it came back denser there.
    }
labels-opt-warning-remesh-few-quads =
    Remesh: only { $quads } of '{ $object }' came back as quads ({ $faces } faces) - the
    rebuilt surface folds too sharply at this density for the rest to pair up. Ask for more
    faces, or rebuild it as triangles.

## Notes on an export

labels-opt-note-capture-not-loaded =
    The model's own properties were not loaded, so the file holds only what the viewer shows:
    quads, smoothing, textures, animation and custom properties may be missing from it.
labels-opt-note-gltf-into-fbx =
    The FBX does not have these parts of the glTF file: { $lost }. Export as glb to keep them.
labels-opt-note-custom-attributes-left-out = { $count ->
        [one] The custom vertex attribute { $names } was not written: FBX has no place for it. Export as glb to keep it.
       *[other] The custom vertex attributes { $names } were not written: FBX has no place for them. Export as glb to keep them.
    }
labels-opt-note-fbx-into-glb =
    The glb does not have these parts of the model: { $lost }. Export as FBX to keep them.
labels-opt-note-not-written = These could not be written: { $lost }.
labels-opt-note-extensions-left-out = { $count ->
        [one] What the glTF extension { $names } adds to the file was not written.
       *[other] What the glTF extensions { $names } add to the file was not written.
    }
labels-opt-note-plain-nodes = Written as plain empties, in the same place: { $lost }.
labels-opt-note-glb-triangles =
    A glb holds only triangles, so faces with four or more sides were split into them.
labels-opt-note-glb-no-deform =
    Skinning, blend shapes and animation were not written: the glb export does not write them yet.
labels-opt-note-glb-extra-color-sets =
    Only the first vertex-colour set was written: the others have no place in glb.
labels-opt-note-glb-axes-mirrored =
    The source's axes are a mirror image of glTF's, so they were written as they are: the model
    may come out mirrored or on its side.
labels-opt-note-deform-not-written-flat =
    Skinning and blend shapes were not written: a flat hierarchy bakes the geometry into
    world space, which has no bones to bind to.
labels-opt-note-animation-not-written-flat =
    Animation was not written: a flat hierarchy has no nodes for the curves to drive.
labels-opt-note-flat-nodes-left-out = { $count ->
        [one] One node without a mesh, such as a socket, a bone or a light, was left out: a flat file holds only meshes.
       *[other] { $count } nodes without a mesh, such as sockets, bones and lights, were left out: a flat file holds only meshes.
    }
labels-opt-note-hidden-parts-shown = { $count ->
        [one] One part that is hidden in the model shows in the file.
       *[other] { $count } parts that are hidden in the model show in the file.
    }
labels-opt-note-orphaned-animation-layers = { $count ->
        [one] One animation layer belonged to no stack and was not written.
       *[other] { $count } animation layers belonged to no stack and were not written.
    }
labels-opt-note-unmapped-animated-properties = { $count ->
        [one] One animated property targets an element this export has no counterpart for and was not written.
       *[other] { $count } animated properties target elements this export has no counterpart for and were not written.
    }
labels-opt-note-selection-members-lost = { $count ->
        [one] One selection set entry lost some vertex / edge / face members: the stack rebuilt or removed them.
       *[other] { $count } selection set entries lost some vertex / edge / face members: the stack rebuilt or removed them.
    }
labels-opt-note-non-bind-poses-skipped = { $count ->
        [one] One pose that is not a bind pose was not written (only bind poses are).
       *[other] { $count } poses that are not bind poses were not written (only bind poses are).
    }
labels-opt-note-unplaced-clusters = { $count ->
        [one] One skin cluster of '{ $mesh }' binds to a node that could not be written.
       *[other] { $count } skin clusters of '{ $mesh }' bind to nodes that could not be written.
    }
labels-opt-note-nested-layered-textures = { $count ->
        [one] One layered texture whose layers could not be placed was not written.
       *[other] { $count } layered textures whose layers could not be placed were not written.
    }
labels-opt-note-parent-chain-looped = A node's parent chain looped; that branch was exported flat.
labels-opt-note-squashed = { $count ->
        [one] '{ $node }' is scaled to zero, which squashes it flat, and it was written that way.
       *[other] { $count } parts are scaled to zero, which squashes them flat, and they were written that way. The first is '{ $node }'.
    }

# What an export left behind: the items of the list in the notes above.
labels-opt-lost-textures = textures
labels-opt-lost-material-settings = advanced material settings
labels-opt-lost-custom-properties = custom properties
labels-opt-lost-file-info = file information such as the copyright
labels-opt-lost-pivots = pivots set away from the origin
labels-opt-lost-smoothing = smoothing groups and hard edges (the normals still show them)
labels-opt-lost-creases = creases
labels-opt-lost-holes = faces marked as holes
labels-opt-lost-polygon-groups = polygon groups
labels-opt-lost-hidden-edges = hidden edges
labels-opt-lost-uv-set-names = the names of the UV sets
labels-opt-lost-display-layers = display layers
labels-opt-lost-selection-sets = selection sets
labels-opt-lost-smooth-preview = the smooth mesh preview
labels-opt-lost-loose-points = loose points
labels-opt-lost-lights = lights
labels-opt-lost-cameras = cameras
labels-opt-lost-lod-groups = LOD groups
labels-opt-lost-special-objects = curves and other special objects

## Errors a user can act on

# Everything else keeps its library diagnostic verbatim; these tell the reader
# what to *do*, which a diagnostic written for a bug report does not.
labels-opt-opt-unavailable = Mesh optimization is not available in this build.
    It was built without the optimizer library, so the Opt workspace can measure a
    model but cannot change one.
labels-opt-preset-newer = This preset was saved by a newer version of the viewer.
    It is version { $found }, and this build understands up to version { $supported }.
    Open it with the version that saved it, or set the operations up again here.
labels-opt-glb-too-large = The model is too big for a glb, which can hold 4 GB at most.
    Export it as FBX, or write each level to its own file.

## A preset loaded against another model

# Per-object overrides that could not be reattached when a preset was loaded.
labels-opt-overrides-dropped = { $count ->
        [one] One per-object setting in the preset referred to an object this model doesn't have, so it was left out.
       *[other] { $count } per-object settings in the preset referred to objects this model doesn't have, so they were left out.
    }
labels-opt-overrides-by-position = { $count ->
        [one] One per-object setting came from an older preset that did not store object names, so it was matched by its place in the list - please check it landed on the object you meant.
       *[other] { $count } per-object settings came from an older preset that did not store object names, so they were matched by their place in the list - please check they landed on the objects you meant.
    }

# What loading a preset had to remove because it broke the rules the operation
# stack keeps - only a preset edited by hand can.
labels-opt-preset-lods-removed = { $count ->
        [one] The preset had a second Generate LODs operation. A stack runs only one, so it was left out.
       *[other] The preset had { $count } extra Generate LODs operations. A stack runs only one, so they were left out.
    }
labels-opt-preset-overrides-repaired = { $count ->
        [one] One per-object setting in the preset did not match the operation it named, or repeated another one, so it was left out.
       *[other] { $count } per-object settings in the preset did not match the operations they named, or repeated others, so they were left out.
    }

# Settings the preset gives that this version has no such setting for: misspelt, or
# from a newer version. The list holds the names as the file spells them.
labels-opt-preset-unknown-settings = { $count ->
        [one] This version doesn't know one setting in the preset, so it does nothing: { $settings }.
       *[other] This version doesn't know { $count } settings in the preset, so they do nothing: { $settings }.
    }
labels-opt-preset-unknown-setting = { $setting } ({ $operation })
