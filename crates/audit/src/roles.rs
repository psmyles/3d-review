//! What each part of a file is to the asset it makes up: something the player
//! sees, a stand-in physics collides with, or a further level of detail of
//! something else.
//!
//! The one place that is decided, so that no two checks disagree about it. A
//! collision mesh has no UVs, no materials and no place in a triangle budget, and
//! a LOD chain is one object rather than several.

use std::collections::HashSet;
use std::hash::{Hash, Hasher};

use review_model::glob::{Glob, GlobSet};
use review_model::naming::{self, COLLIDER_NAMES, LodRole};
use review_model::{ModelData, NodeKind};

use crate::profile::AuditProfile;
use crate::rule::RuleId;

/// Every node's role, indexed like `ModelData::nodes`.
pub(crate) struct Roles {
    collision: Vec<bool>,
    lod: Vec<LodRole>,
    /// Whether a less detailed level of the node's chain follows it.
    followed: Vec<bool>,
}

impl Roles {
    pub fn new(model: &ModelData, profile: &AuditProfile) -> Self {
        Self {
            collision: collision_nodes(model, profile),
            lod: naming::lod_roles(model),
            followed: naming::followed_by_lod(model),
        }
    }

    pub fn is_collision(&self, node: usize) -> bool {
        self.collision.get(node).copied().unwrap_or(false)
    }

    pub fn any_collision(&self) -> bool {
        self.collision.contains(&true)
    }

    /// Whether the node is part of what is drawn up close: not a collision mesh,
    /// nor a level that stands in for a more detailed one.
    pub fn at_full_detail(&self, node: usize) -> bool {
        !self.is_collision(node) && self.lod.get(node) != Some(&LodRole::Replaced)
    }

    pub fn has_next_lod(&self, node: usize) -> bool {
        self.followed.get(node).copied().unwrap_or(false)
    }
}

/// The profile's own lists of collision names: the prefixes the Orphaned
/// collision check reads, and, while it is on, the Collider vertex limit's.
fn declared_names(profile: &AuditProfile) -> Vec<String> {
    let limit = profile.rule(RuleId::ColliderVertices);
    let mut names = profile
        .rule(RuleId::CollisionPrefix)
        .patterns("prefixes")
        .to_vec();
    if limit.enabled {
        names.extend_from_slice(limit.patterns("colliders"));
    }
    names
}

/// A hash of what decides which parts are collision meshes. A result measured
/// under other names holds for nothing (`run`'s `reuse`).
pub(crate) fn names_key(profile: &AuditProfile) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    declared_names(profile).hash(&mut hasher);
    hasher.finish()
}

/// Which nodes are collision meshes.
///
/// A name the profile declares always is one. A name the viewer would draw as
/// one (`COLLIDER_NAMES`) is only when the part it is named after is in the file
/// too - `Crate_box` beside `Crate` - because those are ordinary words as well: a
/// tank's `Tank_hull` or an `Ammo_box` on its own is the asset, and leaving it out
/// of the UV checks would pass it without a word.
pub(crate) fn collision_nodes(model: &ModelData, profile: &AuditProfile) -> Vec<bool> {
    // A pattern that does not parse is the check's own to report.
    let declared = GlobSet::new(declared_names(profile)).unwrap_or_default();
    let conventional: Vec<Glob> = COLLIDER_NAMES
        .iter()
        .filter_map(|pattern| Glob::new(pattern).ok())
        .collect();
    let is_mesh = |node: usize| model.nodes[node].kind == NodeKind::Mesh;
    let meshes: HashSet<&str> = (0..model.nodes.len())
        .filter(|&node| is_mesh(node))
        .flat_map(|node| {
            let name = model.nodes[node].name.as_str();
            [Some(name), naming::lod_base(name)]
        })
        .flatten()
        .collect();
    (0..model.nodes.len())
        .map(|node| {
            let name = &model.nodes[node].name;
            is_mesh(node)
                && (declared.matches(name)
                    || conventional
                        .iter()
                        .filter_map(|glob| glob.star_span(name))
                        .any(|part| meshes.contains(part) || meshes.contains(strip_index(part))))
        })
        .collect()
}

/// `name` with a trailing `_<digits>` index removed (`Crate_01` → `Crate`).
pub(crate) fn strip_index(name: &str) -> &str {
    match name.rfind('_') {
        Some(at) if at + 1 < name.len() && name[at + 1..].bytes().all(|b| b.is_ascii_digit()) => {
            &name[..at]
        }
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use review_model::SceneNode;

    use super::*;
    use crate::profile::{Engine, ParamValue};

    fn model(names: &[&str]) -> ModelData {
        ModelData {
            nodes: names
                .iter()
                .map(|&name| SceneNode {
                    name: name.to_owned(),
                    kind: NodeKind::Mesh,
                    mesh_part: Some(0),
                    ..SceneNode::default()
                })
                .collect(),
            ..ModelData::default()
        }
    }

    fn collision<'a>(names: &[&'a str], profile: &AuditProfile) -> Vec<&'a str> {
        collision_nodes(&model(names), profile)
            .into_iter()
            .zip(names)
            .filter_map(|(collision, &name)| collision.then_some(name))
            .collect()
    }

    #[test]
    fn indices() {
        assert_eq!(strip_index("Crate_01"), "Crate");
        assert_eq!(strip_index("Crate"), "Crate");
        assert_eq!(strip_index("Crate_"), "Crate_");
    }

    #[test]
    fn a_collision_mesh_is_named_after_a_part_or_by_the_profile() {
        let profile = AuditProfile::builtin(Engine::Unreal);
        assert_eq!(
            collision(&["Crate", "Crate_box", "Crate-colonly"], &profile),
            ["Crate_box", "Crate-colonly"]
        );
        // Unreal's prefixes say it whatever they name: an orphan is still no part
        // of the asset, and its own check reports it.
        assert_eq!(collision(&["UCX_Barrel_01"], &profile), ["UCX_Barrel_01"]);
        // Named after a LOD chain rather than one of its levels.
        assert_eq!(
            collision(&["Crate_LOD0", "Crate_LOD1", "Crate_hull"], &profile),
            ["Crate_hull"]
        );
    }

    #[test]
    fn an_ordinary_word_does_not_make_a_part_a_collision_mesh() {
        let profile = AuditProfile::builtin(Engine::Unreal);
        assert!(collision(&["Ammo_box"], &profile).is_empty());
        assert!(collision(&["Tank_hull", "Tank_turret"], &profile).is_empty());
        // In Godot this is the part itself, asking for a collider of its own shape.
        assert!(collision(&["Crate-col"], &profile).is_empty());
    }

    #[test]
    fn the_profiles_own_names_count() {
        let mut profile = AuditProfile::builtin(Engine::Generic);
        let key = names_key(&profile);
        profile
            .rules
            .get_mut(&RuleId::CollisionPrefix)
            .unwrap()
            .params
            .insert(
                "prefixes".into(),
                ParamValue::Patterns(vec!["*_COL".into()]),
            );
        assert_eq!(collision(&["Wall", "Floor_COL"], &profile), ["Floor_COL"]);
        assert_ne!(
            names_key(&profile),
            key,
            "results under the old names are stale"
        );

        // The vertex limit's names count while the check is on.
        assert!(collision(&["Tank_hull"], &profile).is_empty());
        profile
            .rules
            .get_mut(&RuleId::ColliderVertices)
            .unwrap()
            .enabled = true;
        assert_eq!(collision(&["Tank_hull"], &profile), ["Tank_hull"]);
    }
}
