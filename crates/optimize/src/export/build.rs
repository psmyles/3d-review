//! The orchestrator: one `SceneData` out of a LOD chain and its capture.
//!
//! Call order is load-bearing. Every property must be written before any curve
//! binds to it, so nodes, attributes, materials, textures, channels and layers
//! are built first and the animation last.

use review_model::hierarchy::is_synthetic;
use review_model::{ModelData, SourceExtras};

use crate::OptError;
use crate::notice::ExportNote;
use crate::process::ProcessedLod;
use crate::stack::{ExportOptions, HierarchyMode};

use super::*;

/// Build the payload for one output file. `generated` is whether the export
/// as a whole writes a generated chain (several levels, in this file or across
/// several), which is what replaces the source's own lower LOD levels.
pub(crate) fn build_scene(
    lods: &[ProcessedLod],
    generated: bool,
    source: &ModelData,
    extras: Option<&SourceExtras>,
    options: &ExportOptions,
    report: &mut ExportReport,
) -> Result<SceneData, OptError> {
    let mut scene = SceneData::new(UnitScale::from_source(source.stats.source_unit_meters));

    if let Some(extras) = extras {
        build_settings(&mut scene, extras);
        let texture_map = build_textures(&mut scene, extras, report);
        build_materials_from_extras(&mut scene, source, extras, &texture_map);
        scene.texture_map = texture_map;
    } else {
        build_materials_from_viewer(&mut scene, source);
    }

    // Whether more than one level shares this file decides whether every level's
    // meshes carry a `_LOD<n>` suffix, level 0's included — that is how an engine
    // reads the siblings as one LOD group.
    let suffix_levels = lods.len() > 1;

    // The importer's own nodes stay behind: the written file has a root of its
    // own, and a reader makes its own scale helpers.
    let mut tree = NodeTree::new(
        source,
        options.hierarchy,
        suffix_levels,
        generated,
        |index| is_synthetic(source, extras, index),
    );
    if let Some(extras) = extras
        && options.hierarchy == HierarchyMode::Rebuild
    {
        build_poses(&mut scene, &tree, extras, report);
    }
    let deforms = source.skin.is_some() || source.morph.is_some();
    if deforms && options.hierarchy == HierarchyMode::FlatBaked {
        report.notes.push(ExportNote::DeformNotWrittenFlat);
    }

    for lod in lods {
        let groups = group_by_node(&lod.model);
        for group in groups {
            let node = tree.mesh_node(group.source_node, lod.level);
            let mut mesh = build_mesh(
                &lod.model,
                &lod.carry,
                &group,
                node as i32,
                suffix_levels.then_some(lod.level),
                options.hierarchy,
                source,
                extras,
                scene.unit,
            );
            if let Some(part) = group
                .source_node
                .zip(extras)
                .and_then(|(index, extras)| extras.mesh_of_node(index as u32))
            {
                mesh.props = scene.push_props(&part.props);
            } else if let Some(gltf) = gltf_node(source, group.source_node) {
                mesh.props = scene.push_props(&user_props(gltf.mesh_extras.as_deref()));
            }
            if options.hierarchy == HierarchyMode::Rebuild {
                build_deform(
                    &mut scene, &mut mesh, &tree, lod, &group, source, extras, report,
                );
            }
            report.triangle_count += mesh.triangle_count;
            scene.meshes.push(mesh);
        }
    }

    if let Some(extras) = extras
        && options.hierarchy == HierarchyMode::Rebuild
    {
        build_display_layers(&mut scene, &tree, extras);
        build_selection_sets(&mut scene, &tree, source, extras, report);
        build_animation(&mut scene, &tree, extras, report);
    } else if extras.is_some_and(|extras| !extras.animations.is_empty()) {
        report.notes.push(ExportNote::AnimationNotWrittenFlat);
    }
    build_nodes(&mut scene, &tree, source, extras, report);

    scene.mesh_count_into(report);
    if scene.meshes.is_empty() {
        return Err(OptError::EmptyMesh);
    }
    Ok(scene)
}
