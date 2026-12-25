# Exporting

Nothing is saved until you ask. Exporting writes the processed model, and its
chain of levels if there is one, to a new FBX or glb file. The name it suggests
is the model's own with `_opt` added, so the original stays as it is.

You can also export over the file you have open. The viewer asks first, because
the original is then gone from the disk. It goes on showing the original, so you
can carry on from it and export again. It shows the new file once you open it,
or once your modelling program writes that file again.

## Settings

**File type** - FBX, or glb (binary glTF, the format Godot, Bevy and the web
read directly).

**Packaging** - one file holding every level as parts named `MeshName_LOD0`
through `MeshName_LODn` (the naming most game engines recognise on their
own), or a separate file for each level.

**Hierarchy** - rebuild the original tree of parts, so the exported file
behaves just like the original, or write every part flat at the top level,
placed where it sits in the world. A flat file holds only the meshes: sockets,
bones, lights and cameras stay behind, and so do rigs and animation.

**Format** - for FBX, binary or text (ASCII).

**Tangents** - for glb: the source's own, MikkTSpace tangents worked out from the
written mesh, or none (see [Normals and tangents](normals.md#tangents-in-a-glb)).

**Custom attributes** - for glb, whether to write the model's custom vertex
attributes: the extra data a glTF file can carry per vertex under a name
starting with an underscore, such as a CAD face id. Turn it off for the files a
game loads.

FBX files are written as FBX version 7.7, in the same unit the original file
used. glb files are in metres with +Y up, as glTF always is; a model from FBX is
turned into those axes. A glb can hold 4 GB at most, and a bigger model is not
written: export it as FBX, or write each level to its own file.

## What the export keeps

For an FBX, from an FBX model, everything the operations did not change:

- **Shape** - four-sided and many-sided faces survive wherever no operation
  rebuilt the surface. A simplified level is written as triangles. The surface
  stays in one piece across hard edges and UV seams, ready to be worked on.
- **Materials** - just as they were, with their texture paths, embedded images
  and layered textures.
- **Structure** - pivots, rotation orders, custom properties, lights, cameras,
  empties and LOD groups.
- **Rigging** - skeletons, bind poses, blend shapes and the original animation
  curves.
- **Extra data** - color sets, smoothing, creases, holes, polygon groups,
  display layers, selection sets, and the scene's own settings.

For an FBX, from a glTF model:

- **Shape** - triangles, as glTF has them. A glTF cuts the surface at every hard
  edge and UV seam; the FBX joins it again, and the edges stay hard.
- **Structure** - every node with its name and its own transform: groups,
  sockets and bones as well as meshes. A light or a camera becomes an empty in
  the same place.
- **Custom properties** - the ones on nodes, meshes and materials, as user
  properties. One called the same as a property of FBX's own, such as
  `Visibility`, gets `_custom` after its name.
- **Materials** - their colours, roughness and metalness, on a Phong material.
- **Vertex data** - every UV set, the vertex colour, and tangents where the file
  had them. Custom vertex attributes, such as a CAD face id, stay behind: FBX has
  no place for them.

For a glb, from a glTF model:

- **Structure** - every node with its transform and its extras (the custom
  properties a glTF file carries), each mesh's name and extras.
- **Materials** - exactly as the file had them, with their textures.
- **Vertex data** - every UV set, the vertex colour in the precision it came in,
  tangents where the file had them, and the custom attributes in their own types.
  A vertex the operations left alone is written exactly as the file stored it,
  so a model put through a stack that changes nothing comes out the same.

For a glb, from an FBX model:

- **Structure** - every node with its name and its transform. A light or a camera
  becomes an empty in the same place.
- **Materials** - their colour, metalness, roughness and glow. Their textures
  stay behind.
- **Vertex data** - the normals, every UV set, the first vertex colour, and
  tangents where the file had them. Faces with four or more sides are split into
  triangles.

Custom properties, pivots, smoothing, creases, polygon groups, display layers and
selection sets have no place in that glb.

A glb does not carry skins, blend shapes or animation yet.

When the file is written, the export tells you what it had to leave behind. It
only mentions things your model really had.

## Presets

A list of operations, with its per-object overrides and export settings, can
be saved as a small preset file and loaded again later. That is what lets a
team share one setup and reuse it across many models of the same kind. To run a
preset on a whole folder without opening each model, see
[The command line tool](../command-line.md). A few
[presets for common jobs](../command-line.md#the-presets-that-come-with-it) come with
3D Review.

A preset can name a setting your version doesn't have, because a newer version
saved it or someone misspelt it in a text editor. The rest of the preset loads as
usual, and a message names the settings that were left out. The same goes for a
whole operation your version doesn't have, such as the Shrinkwrap of earlier
versions: the list opens without it. The command line tool refuses such a preset
instead, because nobody is there to look at what it makes without the operation.
