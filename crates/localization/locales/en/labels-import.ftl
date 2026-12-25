### What opening a file has to say, as every surface that prints it words it: the
### viewer's notices, `review3d-cli` and the render engine alike (`crates/labels`).
###
### The importer hands these over as values (`ImportError`, `ImportWarning`). A
### `{ $reason }` is the parser's own diagnostic, kept in English as every error is
### (invariant 12).

## Why a file did not open

labels-import-error-unsupported-extension = 3D Review opens .fbx, .gltf and .glb files, not .{ $extension } files.
labels-import-error-no-extension = 3D Review opens .fbx, .gltf and .glb files, and this one has no extension to go by.
labels-import-error-lfs-pointer = It is a Git LFS pointer, not the model itself. Run git lfs pull to get the model.
labels-import-error-gltf-compressed = Its meshes are compressed ({ $extension }), which 3D Review can't read. Export it again without mesh compression.
labels-import-error-gltf-extension = It can only be read with the glTF extension { $extension }, which 3D Review doesn't have.
# `$reason` is the system's own, such as "No such file or directory (os error 2)".
labels-import-error-gltf-separate-file = Part of it is in a second file, { $file }, which couldn't be read: { $reason }. The two belong in the same place.
labels-import-error-empty = There is nothing in it: no mesh, no bones and no objects.

## What a file loaded without

# Values in the file that are not numbers, or are infinitely large. Exporters write
# them when a calculation of theirs goes wrong.
labels-import-warning-invalid-positions = { $vertices ->
        [one] One vertex has a position that is not a number, so the faces that use it can't be drawn.
       *[other] { $vertices } vertices have a position that is not a number, so the faces that use them can't be drawn.
    }
labels-import-warning-clip-keys = { $keys ->
        [one] One key of the animation '{ $clip }' is not a number and was left out.
       *[other] { $keys } keys of the animation '{ $clip }' are not numbers and were left out.
    }
labels-import-warning-clip-range = The animation '{ $clip }' has no usable start and end, so it plays from its first key to its last.
labels-import-warning-blend-shape = The blend shape '{ $shape }' moves points to places that are not numbers, so it was left out.
labels-import-warning-blend-weight = The blend shape '{ $channel }' has a starting weight that is not a number, so it starts at 0.
labels-import-warning-in-betweens = { $targets ->
        [one] One in-between of the blend shape '{ $channel }' has a weight that is not a number and was left out.
       *[other] { $targets } in-betweens of the blend shape '{ $channel }' have a weight that is not a number and were left out.
    }
labels-import-warning-bind-matrix = The bone '{ $bone }' has a bind pose that is not a number, so it doesn't move the mesh.
labels-import-warning-mesh-layers = { $layers ->
        [one] One extra mesh layer, such as a second set of vertex colors, could not be read. An export won't have it.
       *[other] { $layers } extra mesh layers, such as a second set of vertex colors, could not be read. An export won't have them.
    }
labels-import-warning-source-properties = The model's source properties couldn't be read, so not everything about it carries over: { $reason }

# Parts of a glTF file with something wrong with them.
labels-import-warning-gltf-primitive = Part of the mesh '{ $mesh }' could not be read and was left out: { $reason }
labels-import-warning-gltf-not-triangles = The mesh '{ $mesh }' has points or lines in it. They are not a surface, so they were left out.
labels-import-warning-gltf-triangles = { $triangles ->
        [one] One triangle of the mesh '{ $mesh }' uses a point the mesh doesn't have and was left out.
       *[other] { $triangles } triangles of the mesh '{ $mesh }' use points the mesh doesn't have and were left out.
    }
labels-import-warning-gltf-attribute = The custom attribute '{ $attribute }' is stored in more than one way in this file, so only the parts that store it the first way keep it.
labels-import-warning-gltf-shared-node = The object '{ $node }' is listed under two parents, so it was read once, under the first.
labels-import-warning-gltf-other-scenes = { $nodes ->
        [one] One object outside the file's main scene was left out.
       *[other] { $nodes } objects outside the file's main scene were left out.
    }
labels-import-warning-gltf-image = Image { $image } in the file could not be read.

# Parts 3D Review does not read from a glTF file yet, though nothing is wrong with
# them. The first names several at once, each of the parts below.
labels-import-warning-gltf-parts = 3D Review doesn't read everything in a glTF file yet. Left out here: { $parts }.
labels-import-part-animations = { $count ->
        [one] one animation
       *[other] { $count } animations
    }
labels-import-part-skins = skin weights
labels-import-part-morph-targets = blend shapes
labels-import-part-color-sets = extra sets of vertex colors
labels-import-part-instances = instanced copies
labels-import-warning-gltf-textures = { $images ->
        [one] This file's texture is not shown: 3D Review doesn't read textures from a glTF file yet. An export to glTF keeps it.
       *[other] This file's { $images } textures are not shown: 3D Review doesn't read textures from a glTF file yet. An export to glTF keeps them.
    }
