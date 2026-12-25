//! What an export leaves behind, worked out once from the levels and the source
//! they came from, however many files they go to.
//!
//! The writers write all they can. What they have no place for is said here, so
//! that each loss is said once, and only when it happened. What an *operation*
//! did away with is not one: a simplified level's polygons are gone before the
//! export starts.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use glam::Mat4;
use review_model::extras::{AttributeKind, MeshExtras, ShaderType, SubdivisionDisplayMode};
use review_model::hierarchy::is_synthetic;
use review_model::{GltfSource, ModelData, NodeKind, SourceExtras};
use serde::Deserialize;
use serde::de::IgnoredAny;

use crate::notice::{ExportNote, Lost};
use crate::process::{NodePolygons, ProcessedLod};
use crate::stack::{ExportFileType, HierarchyMode};

use super::*;

/// The glTF extension that puts lights on nodes, which import reads as empties.
const LIGHTS: &str = "KHR_lights_punctual";

/// The glTF extensions that only store a mesh another way.
const STORAGE: [&str; 3] = [
    "EXT_meshopt_compression",
    "KHR_draco_mesh_compression",
    "KHR_mesh_quantization",
];

/// Properties an application marks as the artist's own though they are its
/// bookkeeping: Maya puts the first on every mesh, the others on every joint.
const BOOKKEEPING: [&str; 3] = ["currentUVSet", "filmboxTypeID", "lockInfluenceWeights"];

/// What writing `lods` as `file_type`, laid out as `hierarchy`, leaves behind.
pub(crate) fn losses(
    lods: &[ProcessedLod],
    source: &ModelData,
    extras: Option<&SourceExtras>,
    file_type: ExportFileType,
    hierarchy: HierarchyMode,
) -> Vec<ExportNote> {
    let of = Losses::new(lods, source, extras, hierarchy);
    let glb = file_type == ExportFileType::Glb;
    let flat = of.flat;
    let layers = extras.is_some_and(|extras| {
        let mut layers = extras.display_layers.iter();
        layers.any(|layer| !layer.nodes.is_empty())
    });
    let sets = extras.is_some_and(|extras| {
        let mut sets = extras.selection_sets.iter();
        sets.any(|set| !set.nodes.is_empty())
    });

    let mut notes = Vec::new();
    match (source.gltf.as_deref(), glb) {
        (Some(gltf), false) => {
            let lost = happened([
                (!gltf.textures.is_empty(), Lost::Textures),
                (
                    gltf.materials.iter().any(|text| is_advanced(text)),
                    Lost::MaterialSettings,
                ),
                (
                    gltf.copyright.is_some()
                        || gltf.asset_extras.is_some()
                        || gltf.scene_extras.is_some(),
                    Lost::FileInfo,
                ),
            ]);
            notes.extend(filled(lost).map(|lost| ExportNote::GltfIntoFbx { lost }));
            let names = source.custom_attributes.iter();
            let names = names.map(|attribute| attribute.name.clone()).collect();
            notes.extend(filled(names).map(|names| ExportNote::CustomAttributesLeftOut { names }));
        }
        (None, true) => {
            let lost = happened([
                (of.textures(), Lost::Textures),
                (of.advanced_materials(), Lost::MaterialSettings),
                (of.custom_properties(), Lost::CustomProperties),
                (!flat && of.pivots(), Lost::Pivots),
                (of.any(hard_edges), Lost::Smoothing),
                (of.creases(), Lost::Creases),
                (of.any(|piece| piece.face_hole.contains(&true)), Lost::Holes),
                (
                    of.any(|piece| piece.face_group.iter().any(|&group| group != 0)),
                    Lost::PolygonGroups,
                ),
                (
                    of.any(|piece| piece.edge_visibility.contains(&false)),
                    Lost::HiddenEdges,
                ),
                (
                    of.parts().any(|part| {
                        let sets = part.uv_sets.iter().filter(|set| set.has_values);
                        sets.count() > 1
                    }),
                    Lost::UvSetNames,
                ),
                (!flat && layers, Lost::DisplayLayers),
                (!flat && sets, Lost::SelectionSets),
            ]);
            notes.extend(filled(lost).map(|lost| ExportNote::FbxIntoGlb { lost }));
        }
        _ => {}
    }
    if source.gltf.is_none() && extras.is_none() {
        notes.push(ExportNote::CaptureNotLoaded);
    }

    let deforms = source.skin.is_some() || source.morph.is_some();
    let animated = of.animated();
    if glb {
        if of.any(|piece| piece.face_offsets.windows(2).any(|at| at[1] - at[0] > 3)) {
            notes.push(ExportNote::GlbTriangles);
        }
        if lods.iter().any(|lod| !lod.carry.color_channels.is_empty()) {
            notes.push(ExportNote::GlbExtraColorSets);
        }
        if deforms || animated {
            notes.push(ExportNote::GlbNoDeform);
        }
    } else if flat {
        if deforms {
            notes.push(ExportNote::DeformNotWrittenFlat);
        }
        if animated {
            notes.push(ExportNote::AnimationNotWrittenFlat);
        }
    }

    if flat {
        let count = of.without_mesh();
        notes.extend((count > 0).then_some(ExportNote::FlatNodesLeftOut { count }));
    } else {
        let lost = of.plain_nodes(glb);
        notes.extend(filled(lost).map(|lost| ExportNote::PlainNodes { lost }));
        notes.extend(of.squashed());
    }
    if flat || glb {
        let count = of.hidden_parts();
        notes.extend((count > 0).then_some(ExportNote::HiddenPartsShown { count }));
    }

    let names = source.gltf.as_deref().map(extensions).unwrap_or_default();
    notes.extend(filled(names).map(|names| ExportNote::ExtensionsLeftOut { names }));
    let lost = happened([
        (flat && layers, Lost::DisplayLayers),
        (flat && sets, Lost::SelectionSets),
        (
            of.parts()
                .any(|part| part.subdivision.display_mode != SubdivisionDisplayMode::Disabled),
            Lost::SmoothPreview,
        ),
        (
            of.parts().any(|part| !part.unused_vertices.is_empty()),
            Lost::LoosePoints,
        ),
    ]);
    notes.extend(filled(lost).map(|lost| ExportNote::NotWritten { lost }));
    notes
}

/// The ones of `losses` that happened.
fn happened<const N: usize>(losses: [(bool, Lost); N]) -> Vec<Lost> {
    let happened = losses.into_iter().filter(|(happened, _)| *happened);
    happened.map(|(_, lost)| lost).collect()
}

/// `list`, unless it is empty.
fn filled<T>(list: Vec<T>) -> Option<Vec<T>> {
    (!list.is_empty()).then_some(list)
}

fn hard_edges(piece: &NodePolygons) -> bool {
    piece.edge_smoothing.contains(&false) || piece.face_smoothing.contains(&false)
}

/// Whether a glTF material, as JSON text, says more than the colour, metalness,
/// roughness and emission that import reads.
fn is_advanced(text: &str) -> bool {
    #[derive(Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    struct Material {
        alpha_mode: Option<String>,
        double_sided: bool,
        extensions: BTreeMap<String, IgnoredAny>,
    }
    let material: Material = serde_json::from_str(text).unwrap_or_default();
    let mut extensions = material.extensions.keys();
    material.alpha_mode.is_some_and(|mode| mode != "OPAQUE")
        || material.double_sided
        || extensions.any(|name| name != "KHR_materials_emissive_strength")
}

/// The extensions `gltf` uses on its nodes, its meshes or the file itself, which
/// import does not read. Those of its materials and textures it keeps as text.
fn extensions(gltf: &GltfSource) -> Vec<String> {
    let mut kept = BTreeSet::new();
    let texts = [&gltf.materials, &gltf.textures, &gltf.samplers];
    let images = gltf.images.iter().map(|image| &image.json);
    for text in texts.into_iter().flatten().chain(images) {
        collect_extensions(text, &mut kept);
    }
    let mut names = gltf.extensions_used.clone();
    names
        .retain(|name| !kept.contains(name) && name != LIGHTS && !STORAGE.contains(&name.as_str()));
    names
}

/// The levels and the source of one export, and where its meshes are.
struct Losses<'a> {
    lods: &'a [ProcessedLod],
    source: &'a ModelData,
    extras: Option<&'a SourceExtras>,
    /// Only the meshes are written, each at the top of the file.
    flat: bool,
    /// The nodes of a file with the whole hierarchy.
    tree: NodeTree<'a>,
    /// The source nodes with a mesh in some level.
    meshes: BTreeSet<usize>,
    /// Per node of `tree`: it is one of those.
    has_mesh: Vec<bool>,
}

impl<'a> Losses<'a> {
    fn new(
        lods: &'a [ProcessedLod],
        source: &'a ModelData,
        extras: Option<&'a SourceExtras>,
        hierarchy: HierarchyMode,
    ) -> Self {
        let generated = lods.len() > 1;
        let mut tree = NodeTree::new(source, HierarchyMode::Rebuild, false, generated, |index| {
            is_synthetic(source, extras, index)
        });
        let meshes: BTreeSet<usize> = lods
            .iter()
            .flat_map(|lod| &lod.model.triangles.node)
            .map(|&node| node as usize)
            .filter(|&node| node < source.nodes.len())
            .collect();
        let places: Vec<usize> = meshes
            .iter()
            .map(|&node| tree.mesh_node(Some(node), 0))
            .collect();
        let mut has_mesh = vec![false; tree.nodes().len()];
        for place in places {
            has_mesh[place] = true;
        }
        Self {
            lods,
            source,
            extras,
            flat: hierarchy == HierarchyMode::FlatBaked,
            tree,
            meshes,
            has_mesh,
        }
    }

    /// The source nodes the file holds.
    fn nodes(&self) -> impl Iterator<Item = usize> {
        let nodes = self.tree.nodes().iter().zip(&self.has_mesh);
        let written = nodes.filter(|&(_, &has_mesh)| has_mesh || !self.flat);
        written.filter_map(|(node, _)| node.source)
    }

    /// What the capture has on each mesh the file holds.
    fn parts(&self) -> impl Iterator<Item = &MeshExtras> {
        let parts = self.extras.into_iter().flat_map(|extras| &extras.meshes);
        parts.filter(|part| self.meshes.contains(&(part.node as usize)))
    }

    /// Whether any piece of any level that still knows its polygons is `so`.
    fn any(&self, so: impl Fn(&NodePolygons) -> bool) -> bool {
        self.lods
            .iter()
            .any(|lod| lod.carry.polygons.iter().any(&so))
    }

    fn creases(&self) -> bool {
        self.any(|piece| piece.edge_crease.iter().any(|&crease| crease > 0.0))
            || self.lods.iter().any(|lod| {
                let mut creases = lod.carry.vertex_crease.iter();
                creases.any(|&crease| crease > 0.0)
            })
    }

    fn textures(&self) -> bool {
        let mut materials = self.source.materials.iter();
        materials.any(|material| material.maps.iter().any(Option::is_some))
            || self.extras.is_some_and(|extras| {
                let mut materials = extras.materials.iter();
                materials.any(|material| !material.textures.is_empty())
            })
    }

    /// Whether a material is transparent, or of a shading model with settings of
    /// its own beyond the classic ones.
    fn advanced_materials(&self) -> bool {
        self.extras.is_some_and(|extras| {
            extras.materials.iter().any(|material| {
                let classic = match material.shader_type {
                    ShaderType::FbxLambert | ShaderType::FbxPhong => true,
                    ShaderType::Unknown => material.shading_model.is_empty(),
                    _ => false,
                };
                let mut props = material.props.iter();
                !classic || props.any(|prop| prop.name == "Opacity" && prop.value_real[0] < 1.0)
            })
        })
    }

    fn custom_properties(&self) -> bool {
        let Some(extras) = self.extras else {
            return false;
        };
        let nodes = self.nodes().filter_map(|index| extras.nodes.get(index));
        let on_nodes = nodes.flat_map(|node| {
            let attribute = node.attribute.iter();
            node.props
                .iter()
                .chain(attribute.flat_map(|attribute| &attribute.props))
        });
        on_nodes
            .chain(self.parts().flat_map(|part| &part.props))
            .chain(extras.materials.iter().flat_map(|material| &material.props))
            .any(|prop| {
                prop.user_defined()
                    && !prop.flags.hidden()
                    && !BOOKKEEPING.contains(&prop.name.as_str())
            })
    }

    /// Whether a node turns or scales about a point other than its origin, which
    /// is the only one a glTF node has.
    fn pivots(&self) -> bool {
        let nodes = self
            .nodes()
            .filter_map(|index| self.extras?.nodes.get(index));
        nodes.flat_map(|node| &node.props).any(|prop| {
            matches!(prop.name.as_str(), "RotationPivot" | "ScalingPivot")
                && prop.value_real[..3].iter().any(|value| value.abs() > 1e-6)
        })
    }

    /// Whether anything has a curve to follow. Many a file has a take with none.
    fn animated(&self) -> bool {
        match self.extras {
            Some(extras) => {
                let animated = extras.anim_layers.iter().flat_map(|layer| &layer.anim);
                animated
                    .flat_map(|animated| &animated.curves)
                    .any(Option::is_some)
            }
            None => {
                let mut clips = self.source.animations.iter();
                clips.any(|clip| !clip.tracks.is_empty() || !clip.morph_tracks.is_empty())
            }
        }
    }

    /// The special nodes that go out as plain empties. From a capture, an FBX has
    /// all but the last back.
    fn plain_nodes(&self, glb: bool) -> Vec<Lost> {
        let kinds = self.node_kinds();
        let plain = glb || self.extras.is_none();
        let gltf = self.source.gltf.as_deref();
        let gltf_lights =
            gltf.is_some_and(|gltf| gltf.extensions_used.iter().any(|name| name == LIGHTS));
        happened([
            (
                gltf_lights || plain && kinds.contains(&AttributeKind::Light),
                Lost::Lights,
            ),
            (
                plain && kinds.contains(&AttributeKind::Camera),
                Lost::Cameras,
            ),
            (
                plain && kinds.contains(&AttributeKind::LodGroup),
                Lost::LodGroups,
            ),
            (kinds.contains(&AttributeKind::Other), Lost::SpecialObjects),
        ])
    }

    /// The kinds of node the file holds, as far as the source tells them apart.
    fn node_kinds(&self) -> HashSet<AttributeKind> {
        let Some(extras) = self.extras else {
            let kinds = self.nodes().map(|index| self.source.nodes[index].kind);
            return kinds
                .filter_map(|kind| match kind {
                    NodeKind::Light => Some(AttributeKind::Light),
                    NodeKind::Camera => Some(AttributeKind::Camera),
                    _ => None,
                })
                .collect();
        };
        let helpers = scale_helpers(self.source, extras);
        self.nodes()
            .flat_map(|index| {
                let own = extras.nodes.get(index).into_iter();
                own.chain(helpers.get(&index).copied())
            })
            .filter_map(|node| Some(node.attribute.as_ref()?.kind))
            .collect()
    }

    /// How many nodes neither have a mesh nor hold one, and so leave no trace in
    /// a flat file.
    fn without_mesh(&self) -> usize {
        let mut holds = self.has_mesh.clone();
        // Children come after their parents.
        for (at, node) in self.tree.nodes().iter().enumerate().rev() {
            if let Some(parent) = node.parent.filter(|_| holds[at]) {
                holds[parent] = true;
            }
        }
        holds.iter().filter(|&&holds| !holds).count()
    }

    /// How many parts the source hides: on themselves, on something above them,
    /// or on a display layer.
    fn hidden_parts(&self) -> usize {
        let Some(extras) = self.extras else {
            return 0;
        };
        let mut hidden: Vec<bool> = self
            .tree
            .nodes()
            .iter()
            .map(|node| {
                let own = node.source.and_then(|index| extras.nodes.get(index));
                own.is_some_and(|node| !node.visible)
            })
            .collect();
        let layers = extras.display_layers.iter().filter(|layer| !layer.visible);
        for &node in layers.flat_map(|layer| &layer.nodes) {
            if let Some(at) = self.tree.placed(node as usize) {
                hidden[at] = true;
            }
        }
        let mut count = 0;
        // Parents come before their children.
        for (at, node) in self.tree.nodes().iter().enumerate() {
            hidden[at] |= node.parent.is_some_and(|parent| hidden[parent]);
            count += usize::from(hidden[at] && self.has_mesh[at]);
        }
        count
    }

    /// The parts a scale of zero squashes: import has every vertex where it is in
    /// the world, and from there nothing leads back to the shape they had.
    fn squashed(&self) -> Option<ExportNote> {
        let mut squashed = self.meshes.iter().filter(|&&index| {
            let geometry = self
                .extras
                .and_then(|extras| extras.nodes.get(index))
                .map_or(Mat4::IDENTITY, |node| node.geometry_to_node);
            let world = self.source.nodes[index].transform * geometry;
            !world.inverse().is_finite()
        });
        let first = *squashed.next()?;
        let placed = self.tree.placed(first)?;
        let node = self.tree.nodes()[placed].source.unwrap_or(first);
        Some(ExportNote::Squashed {
            node: self.source.nodes[node].name.clone(),
            count: 1 + squashed.count(),
        })
    }
}
