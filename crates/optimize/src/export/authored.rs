//! What a part had in the file it was read from, so that it goes out with no more
//! than that: in memory every vertex has a UV, a colour and a tangent, whether
//! its file had any or not.

use glam::Vec2;
use review_model::extras::MeshExtras;
use review_model::{GltfSource, ModelData, SourceExtras};

use crate::process::LevelCarry;

/// What a part had, by what there is to tell it by.
pub(crate) enum Authored<'a> {
    /// The capture of an FBX.
    Fbx(&'a MeshExtras),
    /// The vertices the part still has from its glTF, none when an operation made
    /// them all.
    Gltf {
        file: &'a GltfSource,
        vertices: Vec<usize>,
    },
    /// Nothing: an FBX whose capture is not there.
    Unknown,
}

impl<'a> Authored<'a> {
    /// For the part on source node `node`, which has `vertices` in a level that
    /// carries `carry`.
    pub(crate) fn new(
        source: &'a ModelData,
        extras: Option<&'a SourceExtras>,
        carry: &LevelCarry,
        node: Option<usize>,
        vertices: impl Iterator<Item = u32>,
    ) -> Self {
        if let Some(part) = node.and_then(|node| extras?.mesh_of_node(node as u32)) {
            return Self::Fbx(part);
        }
        let Some(file) = source.gltf.as_deref() else {
            return Self::Unknown;
        };
        let vertices = vertices.filter_map(|vertex| {
            let corner = *carry.source_corner.get(vertex as usize)?;
            Some(*source.corner_to_logical.get(corner as usize)? as usize)
        });
        Self::Gltf {
            file,
            vertices: vertices.collect(),
        }
    }

    pub(crate) fn tangents(&self) -> bool {
        match self {
            Self::Fbx(part) => part.tangents_authored,
            Self::Gltf { file, vertices } if vertices.is_empty() => file.tangents,
            Self::Gltf { file, vertices } => {
                let tangents = &file.vertices.tangents;
                vertices.iter().any(|&at| tangents[at].is_some())
            }
            Self::Unknown => false,
        }
    }

    pub(crate) fn colors(&self) -> bool {
        match self {
            Self::Fbx(part) => !part.color_sets.is_empty(),
            Self::Gltf { file, vertices } => vertices.iter().any(|&at| file.vertices.colored[at]),
            Self::Unknown => false,
        }
    }

    fn uv_set(&self, set: usize) -> bool {
        match self {
            Self::Fbx(part) => part.uv_sets.get(set).is_some_and(|set| set.has_values),
            Self::Gltf { vertices, .. } if vertices.is_empty() => true,
            Self::Gltf { file, vertices } => {
                let uvs = file.vertices.uvs.get(set);
                uvs.is_some_and(|uvs| vertices.iter().any(|&at| uvs[at].is_some()))
            }
            Self::Unknown => true,
        }
    }

    /// How many UV sets the part goes out with, its vertices being `vertices` of
    /// `level`: the ones it had, and any that an operation has put coordinates in
    /// since. A level lays all parts' sets out in one table, as wide as the widest
    /// part's, with zeros where a part has none.
    ///
    /// None is left out below the last one: whoever reads the file finds a set by
    /// its place.
    pub(crate) fn uv_sets(&self, level: &ModelData, vertices: &[u32]) -> usize {
        let sets = match level.uv_channels.len() {
            // A model of one set has it on the vertices alone.
            0 => level.stats.uv_set_count.min(1),
            sets => sets,
        };
        let written = |set: usize| {
            let mut uvs = vertices
                .iter()
                .map(|&vertex| level.uv_for_channel(vertex as usize, set));
            uvs.any(|uv| uv != Vec2::ZERO)
        };
        let last = (0..sets).rfind(|&set| self.uv_set(set) || written(set));
        last.map_or(0, |last| last + 1)
    }
}
