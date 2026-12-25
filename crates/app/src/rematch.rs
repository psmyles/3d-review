//! Which parts and materials of a model are which after its file changed.
//!
//! What the user does to a part or a material is kept by its index, and one
//! part added at the top of the scene moves every index below it. So when the
//! file is opened again each one has to be found by what the file calls it.
//!
//! **A part is its path**: its name under its parents' names, which tells one
//! car's `Wheel` from the next one's. A part that has moved in the hierarchy is
//! found by its name alone, where nothing else in either version has that name:
//! the rule a saved preset's per-object settings are attached by
//! (`OptStack::rebind_to_model`). A material is its name.
//!
//! Anything else has no counterpart. A guess would put an edit on a part nobody
//! touched, and hide or change it without a word.

use std::collections::HashMap;
use std::hash::Hash;

use review_model::{ModelData, SceneNode};

/// Where each part and each material of one version of a model is in the next.
#[derive(Debug, Default)]
pub(crate) struct Rematch {
    nodes: Vec<Option<usize>>,
    materials: Vec<Option<usize>>,
}

impl Rematch {
    pub(crate) fn between(old: &ModelData, new: &ModelData) -> Self {
        let names = |model: &'_ ModelData| -> Vec<String> {
            model.materials.iter().map(|m| m.name.clone()).collect()
        };
        Self {
            nodes: match_nodes(&old.nodes, &new.nodes),
            materials: pair_up(&names(old), &names(new)),
        }
    }

    /// The new version's index of the part that was at `old`, if it is there.
    pub(crate) fn node(&self, old: usize) -> Option<usize> {
        self.nodes.get(old).copied().flatten()
    }

    /// The new version's index of the material that was at `old`, if it is there.
    pub(crate) fn material(&self, old: usize) -> Option<usize> {
        self.materials.get(old).copied().flatten()
    }
}

fn match_nodes(old: &[SceneNode], new: &[SceneNode]) -> Vec<Option<usize>> {
    let mut known = HashMap::new();
    let old_paths = paths(old, &mut known);
    let new_paths = paths(new, &mut known);
    let mut matched = pair_up(&old_paths, &new_paths);

    let only_in_old = only_ones(old);
    let only_in_new = only_ones(new);
    for (node, found) in old.iter().zip(&mut matched) {
        if found.is_none() && only_in_old.contains_key(node.name.as_str()) {
            *found = only_in_new.get(node.name.as_str()).copied();
        }
    }
    matched
}

/// The path of each of `nodes`, as a number equal paths share. `known` hands the
/// numbers out, so two versions of a model that share it can be compared.
///
/// A node with no name is seen through: its children sit where they would
/// without it. The importer adds such nodes above a part whose scale needs one,
/// so they come and go with an edit that changed nothing in the hierarchy.
fn paths<'a>(
    nodes: &'a [SceneNode],
    known: &mut HashMap<(Option<usize>, &'a str), usize>,
) -> Vec<usize> {
    // What each node's children continue from. Nodes come parents first.
    let mut continued: Vec<Option<usize>> = Vec::with_capacity(nodes.len());
    nodes
        .iter()
        .map(|node| {
            let parent = node.parent.and_then(|at| continued.get(at).copied()?);
            let next = known.len();
            let path = *known.entry((parent, node.name.as_str())).or_insert(next);
            continued.push(if node.name.is_empty() {
                parent
            } else {
                Some(path)
            });
            path
        })
        .collect()
}

/// Every part whose name no other part has, by that name.
fn only_ones(nodes: &[SceneNode]) -> HashMap<&str, usize> {
    let mut named: HashMap<&str, Option<usize>> = HashMap::new();
    for (index, node) in nodes.iter().enumerate() {
        named
            .entry(node.name.as_str())
            .and_modify(|only| *only = None)
            .or_insert(Some(index));
    }
    named.remove("");
    named
        .into_iter()
        .filter_map(|(name, only)| Some((name, only?)))
        .collect()
}

/// Which of `new` each of `old` is, by key.
///
/// Several with one key are taken in file order, and only while there are as
/// many of them as before: with one gone, nothing says which one it was.
fn pair_up<K: Eq + Hash>(old: &[K], new: &[K]) -> Vec<Option<usize>> {
    let mut places: HashMap<&K, Vec<usize>> = HashMap::new();
    for (index, key) in new.iter().enumerate() {
        places.entry(key).or_default().push(index);
    }
    let mut before: HashMap<&K, usize> = HashMap::new();
    for key in old {
        *before.entry(key).or_default() += 1;
    }
    let mut taken: HashMap<&K, usize> = HashMap::new();
    old.iter()
        .map(|key| {
            let places = places.get(key)?;
            if places.len() != before[key] {
                return None;
            }
            let next = taken.entry(key).or_default();
            let found = places.get(*next).copied();
            *next += 1;
            found
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use review_model::MaterialImportDefaults;

    use super::*;

    /// A model of `(name, parent)` parts.
    fn parts(nodes: &[(&str, Option<usize>)]) -> ModelData {
        ModelData {
            nodes: nodes
                .iter()
                .map(|&(name, parent)| SceneNode {
                    name: name.to_owned(),
                    parent,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    fn materials(names: &[&str]) -> ModelData {
        ModelData {
            materials: names
                .iter()
                .map(|&name| MaterialImportDefaults {
                    name: name.to_owned(),
                    base_color: glam::Vec3::ONE,
                    smoothness: 0.5,
                    metallic: 0.0,
                    emissive: glam::Vec3::ZERO,
                    emission_factor: 1.0,
                    maps: Default::default(),
                })
                .collect(),
            ..Default::default()
        }
    }

    fn moved(old: &ModelData, new: &ModelData) -> Vec<Option<usize>> {
        let map = Rematch::between(old, new);
        (0..old.nodes.len()).map(|node| map.node(node)).collect()
    }

    /// The everyday case: a part added at the top moves every index below it.
    #[test]
    fn a_part_added_at_the_top_moves_the_others() {
        let old = parts(&[("Body", None), ("Door", Some(0))]);
        let new = parts(&[("Antenna", None), ("Body", None), ("Door", Some(1))]);
        assert_eq!(moved(&old, &new), [Some(1), Some(2)]);
    }

    /// Two cars swapped places in the file: each wheel stays with its car, where
    /// a match by name or by index would have crossed them.
    #[test]
    fn parts_of_one_name_are_told_apart_by_their_parents() {
        let old = parts(&[
            ("CarA", None),
            ("Wheel", Some(0)),
            ("CarB", None),
            ("Wheel", Some(2)),
        ]);
        let new = parts(&[
            ("CarB", None),
            ("Wheel", Some(0)),
            ("CarA", None),
            ("Wheel", Some(2)),
        ]);
        assert_eq!(moved(&old, &new), [Some(2), Some(3), Some(0), Some(1)]);
    }

    #[test]
    fn a_part_moved_under_another_parent_is_found_by_its_name() {
        let old = parts(&[("Body", None), ("Handle", Some(0))]);
        let new = parts(&[("Body", None), ("Door", Some(0)), ("Handle", Some(1))]);
        assert_eq!(moved(&old, &new), [Some(0), Some(2)]);
    }

    /// With two parts of the name in either version there is nothing to tell
    /// which was meant, so the part is left without a counterpart.
    #[test]
    fn a_name_that_could_be_either_of_two_is_not_guessed_at() {
        let one = parts(&[("Left", None), ("Bolt", Some(0))]);
        let two = parts(&[
            ("Front", None),
            ("Bolt", Some(0)),
            ("Back", None),
            ("Bolt", Some(2)),
        ]);
        assert_eq!(moved(&one, &two), [None, None]);
        assert_eq!(moved(&two, &one), [None; 4]);
    }

    /// Siblings of one name are taken in file order while there are as many of
    /// them; with one deleted, none of them can be told from the others.
    #[test]
    fn siblings_of_one_name_pair_up_only_while_none_is_missing() {
        let two = parts(&[("Body", None), ("Bolt", Some(0)), ("Bolt", Some(0))]);
        let same = parts(&[
            ("New", None),
            ("Body", None),
            ("Bolt", Some(1)),
            ("Bolt", Some(1)),
        ]);
        assert_eq!(moved(&two, &same), [Some(1), Some(2), Some(3)]);
        let one = parts(&[("Body", None), ("Bolt", Some(0))]);
        assert_eq!(moved(&two, &one), [Some(0), None, None]);
    }

    /// The importer puts an unnamed node above a part whose scale needs one, so
    /// scaling a part must not read as moving everything under it.
    #[test]
    fn a_node_without_a_name_is_seen_through() {
        let old = parts(&[
            ("", None),
            ("CarA", Some(0)),
            ("Wheel", Some(1)),
            ("CarB", Some(0)),
            ("Wheel", Some(3)),
        ]);
        let new = parts(&[
            ("", None),
            ("CarA", Some(0)),
            ("", Some(1)),
            ("Wheel", Some(2)),
            ("CarB", Some(0)),
            ("Wheel", Some(4)),
        ]);
        assert_eq!(
            moved(&old, &new),
            [Some(0), Some(1), Some(3), Some(4), Some(5)]
        );
    }

    #[test]
    fn a_material_is_its_name() {
        let old = materials(&["Wood", "Glass", "Trim", "Trim"]);
        let new = materials(&["Trim", "Chrome", "Wood"]);
        let map = Rematch::between(&old, &new);
        assert_eq!(map.material(0), Some(2));
        assert_eq!(map.material(1), None, "it is gone");
        assert_eq!(
            map.material(2),
            None,
            "one of two is left, and not said which"
        );
        assert_eq!(map.material(9), None, "an index the model never had");
    }
}
