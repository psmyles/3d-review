//! What an import left out of a file, or put right, so the rest of it could load.
//!
//! Typed, not sentences: the viewer, the console tools and the render engine all
//! show these, and `review-labels` says each one in the reader's language
//! (invariant 12). The one field that is text a library wrote is a diagnostic,
//! like [`ImportError`](crate::ImportError)'s.

/// One thing an import could not carry over, or had to put right to load the
/// model at all. A malformed key, shape or primitive costs that piece and one of
/// these, never the file.
#[derive(Debug, Clone, PartialEq)]
pub enum ImportWarning {
    /// Vertices whose position is not a number, so nothing can place the faces
    /// that use them. Kept in the model, where the audit reports them.
    InvalidPositions { vertices: usize },
    /// Animation keys whose time or value is not a number, left out.
    ClipKeys { clip: String, keys: usize },
    /// A clip that declares a time range that is not one, so it plays over its
    /// keys instead.
    ClipRange { clip: String },
    /// A blend shape with offsets that are not numbers, left out.
    BlendShape { shape: String },
    /// A blend-shape channel whose weight is not a number, resting at 0.
    BlendWeight { channel: String },
    /// In-between targets whose weight is not a number, left out.
    InBetweens { channel: String, targets: usize },
    /// A bone whose bind matrix is not a number, so it no longer moves the mesh.
    BindMatrix { bone: String },
    /// Optional mesh layers (an extra colour set, a vertex crease layer) that
    /// could not be read, and so cannot be exported.
    MeshLayers { layers: usize },
    /// The capture of everything the viewer does not show (custom properties, extra
    /// layers) could not be read, so an export cannot carry it over.
    SourceProperties { reason: String },
    /// Everything in a glTF file the reader has no place for yet, together.
    GltfParts { parts: Vec<GltfPart> },
    /// The images a glTF file's materials use. The viewer does not show them yet;
    /// an export to glTF carries them over.
    GltfTextures { images: usize },
    /// A glTF primitive that could not be read, and the reader's reason.
    GltfPrimitive { mesh: String, reason: String },
    /// Points or lines in a glTF mesh, which is not a surface.
    GltfNotTriangles { mesh: String },
    /// Triangles naming a vertex their glTF primitive does not have, left out.
    GltfTriangles { mesh: String, triangles: usize },
    /// Two primitives store one custom attribute differently: the first's way is
    /// the model's, and the others' values were left out.
    GltfAttribute { attribute: String },
    /// A glTF node listed under two parents, read under the first.
    GltfSharedNode { node: String },
    /// Nodes outside the glTF file's default scene, left out.
    GltfOtherScenes { nodes: usize },
    /// A glTF image whose bytes the file does not hold.
    GltfImage { image: usize },
}

impl ImportWarning {
    /// Whether this is something the reader has no place for yet, rather than
    /// something wrong with the file: worth saying, and nothing to go and mend.
    pub fn is_unsupported(&self) -> bool {
        matches!(self, Self::GltfParts { .. } | Self::GltfTextures { .. })
    }
}

/// A part of a glTF file the reader has no place for yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum GltfPart {
    Animations {
        count: usize,
    },
    /// The weights that bind a mesh to its bones. The bones themselves are read.
    Skins,
    MorphTargets,
    /// Colour sets past the first.
    ColorSets,
    /// The copies `EXT_mesh_gpu_instancing` makes of a mesh.
    Instances,
}
