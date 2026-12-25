# Operations

An operation is one step that changes the model. You build a list of them, and
they run from top to bottom. You can drag them into a different order, and you
can switch one off without removing it, which is handy for comparing the result
with and without it. Click one to change its settings in the Inspector; **Reset
all** below them puts every setting back to its starting value.

- **Weld Vertices** - joins points that sit in the same place. Every run
  already joins points that match in every way; this operation goes further, by
  ignoring the shading direction, the texture layout or the colors when
  comparing, or by letting them differ a little. Points any distance apart are
  never joined. This one _does_ change the model.
- **Filter Triangles** - removes broken triangles (ones squashed into a line)
  and exact copies of other triangles. Copies that face the other way are kept,
  because that is how double-sided surfaces are made.
- **Prune Components** - removes small loose pieces below a size you choose:
  stray shells, and single faces left floating around by mistake.
- **Shrinkwrap** - [replaces](shrinkwrap.md) each object with a single closed
  skin that hugs it, fusing a pile of overlapping parts into one solid and
  sealing holes. Usually first in the list, with a Remesh below it to make the
  skin it produces even. Still objects only.
- **Convex Hull** - [replaces](hull.md) the objects whose names say they are
  collision meshes (`*_hull` and `UCX_*` to start with) with their convex hull,
  within a vertex limit, as a physics engine wants one. Still objects only.
- **Reduce** - [simplifies](simplify.md) the model **in place**. Every
  operation below it works on the simplified model, LOD levels start from it,
  and the export saves it in place of the original.
- **Remesh** - [rebuilds](remesh.md) each object's surface out of evenly sized
  triangles, sized by how much the surface turns - small over a rounded edge,
  large over a flat panel. Unlike Reduce it keeps nothing of the original
  layout: it lays down a surface of its own and copies the materials, texture
  layout and colors across, keeping open borders and sharp edges where they
  were. Still objects only.
- **Recalculate Normals** - [works out fresh shading directions](normals.md)
  from the shape, keeping edges sharper than a crease angle hard and smoothing
  the rest. Does not change the shape. Objects with blend shapes are skipped.
- **Generate LODs** - makes a chain of simpler copies of the model (levels of
  detail) for a game to show at a distance. Operations above it run once on the
  base model; operations below it run on every level. You can only have one in
  the list. The starting chain is three levels at 50%, 25% and 12.5%, each
  with an error limit of 0.01. Each level's target can be a share or a number
  of triangles ([Target](simplify.md#target)). A level you add halves the one
  above it and keeps its limit.

  If the model already has levels - parts named `Wall_LOD0`, `Wall_LOD1` and
  so on, or a group with that name around them - the new chain is made from
  `_LOD0` alone (or the most detailed level there is), and the existing
  lower levels are left out: the new ones replace them, under the same names.
  Parts without a level in their name are simplified as usual.
- **Unwrap UVs** - [makes fresh UVs](unwrap.md), as an unwrap in Blender or
  Maya does: cuts the surface into islands (where you say, and further wherever
  an island would stretch), flattens each, and packs them into the square for
  baking or lays them out at one texel density for repeating textures. Below
  Generate LODs, every level gets its own. Does not change the shape.
- **Bake AO to Vertex Colors** - works out [soft shadows](ao.md) for each point
  and stores them as colors on the points. Does not change the shape.
- **Bake Edge Wear to Vertex Colors** - works out [how sharply the surface turns](wear.md)
  at each point and stores it as a color, for a shader to wear paint off the
  edges. Does not change the shape.
- **Optimize Vertex Cache** - reorders the triangles so the GPU can
  reuse work it has just done. Watch the ACMR and ATVR numbers.
- **Optimize Overdraw** - reorders the triangles so nearer ones tend to be
  drawn first, and the GPU wastes less effort on parts that end up
  hidden.
- **Optimize Vertex Fetch** - reorders the points into the order they are read,
  and removes any point nothing uses.

## The three reorder operations

Optimize Vertex Cache, Optimize Overdraw and Optimize Vertex Fetch change
nothing you can see. What they change shows up on the second stats card: ACMR
and ATVR for how well the GPU reuses its work, Overdraw for wasted
painting, and Overfetch for how tidily the model's data is read. Reading those
numbers is the only way to judge them, which is why the card is there before
you add anything.

A reorder that did not move any of those numbers is one you can remove.

## What survives an operation

Everything an operation does not change is carried through: the original
faces and edges with their smoothing, crease, hole, group and visibility
settings, extra color sets, vertex creases, bone weights, and blend shape data.

Each kind of operation handles that in its own way. One that keeps triangles
whole (filter, prune, the reorders) keeps the original faces and simply drops
any face that lost a triangle. A simplify throws the original faces away,
because it rebuilds the surface, and the [export](export.md) saves that level
as triangles.

[Recalculate Normals](normals.md) keeps the faces and edges but rewrites their
hard and soft markings to agree with the new shading, and drops smoothing
groups. Where it, or the tangent rebuild at the end of a run, has to split a
point in two, the faces and edges follow the split, so the export still names
each of them.

[Remesh](remesh.md) is the one operation that builds faces of its own rather
than carrying the original ones. Its quads are real everywhere the others'
faces are: the wireframe draws four edges around each, the stats card counts
them under Polys, and the file gets quads. What it cannot carry is anything
tied to the old points - bone weights, blend shapes and per-point creases -
because it keeps none of them; an object that bends is skipped and left as it
is.
