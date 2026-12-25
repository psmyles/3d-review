//! Which nodes a written file holds, under which parent, and by what name.
//!
//! Under [`HierarchyMode::Rebuild`] that is the source's whole scene graph, so
//! the nodes with no mesh of their own (groups, sockets, bones, lights, cameras)
//! stay where they were; under [`HierarchyMode::FlatBaked`] it is one root per
//! mesh. What a node carries besides its place is the writer's:
//! [`super::nodes`] for FBX, [`super::glb`] for glb.
//!
//! ## A chain of levels
//!
//! What carries a level is its *root*: the mesh node itself, or, when the
//! file's own chain names its levels on a group (`Wall_LOD0` holding `Body` and
//! `Trim`), that group. In a file holding the whole chain, level 0 goes on the
//! source nodes with the root renamed `_LOD0`, and each further level on a copy
//! of the nodes from the root down to the mesh, the root's copy suffixed and
//! beside it. Level 0 is named like the rest because an engine groups the
//! siblings by that suffix and leaves a plain-named one out.
//!
//! A file holding one level (one file per LOD, or a lone level) puts it on the
//! source nodes whatever its number: the file name says which level it is, and
//! a copy would leave the source node behind empty, with every display layer,
//! pose and set still bound to it. Only a root whose name is already a level's
//! (an authored `_LOD0`) is renamed there, so that it does not claim the wrong
//! one.

use std::collections::HashMap;

use review_model::ModelData;
use review_model::naming::{self, LodRole};

use crate::stack::HierarchyMode;

/// One node of the written file.
pub(crate) struct TreeNode {
    /// The source node it is written from, `None` for the one root of a model
    /// that has no nodes.
    pub(crate) source: Option<usize>,
    /// Its parent, always an earlier node, or `None` at the top of the file.
    pub(crate) parent: Option<usize>,
    pub(crate) name: String,
}

/// The nodes of one written file, parents first.
pub(crate) struct NodeTree<'a> {
    source: &'a ModelData,
    hierarchy: HierarchyMode,
    /// The file holds several levels, so each one's name says which it is.
    chain: bool,
    /// Per source node: the importer added it, so it is not written.
    added: Vec<bool>,
    roles: Vec<LodRole>,
    nodes: Vec<TreeNode>,
    /// Source node -> the node it was written as.
    placed: Vec<Option<usize>>,
    /// Source node -> its copies, as (level, node). A level's meshes share them.
    copies: HashMap<usize, Vec<(usize, usize)>>,
    looped: bool,
}

impl<'a> NodeTree<'a> {
    /// The tree of a file that holds several levels when `chain`, one of a
    /// `generated` chain or not. Such a chain replaces the source's own lower
    /// levels, whose nodes are then left out. `added` says which source nodes
    /// are the importer's own rather than the file's.
    pub(crate) fn new(
        source: &'a ModelData,
        hierarchy: HierarchyMode,
        chain: bool,
        generated: bool,
        added: impl Fn(usize) -> bool,
    ) -> Self {
        let count = source.nodes.len();
        let mut tree = Self {
            source,
            hierarchy,
            chain,
            added: (0..count).map(added).collect(),
            roles: if generated {
                naming::lod_roles(source)
            } else {
                vec![LodRole::Plain; count]
            },
            nodes: Vec::new(),
            placed: vec![None; count],
            copies: HashMap::new(),
            looped: false,
        };
        if hierarchy == HierarchyMode::Rebuild {
            for index in 0..count {
                if !tree.added[index] && tree.roles[index] != LodRole::Replaced {
                    tree.place(index);
                }
            }
        }
        tree
    }

    pub(crate) fn nodes(&self) -> &[TreeNode] {
        &self.nodes
    }

    pub(crate) fn hierarchy(&self) -> HierarchyMode {
        self.hierarchy
    }

    /// Whether some node's parents went round in a circle, which was cut.
    pub(crate) fn looped(&self) -> bool {
        self.looped
    }

    /// The node source node `index` was written as.
    pub(crate) fn placed(&self, index: usize) -> Option<usize> {
        self.placed[self.written_for(index)?]
    }

    /// Every node source node `index` was written as: its own, then each
    /// further level's copy. What a layer, a set or a curve that names it
    /// applies to, the copies being the same node at another level.
    pub(crate) fn every_placed(&self, index: usize) -> Vec<usize> {
        let Some(index) = self.written_for(index) else {
            return Vec::new();
        };
        let copies = self.copies.get(&index).into_iter().flatten();
        self.placed[index]
            .into_iter()
            .chain(copies.map(|&(_, node)| node))
            .collect()
    }

    /// The node source node `leaf`'s mesh goes on at `level`, added to the file
    /// when it takes a node of its own. `None` is a model without nodes.
    pub(crate) fn mesh_node(&mut self, leaf: Option<usize>, level: usize) -> usize {
        let Some(leaf) = leaf.filter(|&leaf| leaf < self.source.nodes.len()) else {
            let name = level_name(&self.source.name, level, self.chain);
            return self.push(None, None, name);
        };
        let leaf = self.written_for(leaf).unwrap_or(leaf);
        let (root, renumber) = match self.roles[leaf] {
            LodRole::Source { root } => (root, true),
            _ => (leaf, false),
        };
        if self.hierarchy == HierarchyMode::FlatBaked {
            // A flat file has no group to carry the level, so outside a chain a
            // mesh is renumbered only when its own name is a level's.
            let named = self.chain || (renumber && root == leaf);
            let name = level_name(&self.source.nodes[leaf].name, level, named);
            return self.push(Some(leaf), None, name);
        }

        let own = self.place(leaf);
        let path = self.path(root, leaf);
        let root = path[0];
        if !self.chain || level == 0 {
            if (self.chain || renumber)
                && let Some(at) = self.placed[root]
            {
                self.nodes[at].name = naming::with_lod(&self.source.nodes[root].name, level);
            }
            return own;
        }
        let mut parent = self.placed[root].and_then(|at| self.nodes[at].parent);
        let mut node = own;
        for index in path {
            let copied = self
                .copies
                .get(&index)
                .and_then(|copies| copies.iter().find(|&&(copied, _)| copied == level));
            node = match copied {
                Some(&(_, copy)) => copy,
                None => {
                    let name = level_name(&self.source.nodes[index].name, level, index == root);
                    let copy = self.push(Some(index), parent, name);
                    self.copies.entry(index).or_default().push((level, copy));
                    copy
                }
            };
            parent = Some(node);
        }
        node
    }

    /// Write source node `index` where it was, its ancestors first. An ancestor
    /// that a generated chain replaces is written all the same when something
    /// else below it stays: a node without its parent is in the wrong place.
    fn place(&mut self, index: usize) -> usize {
        if let Some(at) = self.placed[index] {
            return at;
        }
        // The ancestors not written yet, nearest first.
        let mut missing = Vec::new();
        let mut parent = None;
        let mut next = self.parent_of(index);
        while let Some(up) = next {
            parent = self.placed[up];
            if parent.is_some() {
                break;
            }
            // No chain of parents is longer than the node table, unless it
            // loops.
            if missing.len() == self.source.nodes.len() {
                self.looped = true;
                missing.clear();
                break;
            }
            missing.push(up);
            next = self.parent_of(up);
        }
        for up in missing.into_iter().rev().chain([index]) {
            let at = self.push(Some(up), parent, self.source.nodes[up].name.clone());
            self.placed[up] = Some(at);
            parent = Some(at);
        }
        self.nodes.len() - 1
    }

    fn push(&mut self, source: Option<usize>, parent: Option<usize>, name: String) -> usize {
        self.nodes.push(TreeNode {
            source,
            parent,
            name,
        });
        self.nodes.len() - 1
    }

    /// The source node written for `index`: itself, or, for one the importer
    /// added, the node it was added to. ufbx hangs a scaled node's mesh, and
    /// the skin clusters that name it, on the scale helper it puts below it.
    fn written_for(&self, index: usize) -> Option<usize> {
        if *self.added.get(index)? {
            self.parent_of(index)
        } else {
            Some(index)
        }
    }

    /// The nearest ancestor of `index` that is the file's own.
    fn parent_of(&self, index: usize) -> Option<usize> {
        let count = self.source.nodes.len();
        let parent = |index: usize| self.source.nodes[index].parent.filter(|&up| up < count);
        std::iter::successors(parent(index), |&up| parent(up))
            .take(count)
            .find(|&up| !self.added[up])
    }

    /// The nodes from `root` down to `leaf`, or `leaf` alone when `root` is not
    /// above it.
    fn path(&self, root: usize, leaf: usize) -> Vec<usize> {
        let mut path: Vec<usize> =
            std::iter::successors(Some(leaf), |&index| self.parent_of(index))
                .take(self.source.nodes.len())
                .collect();
        let end = path.iter().position(|&index| index == root).unwrap_or(0);
        path.truncate(end + 1);
        path.reverse();
        path
    }
}

/// `name` as it is written at `level`: `"Body_LOD2"`, or `"Wall_LOD0"`
/// renumbered to `"Wall_LOD2"`, when the level is `named`; as it is otherwise.
pub(crate) fn level_name(name: &str, level: usize, named: bool) -> String {
    if named {
        naming::with_lod(name, level)
    } else {
        name.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use review_model::SceneNode;

    use super::*;

    fn node(name: &str, parent: Option<usize>, mesh: bool) -> SceneNode {
        SceneNode {
            name: name.to_owned(),
            parent,
            mesh_part: mesh.then_some(0),
            ..SceneNode::default()
        }
    }

    fn model(nodes: Vec<SceneNode>) -> ModelData {
        ModelData {
            name: "Asset".to_owned(),
            nodes,
            ..ModelData::default()
        }
    }

    /// A game FBX carrying its LOD chain: the root the importer adds, a group,
    /// and two sibling meshes under it, with a socket on the first.
    fn sibling_levels() -> ModelData {
        model(vec![
            node("", None, false),
            node("SM_Crate", Some(0), false),
            node("SM_Crate_LOD0", Some(1), true),
            node("SM_Crate_LOD1", Some(1), true),
            node("Socket", Some(1), false),
        ])
    }

    /// The tree of `source` with its first node taken for the importer's root.
    fn tree(source: &ModelData, chain: bool, generated: bool) -> NodeTree<'_> {
        NodeTree::new(source, HierarchyMode::Rebuild, chain, generated, |index| {
            index == 0
        })
    }

    /// Every node of the file as `name` or `name < parent's name`.
    fn listed(tree: &NodeTree) -> Vec<String> {
        tree.nodes()
            .iter()
            .map(|node| match node.parent {
                Some(parent) => format!("{} < {}", node.name, tree.nodes()[parent].name),
                None => node.name.clone(),
            })
            .collect()
    }

    #[test]
    fn every_node_is_written_but_the_importers_own() {
        let mut source = sibling_levels();
        // A scale helper between the group and its second mesh.
        source.nodes.push(node("", Some(1), false));
        source.nodes[3].parent = Some(5);
        let tree = NodeTree::new(&source, HierarchyMode::Rebuild, false, false, |index| {
            index == 0 || index == 5
        });
        assert_eq!(
            listed(&tree),
            [
                "SM_Crate",
                "SM_Crate_LOD0 < SM_Crate",
                "SM_Crate_LOD1 < SM_Crate",
                "Socket < SM_Crate"
            ],
            "no root, no helper, and the socket is there"
        );
    }

    #[test]
    fn a_mesh_on_a_node_the_importer_added_goes_on_the_one_it_was_added_to() {
        let source = model(vec![
            node("", None, false),
            node("Trunk", Some(0), false),
            node("", Some(1), true),
        ]);
        let added = |index| index != 1;
        let mut tree = NodeTree::new(&source, HierarchyMode::Rebuild, false, false, added);
        assert_eq!(tree.placed(2), Some(0), "what names the helper finds Trunk");
        assert_eq!(tree.placed(0), None, "the root stands for nothing");
        assert_eq!(tree.mesh_node(Some(2), 0), 0);
        assert_eq!(listed(&tree), ["Trunk"]);

        let mut tree = NodeTree::new(&source, HierarchyMode::FlatBaked, false, false, added);
        tree.mesh_node(Some(2), 0);
        assert_eq!(
            listed(&tree),
            ["Trunk"],
            "nor does a flat file lose its name"
        );
    }

    /// The file's own `SM_Crate_LOD1` is what the generated chain replaces, so
    /// it is not written and the generated level takes its name, beside the
    /// source mesh, whose own suffix is kept rather than doubled.
    #[test]
    fn a_generated_chain_replaces_the_files_own_levels() {
        let source = sibling_levels();
        let mut tree = tree(&source, true, true);
        let own = tree.mesh_node(Some(2), 0);
        let copy = tree.mesh_node(Some(2), 1);
        assert_eq!(
            listed(&tree),
            [
                "SM_Crate",
                "SM_Crate_LOD0 < SM_Crate",
                "Socket < SM_Crate",
                "SM_Crate_LOD1 < SM_Crate"
            ]
        );
        assert_eq!((own, copy), (1, 3));
        assert_eq!(tree.mesh_node(Some(2), 1), copy, "one copy per level");
        assert_eq!(tree.placed(3), None, "the replaced level is not written");
        assert_eq!(tree.every_placed(2), [own, copy]);
    }

    /// One file per LOD: the level goes on the source node itself, whose
    /// authored suffix says which level it is, so it says the right one.
    #[test]
    fn a_lone_level_goes_on_the_source_nodes() {
        let source = sibling_levels();
        let mut chained = tree(&source, false, true);
        assert_eq!(chained.mesh_node(Some(2), 2), 1);
        assert_eq!(
            listed(&chained),
            ["SM_Crate", "SM_Crate_LOD2 < SM_Crate", "Socket < SM_Crate"]
        );

        // A name that is no level's stays as it is: the file name says it.
        let plain = model(vec![node("", None, false), node("Crate", Some(0), true)]);
        let mut tree = tree(&plain, false, true);
        tree.mesh_node(Some(1), 2);
        assert_eq!(listed(&tree), ["Crate"]);
    }

    /// A chain whose levels are groups (`Wall_LOD0` holding `Body` and `Trim`)
    /// carries each generated level on a copy of the group, not on suffixed
    /// meshes beside the source ones; the meshes below keep their names.
    fn group_levels() -> ModelData {
        model(vec![
            node("", None, false),
            node("Wall_LOD0", Some(0), false),
            node("Body", Some(1), true),
            node("Trim", Some(1), true),
            node("Wall_LOD1", Some(0), false),
            node("Body", Some(4), true),
        ])
    }

    #[test]
    fn a_group_level_is_copied_with_the_meshes_below_it() {
        let source = group_levels();
        let mut tree = tree(&source, true, true);
        for level in 0..2 {
            for leaf in [2, 3] {
                tree.mesh_node(Some(leaf), level);
            }
        }
        assert_eq!(
            listed(&tree),
            [
                "Wall_LOD0",
                "Body < Wall_LOD0",
                "Trim < Wall_LOD0",
                "Wall_LOD1",
                "Body < Wall_LOD1",
                "Trim < Wall_LOD1"
            ]
        );
    }

    /// Flat has no group to carry the level: in a chain each mesh is suffixed,
    /// and on its own only one whose name is a level's is renumbered.
    #[test]
    fn a_flat_file_names_the_level_on_the_mesh() {
        let named = |source: &ModelData, leaf: usize, chain: bool| {
            let mut tree = NodeTree::new(source, HierarchyMode::FlatBaked, chain, true, |_| false);
            tree.mesh_node(Some(leaf), 1);
            listed(&tree)
        };
        assert_eq!(named(&group_levels(), 2, true), ["Body_LOD1"]);
        assert_eq!(named(&group_levels(), 2, false), ["Body"]);
        assert_eq!(named(&sibling_levels(), 2, false), ["SM_Crate_LOD1"]);
    }

    /// A chain of its own inside a level that is replaced: its nodes stay, and
    /// so does the group above them, which says where they are.
    #[test]
    fn a_replaced_group_stays_for_what_it_still_holds() {
        let mut source = group_levels();
        source.nodes.push(node("Sign_LOD0", Some(4), true));
        assert_eq!(
            listed(&tree(&source, true, true)),
            [
                "Wall_LOD0",
                "Body < Wall_LOD0",
                "Trim < Wall_LOD0",
                "Wall_LOD1",
                "Sign_LOD0 < Wall_LOD1"
            ]
        );
    }

    /// Two nodes each claiming the other as parent.
    #[test]
    fn a_parent_cycle_is_cut_and_said() {
        let source = model(vec![node("A", Some(1), true), node("B", Some(0), true)]);
        let mut tree = NodeTree::new(&source, HierarchyMode::Rebuild, true, false, |_| false);
        assert_eq!(listed(&tree), ["A", "B < A"]);
        assert!(tree.looped());
        assert_eq!(
            tree.mesh_node(Some(0), 1),
            2,
            "a level still finds its place"
        );
    }

    #[test]
    fn a_model_without_nodes_is_one_named_root_per_level() {
        let source = model(Vec::new());
        let mut tree = NodeTree::new(&source, HierarchyMode::Rebuild, true, true, |_| false);
        tree.mesh_node(None, 0);
        tree.mesh_node(None, 1);
        assert_eq!(listed(&tree), ["Asset_LOD0", "Asset_LOD1"]);
    }
}
