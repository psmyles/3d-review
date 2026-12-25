//! Collision meshes: the parts whose names match the Colliders panel's names,
//! drawn as their edges or shaded like any part — or, with the toolbar's
//! Colliders tile off, not at all.
//!
//! Which nodes match is worked out once per model and list of names, not per
//! frame: a scene of thousands of parts would otherwise test every name against
//! every pattern on every frame.

use review_model::glob::GlobSet;
use review_model::naming::collider_nodes;
use review_ui::ColliderDisplay;

use crate::App;

/// The collision meshes of the model on screen under one list of names.
#[derive(Debug, Default)]
pub(crate) struct ColliderCache {
    names: Option<Vec<String>>,
    nodes: Vec<u32>,
}

impl App {
    /// The model's collision meshes: the nodes whose names match the collider
    /// names (sorted). None while the names hold a pattern that does not parse.
    fn collider_nodes(&mut self) -> &[u32] {
        let names = &self.ui.colliders.names;
        let cache = &mut self.scene.colliders;
        if cache.names.as_ref() != Some(names) {
            cache.nodes = GlobSet::new(names)
                .map(|names| collider_nodes(&self.scene.model, &names))
                .unwrap_or_default();
            cache.names = Some(names.clone());
        }
        &cache.nodes
    }

    /// Tell the chrome whether the model has collision meshes, which is what
    /// puts the Colliders tile on the toolbar, and say whether that changed.
    /// Called on every frame, so it follows an edit to the names as well as a new
    /// model; the cache makes it a comparison.
    pub(crate) fn note_colliders(&mut self) -> bool {
        let has = !self.collider_nodes().is_empty();
        std::mem::replace(&mut self.ui.has_colliders, has) != has
    }

    /// Whether the collision meshes are drawn as `display`: not while the
    /// toolbar's Colliders tile hides them, nor while they are drawn the other way.
    fn shown_as(&self, display: ColliderDisplay) -> bool {
        self.ui.show_colliders && self.ui.colliders.display == display
    }

    /// The mesh nodes whose surfaces are not drawn or picked (sorted,
    /// deduplicated): the ones hidden in the Outliner, and the collision meshes
    /// unless they are shown shaded.
    pub(crate) fn surface_hidden_nodes(&mut self) -> Vec<u32> {
        let mut hidden = self.ui.hidden_mesh_nodes();
        if !self.shown_as(ColliderDisplay::Shaded) {
            hidden.extend_from_slice(self.collider_nodes());
            hidden.sort_unstable();
            hidden.dedup();
        }
        hidden
    }

    /// The collision meshes drawn as their edges (sorted): all of them while
    /// they are shown as wireframe, but the ones the Outliner hides.
    pub(crate) fn wire_mesh_nodes(&mut self) -> Vec<u32> {
        if !self.shown_as(ColliderDisplay::Wireframe) {
            return Vec::new();
        }
        let hidden = self.ui.hidden_mesh_nodes();
        self.collider_nodes()
            .iter()
            .copied()
            .filter(|node| hidden.binary_search(node).is_err())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use review_model::{ModelData, SceneNode};

    use super::*;
    use crate::scene::Scene;

    /// A model with one part for each of `names`.
    fn scene_of(names: &[&str]) -> Scene {
        let named = |&name: &&str| SceneNode {
            name: name.to_owned(),
            ..SceneNode::default()
        };
        Scene::showing(ModelData {
            nodes: names.iter().map(named).collect(),
            ..ModelData::default()
        })
    }

    /// A viewer with a body, two collision meshes and a door on screen, in that
    /// order.
    fn viewer() -> App {
        App {
            scene: scene_of(&["Body", "UCX_Body_01", "UBX_Body", "Door"]),
            ..App::default()
        }
    }

    /// The toolbar's Colliders tile follows the names as well as the model.
    #[test]
    fn the_tile_is_there_while_a_part_matches() {
        let mut app = viewer();
        assert!(app.note_colliders() && app.ui.has_colliders);
        assert!(!app.note_colliders(), "nothing changed");

        app.ui.colliders.names = vec!["*_hull".to_owned()];
        assert!(app.note_colliders() && !app.ui.has_colliders);
        app.ui.colliders.names = vec!["Do*".to_owned()];
        assert!(app.note_colliders());
        assert_eq!(app.collider_nodes(), [3]);

        app.scene = scene_of(&["Body"]);
        assert!(app.note_colliders() && !app.ui.has_colliders);
    }

    /// Collision meshes hide the model they stand around, so they are shaded, and
    /// clicked, only when that was asked for. The Outliner's eye goes before the
    /// panel either way.
    #[test]
    fn colliders_are_drawn_the_way_the_panel_says() {
        let mut app = viewer();
        app.ui.hidden_meshes.extend([0, 2]);
        let mut drawn = |tile, display| {
            app.ui.show_colliders = tile;
            app.ui.colliders.display = display;
            (app.surface_hidden_nodes(), app.wire_mesh_nodes())
        };
        assert_eq!(
            drawn(true, ColliderDisplay::Wireframe),
            (vec![0, 1, 2], vec![1])
        );
        assert_eq!(drawn(true, ColliderDisplay::Shaded), (vec![0, 2], vec![]));
        for display in [ColliderDisplay::Wireframe, ColliderDisplay::Shaded] {
            assert_eq!(drawn(false, display), (vec![0, 1, 2], vec![]));
        }
    }
}
