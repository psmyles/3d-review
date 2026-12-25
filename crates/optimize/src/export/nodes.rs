//! What each node of a written FBX carries: where it sits, what it is, and the
//! properties the file gave it.
//!
//! With the capture that is all the file declared, its properties defining the
//! transform. Without it (a glTF source, which has none, or an export made
//! before it landed) it is the transform the viewer has, a glTF's custom
//! properties, and a bone or a plain empty: a light's or a camera's own settings
//! are only in the capture.
//!
//! The unit factor is applied **once**, at the top of the hierarchy: a computed
//! top node is worked out against a root frame rather than the identity, so the
//! factor lands in that node's scale and the whole subtree rides it. Applying it
//! to each local value instead double-counts, which cancels in the positions and
//! destroys the normals.

use std::collections::HashMap;
use std::ffi::CString;

use glam::{Mat4, Quat, Vec3};
use review_model::extras::{AttributeKind, NodeExtras, Synthetic};
use review_model::{LocalTransform, ModelData, NodeKind, SourceExtras};

use crate::notice::ExportNote;
use crate::stack::HierarchyMode;

use super::*;

/// The `RVO_ATTRIB_*` kind for a captured attribute.
fn attribute_code(kind: AttributeKind) -> u32 {
    match kind {
        AttributeKind::Bone => ATTRIB_BONE,
        AttributeKind::Light => ATTRIB_LIGHT,
        AttributeKind::Camera => ATTRIB_CAMERA,
        AttributeKind::Empty => ATTRIB_NULL,
        AttributeKind::LodGroup => ATTRIB_LOD_GROUP,
        // A mesh attribute is the geometry itself; anything else has no writer.
        _ => ATTRIB_NONE,
    }
}

/// The `RVO_ATTRIB_*` kind for a node with no capture. A light or a camera
/// written as one would have its settings made up, so it is an empty.
fn plain_attribute_code(kind: NodeKind) -> u32 {
    match kind {
        NodeKind::Bone => ATTRIB_BONE,
        NodeKind::Empty | NodeKind::Light | NodeKind::Camera => ATTRIB_NULL,
        NodeKind::Mesh | NodeKind::Other => ATTRIB_NONE,
    }
}

/// Fill `scene.nodes` with every node of `tree`, in its order.
pub(crate) fn build_nodes(
    scene: &mut SceneData,
    tree: &NodeTree,
    source: &ModelData,
    extras: Option<&SourceExtras>,
    report: &mut ExportReport,
) {
    if tree.looped() {
        report.notes.push(ExportNote::ParentChainLooped);
    }
    let helpers = extras.map(|extras| scale_helpers(source, extras));
    for node in tree.nodes() {
        let parent = node.parent.map_or(NO_PARENT, |parent| parent as i32);
        let authored = node.source.and_then(|index| extras?.nodes.get(index));
        let data = match node.source {
            Some(index) if tree.hierarchy() == HierarchyMode::Rebuild => match authored {
                Some(authored) => {
                    let helper = helpers.as_ref().and_then(|of| of.get(&index).copied());
                    authored_node(scene, &node.name, parent, authored, helper)
                }
                None => NodeData {
                    name: c_string(&node.name, "Node"),
                    parent,
                    local: Some(computed_local(
                        scene.unit, tree, node, index, source, report,
                    )),
                    props: scene.push_props(&user_props(gltf_extras(source, node.source))),
                    attribute_kind: plain_attribute_code(source.nodes[index].kind),
                    ..NodeData::default()
                },
            },
            // Flat, or a model without nodes: the geometry is in world space,
            // and of the node's own properties only the artist's still apply.
            _ => {
                let props = match authored {
                    Some(authored) => {
                        scene.push_props(authored.props.iter().filter(|prop| prop.user_defined()))
                    }
                    None => scene.push_props(&user_props(gltf_extras(source, node.source))),
                };
                NodeData {
                    name: c_string(&node.name, "Mesh"),
                    parent,
                    local: Some(LocalTransform::IDENTITY),
                    props,
                    ..NodeData::default()
                }
            }
        };
        scene.nodes.push(data);
    }
}

/// The custom properties the glTF gave node `index`.
fn gltf_extras(source: &ModelData, index: Option<usize>) -> Option<&str> {
    gltf_node(source, index)?.extras.as_deref()
}

/// Source node -> the scale helper ufbx put below it, when it needed one.
fn scale_helpers<'a>(
    source: &ModelData,
    extras: &'a SourceExtras,
) -> HashMap<usize, &'a NodeExtras> {
    extras
        .nodes
        .iter()
        .zip(&source.nodes)
        .filter(|(authored, _)| authored.synthetic == Synthetic::ScaleHelper)
        .filter_map(|(authored, node)| Some((node.parent?, authored)))
        .collect()
}

/// A node written from what the file declared for it.
///
/// A node whose children do not inherit its scale the usual way is read as two:
/// ufbx moves its scale, its geometric transform and its attribute to a helper
/// below it. The helper is not written, since a reader makes its own from the
/// node's `InheritType`, so what it holds goes back on the node.
fn authored_node(
    scene: &mut SceneData,
    name: &str,
    parent: i32,
    authored: &NodeExtras,
    helper: Option<&NodeExtras>,
) -> NodeData {
    let moved = helper.map_or(&[][..], |helper| &helper.props);
    let props = scene.push_props(authored.props.iter().map(|prop| {
        moved
            .iter()
            .find(|moved| moved.name == prop.name)
            .unwrap_or(prop)
    }));
    let attribute = authored
        .attribute
        .as_ref()
        .or_else(|| helper?.attribute.as_ref());
    let (attribute_kind, attribute_name, attribute_props) = match attribute {
        Some(attribute) => (
            attribute_code(attribute.kind),
            c_string_or_empty(&attribute.name),
            scene.push_props(&attribute.props),
        ),
        None => (ATTRIB_NONE, CString::default(), PropRange::default()),
    };
    NodeData {
        name: c_string(name, "Node"),
        parent,
        local: None,
        props,
        attribute_kind,
        attribute_name,
        attribute_props,
    }
}

/// Where the node written from source node `index` sits under its parent.
fn computed_local(
    unit: UnitScale,
    tree: &NodeTree,
    node: &TreeNode,
    index: usize,
    source: &ModelData,
    report: &mut ExportReport,
) -> LocalTransform {
    let own = &source.nodes[index];
    let mut local = if source.gltf.is_some() {
        // The transform the file stored, in the metres it is in.
        own.rest_local
    } else {
        // The top of the tree hangs off the *written file's* root, whose unit is
        // the source's, not the metres import normalized everything to. Import
        // parks that normalization in the root it adds, which is not written.
        let parent_world = node
            .parent
            .and_then(|parent| tree.nodes()[parent].source)
            .map_or_else(
                || Mat4::from_scale(Vec3::splat(1.0 / unit.per_meter)),
                |parent| source.nodes[parent].transform,
            );
        // A parent with no inverse (a zero scale) leaves the node at its origin
        // rather than nowhere.
        let inverse = parent_world.inverse();
        let local = if inverse.is_finite() {
            inverse * own.transform
        } else {
            report.notes.push(ExportNote::NonInvertibleTransform {
                node: own.name.clone(),
            });
            own.transform
        };
        let (scale, rotation, translation) = local.to_scale_rotation_translation();
        LocalTransform {
            translation,
            rotation,
            scale,
        }
    };
    local.rotation = local.rotation.normalize();
    if !local.rotation.is_finite() {
        local.rotation = Quat::IDENTITY;
    }
    if !local.scale.is_finite() {
        local.scale = Vec3::ONE;
    }
    local
}
