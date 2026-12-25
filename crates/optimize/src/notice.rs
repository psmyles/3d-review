//! What a run or an export has to say about its result, as values rather than
//! sentences.
//!
//! Invariant 12 keeps every string a user reads in the catalog, and this crate
//! must not know about catalogs. So a warning is an [`OptWarning`] and an export
//! note an [`ExportNote`], each carrying the figures and names its sentence
//! needs; `app` renders them through catalog messages, matching exhaustively, so
//! a variant added here is a compile error there rather than English on a
//! translated screen.
//!
//! `Display` is the English diagnostic - what the log records and what the tests
//! read - in the same words the notices used before they were catalogued.

use std::fmt;

use crate::stack::OpKind;

/// A condition of the mesh or the stack worth telling the user about. Each is
/// reported once per run however often it arises ([`crate::Warnings`]).
#[derive(Debug, Clone, PartialEq)]
pub enum OptWarning {
    /// The processed level's skin / blend-shape tables did not validate, so they
    /// were dropped from the level and its export. `detail` is the validator's
    /// diagnostic.
    DeformDropped { detail: String },
    /// Part of the mesh could not be measured, so the cache, overdraw and fetch
    /// figures cover only the rest.
    MeasureFailed { detail: String },
    /// The lossless index pass at the start of a run failed.
    IndexFailed { detail: String },
    /// An operation failed on part of the mesh.
    OperationFailed { operation: OpKind, detail: String },
    /// Bake AO sits above a simplifier, so it baked the pre-simplified geometry.
    BakeBeforeSimplify,
    /// Bake Edge Wear sits above a simplifier, so it measured the edges of the
    /// pre-simplified geometry.
    WearBeforeSimplify,
    /// A simplifier below Remesh rebuilt the quads Remesh produced as triangles.
    QuadsLostToSimplify,
    /// Shrinkwrap sits below an operation that changes the shape, whose work it
    /// then throws away.
    ShrinkwrapBelowShapeChange,
    /// A LOD level simplified away to nothing.
    LodEmpty { level: usize },
    /// The model already carries a `_LOD<n>` chain, so Generate LODs built its
    /// levels from each chain's most detailed object and left out this many
    /// authored lower-detail objects, which the generated levels replace.
    AuthoredLodsReplaced { objects: usize },
    /// A simplify removed almost nothing because every edge is an attribute seam.
    SimplifierStalledOnSeams,
    /// The tangent rebuild failed.
    TangentsFailed { detail: String },
    /// Recalculate Normals skipped an object with blend shapes.
    NormalsKeptForBlendShapes { object: String },
    /// Recalculate Normals failed on an object.
    NormalsFailed { object: String, detail: String },
    /// Unwrap failed on an object and left its UVs as they were.
    UnwrapFailed { object: String, detail: String },
    /// Unwrap was told to cut at a custom attribute the object does not carry.
    UnwrapSeamAttributeMissing { object: String, attribute: String },
    /// Shrinkwrap skipped a skinned or blend-shaped object.
    ShrinkwrapKeptDeforming { object: String },
    /// Convex Hull skipped a skinned or morphing object.
    HullKeptDeforming { object: String },
    /// Convex Hull found an object with no volume to hold: flat, or a line.
    HullFlat { object: String },
    /// Convex Hull could not carry an object's attributes onto its hull.
    HullFailed { object: String, detail: String },
    /// Convex Hull's object names hold a pattern that does not parse.
    HullBadPattern,
    /// Shrinkwrap skipped an object too small to wrap.
    ShrinkwrapTooFewTriangles { object: String, triangles: usize },
    /// The distance-field wrap produced nothing: the object is thinner than a voxel.
    ShrinkwrapEmptyField { object: String, resolution: u32 },
    /// The voxel wrap produced nothing.
    ShrinkwrapEmptyVoxels { object: String, resolution: u32 },
    /// The voxel wrap's remesh refused an object.
    ShrinkwrapVoxelFailed { object: String, detail: String },
    /// Shrinkwrap could not place its shell's faces on an object's surface and
    /// left the object as it was.
    ShrinkwrapFailed { object: String, detail: String },
    /// Shrinkwrap ran at a lower resolution than asked, to bound its memory.
    ShrinkwrapResolutionLowered {
        object: String,
        requested: u32,
        resolution: u32,
    },
    /// Shrinkwrap is about to make a scene too big to work with: this many
    /// objects, and about this many million triangles between them.
    ShrinkwrapHeavyScene { objects: usize, millions: u32 },
    /// Remesh skipped a skinned or blend-shaped object.
    RemeshKeptDeforming { object: String },
    /// Remesh skipped an object too small to rebuild.
    RemeshTooFewTriangles { object: String, triangles: usize },
    /// Remesh failed on an object and left it as it was.
    RemeshFailed { object: String, detail: String },
    /// Remesh was asked for more faces than the object has; a rebuild only merges.
    RemeshBudgetAboveInput {
        object: String,
        triangles: usize,
        asked: u32,
    },
    /// Remesh produced nothing for an object.
    RemeshEmpty { object: String },
    /// Some of an object's regions would not collapse as far as asked.
    RemeshStubborn { object: String, parts: usize },
    /// A quad rebuild came back mostly triangles.
    RemeshFewQuads {
        object: String,
        quads: usize,
        faces: usize,
    },
}

impl fmt::Display for OptWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DeformDropped { detail } => write!(
                f,
                "The processed mesh's skin / blend-shape data did not reconcile ({detail}); it \
                 was dropped from this level and its export."
            ),
            Self::MeasureFailed { detail } => write!(
                f,
                "Couldn't measure part of the mesh: {detail}. The cache, overdraw and fetch \
                 figures cover only the parts that measured."
            ),
            Self::IndexFailed { detail } => {
                write!(f, "Couldn't index the mesh for processing: {detail}")
            }
            Self::OperationFailed { operation, detail } => {
                write!(f, "{}: {detail}", operation.label())
            }
            Self::BakeBeforeSimplify => f.write_str(
                "Bake AO runs before a simplifier, so the baked occlusion describes the \
                 pre-simplified geometry. Move the bake below the simplifier — or below \
                 Generate LODs to bake every level.",
            ),
            Self::WearBeforeSimplify => f.write_str(
                "Bake Edge Wear runs before a simplifier, so the baked wear follows the edges \
                 of the pre-simplified geometry. Move the bake below the simplifier — or below \
                 Generate LODs to bake every level.",
            ),
            Self::QuadsLostToSimplify => f.write_str(
                "A simplifier runs after Remesh and rebuilds its faces as triangles, so the \
                 quads it produced are lost. Move Remesh below the simplifier to keep them.",
            ),
            Self::ShrinkwrapBelowShapeChange => f.write_str(
                "Shrinkwrap runs below an operation that changes the shape, and it replaces \
                 the whole object — so that operation's work is thrown away. Move Shrinkwrap \
                 to the top of the list.",
            ),
            Self::LodEmpty { level } => write!(
                f,
                "LOD {level} simplified away completely. Raise its target ratio, or lower its \
                 error limit so the simplifier stops sooner."
            ),
            Self::AuthoredLodsReplaced { objects } => write!(
                f,
                "This model already has LOD levels, so Generate LODs built its levels from \
                 each chain's _LOD0 and left out the {objects} existing lower-detail \
                 object(s), which the generated levels replace."
            ),
            Self::SimplifierStalledOnSeams => f.write_str(
                "The simplifier removed almost nothing: this mesh has an attribute seam at \
                 nearly every edge, which a topology-preserving collapse cannot cross. Add a \
                 Weld operation with 'Compare normals' off, or turn on 'Collapse across seams' \
                 in the simplifier options.",
            ),
            Self::TangentsFailed { detail } => {
                write!(f, "Couldn't rebuild the tangents: {detail}")
            }
            Self::NormalsKeptForBlendShapes { object } => write!(
                f,
                "Recalculate Normals: '{object}' has blend shapes, so its normals were left as \
                 they are. Its shapes store normal changes relative to the old normals, which \
                 new ones would contradict."
            ),
            Self::NormalsFailed { object, detail } => {
                write!(f, "Recalculate Normals: '{object}': {detail}")
            }
            Self::UnwrapFailed { object, detail } => {
                write!(f, "Unwrap: '{object}' kept its UVs: {detail}")
            }
            Self::UnwrapSeamAttributeMissing { object, attribute } => write!(
                f,
                "Unwrap: '{object}' has no attribute {attribute}, so it was unwrapped without \
                 those seams."
            ),
            Self::ShrinkwrapKeptDeforming { object } => write!(
                f,
                "Shrinkwrap: '{object}' is skinned or has blend shapes, so it was left as it \
                 is. Wrapping replaces the surface entirely, and no skin weight authored \
                 against the old vertices can follow it."
            ),
            Self::ShrinkwrapTooFewTriangles { object, triangles } => write!(
                f,
                "Shrinkwrap: '{object}' has too few triangles to wrap ({triangles}), so it was \
                 left as it is."
            ),
            Self::ShrinkwrapEmptyField { object, resolution } => write!(
                f,
                "Shrinkwrap: '{object}' came back empty — at resolution {resolution} the \
                 object is thinner than one voxel. Raise the resolution, or add a small offset \
                 to give it some thickness."
            ),
            Self::ShrinkwrapEmptyVoxels { object, resolution } => write!(
                f,
                "Shrinkwrap: '{object}' came back empty at voxel resolution {resolution}. \
                 Raise the resolution, or switch to the distance-field method."
            ),
            Self::HullKeptDeforming { object } => write!(
                f,
                "Convex Hull: '{object}' is skinned or has blend shapes, so it was left as it is."
            ),
            Self::HullFlat { object } => write!(
                f,
                "Convex Hull: '{object}' is flat, so it has no hull and was left as it is."
            ),
            Self::HullFailed { object, detail } => {
                write!(f, "Convex Hull: '{object}' was left as it is - {detail}")
            }
            Self::HullBadPattern => f.write_str(
                "Convex Hull: a pattern in its object names does not parse, so nothing was \
                 replaced.",
            ),
            Self::ShrinkwrapVoxelFailed { object, detail } => write!(
                f,
                "Shrinkwrap: '{object}' could not be voxel remeshed ({detail}), so it was left \
                 as it is."
            ),
            Self::ShrinkwrapFailed { object, detail } => {
                write!(f, "Shrinkwrap: '{object}' was left as it is — {detail}")
            }
            Self::ShrinkwrapResolutionLowered {
                object,
                requested,
                resolution,
            } => write!(
                f,
                "Shrinkwrap: '{object}' would need more memory than a wrap is worth at \
                 resolution {requested}, so it ran at {resolution} instead."
            ),
            Self::ShrinkwrapHeavyScene { objects, millions } => write!(
                f,
                "Shrinkwrap makes about {millions} million triangles from these {objects} \
                 objects, which takes long and a lot of memory. Lower its detail, or give it a \
                 triangle target."
            ),
            Self::RemeshKeptDeforming { object } => write!(
                f,
                "Remesh: '{object}' is skinned or has blend shapes, so it was left as it is. \
                 Remeshing rebuilds the surface from scratch, and no skin weight authored \
                 against the old vertices can follow it."
            ),
            Self::RemeshTooFewTriangles { object, triangles } => write!(
                f,
                "Remesh: '{object}' has too few triangles to rebuild ({triangles}), so it was \
                 left as it is."
            ),
            Self::RemeshFailed { object, detail } => {
                write!(f, "Remesh: '{object}' was left as it is — {detail}")
            }
            Self::RemeshBudgetAboveInput {
                object,
                triangles,
                asked,
            } => write!(
                f,
                "Remesh: '{object}' already has fewer faces ({triangles}) than the {asked} \
                 asked for, and a rebuild only ever merges - it cannot add detail that is not \
                 there. It came back at about its current density."
            ),
            Self::RemeshEmpty { object } => write!(
                f,
                "Remesh: '{object}' came back empty. Ask for more faces, or check that the \
                 object is not a handful of disconnected slivers."
            ),
            Self::RemeshStubborn { object, parts } => write!(
                f,
                "Remesh: {parts} parts of '{object}' could not be simplified as far as asked \
                 without breaking the surface, so it came back denser there."
            ),
            Self::RemeshFewQuads {
                object,
                quads,
                faces,
            } => write!(
                f,
                "Remesh: only {quads} of '{object}' came back as quads ({faces} faces) - the \
                 rebuilt surface folds too sharply at this density for the rest to pair up. \
                 Ask for more faces, or rebuild it as triangles."
            ),
        }
    }
}

/// Something an export lost, which the user should hear about now rather than
/// when the file reaches an engine.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ExportNote {
    /// The source's own properties were not there to write: the viewer had not
    /// loaded them yet, or they could not be read.
    CaptureNotLoaded,
    /// What a glTF source has that an FBX has no place for.
    GltfIntoFbx { lost: Vec<Lost> },
    /// Custom vertex attributes, which an FBX mesh has no place for.
    CustomAttributesLeftOut { names: Vec<String> },
    /// What a source that is not glTF has that a glb has no place for.
    FbxIntoGlb { lost: Vec<Lost> },
    /// What no export has a place for, or none laid out as this one is.
    NotWritten { lost: Vec<Lost> },
    /// glTF extensions used outside the materials, which import does not read.
    ExtensionsLeftOut { names: Vec<String> },
    /// Nodes that kept their place but not what they were.
    PlainNodes { lost: Vec<Lost> },
    /// A glb holds triangles, so faces of more sides were split.
    GlbTriangles,
    /// The glb writer does not write skins, blend shapes or animation yet.
    GlbNoDeform,
    /// glb takes one vertex-colour set; the source had more.
    GlbExtraColorSets,
    /// The source's axes are a mirror of glTF's, which no rotation can fix.
    GlbAxesMirrored,
    /// A flat hierarchy has no bones for skins and blend shapes to bind to.
    DeformNotWrittenFlat,
    /// A flat hierarchy has no nodes for animation curves to drive.
    AnimationNotWrittenFlat,
    /// Nodes with no mesh on them or below, which a flat file has no trace of.
    FlatNodesLeftOut { count: usize },
    /// Meshes the source hides, in a file that has no word for it.
    HiddenPartsShown { count: usize },
    /// Animation layers that belonged to no stack.
    OrphanedAnimationLayers { count: usize },
    /// Animated properties whose target has no counterpart in this export.
    UnmappedAnimatedProperties { count: usize },
    /// Selection-set entries that lost members the stack rebuilt or removed.
    SelectionMembersLost { count: usize },
    /// Poses that were not bind poses.
    NonBindPosesSkipped { count: usize },
    /// Skin clusters bound to nodes that could not be written.
    UnplacedClusters { mesh: String, count: usize },
    /// Layered textures whose layers could not all be placed: one nested in a
    /// cycle, or naming a layer the capture could not resolve. Nesting itself is
    /// written back, in any capture order.
    NestedLayeredTextures { count: usize },
    /// A node's parent chain looped; that branch was exported flat.
    ParentChainLooped,
    /// Meshes under a scale of zero, `node` the first of them: their shape was
    /// already flat when it was read.
    Squashed { node: String, count: usize },
}

/// A kind of thing a file can hold, in a note that lists the ones left behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lost {
    Textures,
    /// What a material says beyond colour, metalness, roughness and emission.
    MaterialSettings,
    CustomProperties,
    /// A glTF's copyright line, and the custom properties of its scene.
    FileInfo,
    Pivots,
    Smoothing,
    Creases,
    Holes,
    PolygonGroups,
    HiddenEdges,
    UvSetNames,
    DisplayLayers,
    SelectionSets,
    SmoothPreview,
    /// Points no face uses.
    LoosePoints,
    Lights,
    Cameras,
    LodGroups,
    /// Curves, markers and the other nodes that are neither mesh, bone, light
    /// nor camera.
    SpecialObjects,
}

impl fmt::Display for ExportNote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CaptureNotLoaded => f.write_str(
                "The source's own properties were not loaded: the file holds what the viewer \
                 shows, and quads, smoothing, textures, animation and custom properties may be \
                 missing.",
            ),
            Self::GltfIntoFbx { lost } => {
                write!(f, "The FBX has no place for these of the glTF: {lost:?}.")
            }
            Self::CustomAttributesLeftOut { names } => write!(
                f,
                "The custom vertex attributes {} were not written: FBX has no place for them. \
                 Export as glb to keep them.",
                names.join(", ")
            ),
            Self::FbxIntoGlb { lost } => {
                write!(f, "The glb has no place for these of the model: {lost:?}.")
            }
            Self::NotWritten { lost } => write!(f, "Not written: {lost:?}."),
            Self::ExtensionsLeftOut { names } => write!(
                f,
                "What these glTF extensions added was not written: {}.",
                names.join(", ")
            ),
            Self::PlainNodes { lost } => write!(f, "Written as plain empty nodes: {lost:?}."),
            Self::GlbTriangles => {
                f.write_str("glb holds only triangles: faces of more sides were split.")
            }
            Self::GlbNoDeform => f.write_str(
                "Skinning, blend shapes and animation were not written: the glb export does not \
                 write them yet.",
            ),
            Self::GlbExtraColorSets => f.write_str(
                "Only the first vertex-colour set was written: the others have no place in glb.",
            ),
            Self::GlbAxesMirrored => f.write_str(
                "The source's axes are a mirror image of glTF's, so they were written as they \
                 are: the model may come out mirrored or on its side.",
            ),
            Self::DeformNotWrittenFlat => f.write_str(
                "Skinning and blend shapes were not written: a flat hierarchy bakes the \
                 geometry into world space, which has no bones to bind to.",
            ),
            Self::AnimationNotWrittenFlat => f.write_str(
                "Animation was not written: a flat hierarchy has no nodes for the curves to \
                 drive.",
            ),
            Self::FlatNodesLeftOut { count } => write!(
                f,
                "{count} node(s) without a mesh were not written: a flat file holds only meshes."
            ),
            Self::HiddenPartsShown { count } => write!(
                f,
                "{count} part(s) the source hides are written as visible."
            ),
            Self::OrphanedAnimationLayers { count } => write!(
                f,
                "{count} animation layer(s) belonged to no stack and were not written."
            ),
            Self::UnmappedAnimatedProperties { count } => write!(
                f,
                "{count} animated propert{} target elements this export has no counterpart \
                 for and were not written.",
                if *count == 1 { "y" } else { "ies" }
            ),
            Self::SelectionMembersLost { count } => write!(
                f,
                "{count} selection set entr{} lost some vertex / edge / face members: the \
                 stack rebuilt or removed them.",
                if *count == 1 { "y" } else { "ies" }
            ),
            Self::NonBindPosesSkipped { count } => write!(
                f,
                "{count} non-bind pose(s) were not written (only bind poses are)."
            ),
            Self::UnplacedClusters { mesh, count } => write!(
                f,
                "{count} skin cluster(s) of '{mesh}' bind to nodes that could not be written."
            ),
            Self::NestedLayeredTextures { count } => write!(
                f,
                "{count} layered texture(s) whose layers could not be placed were not \
                 written."
            ),
            Self::ParentChainLooped => {
                f.write_str("A node's parent chain looped; that branch was exported flat.")
            }
            Self::Squashed { node, count } => write!(
                f,
                "{count} mesh(es) are scaled to zero and went out flat, '{node}' first."
            ),
        }
    }
}
