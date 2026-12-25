//! Saving and loading an operation stack as JSON.
//!
//! The file is a versioned envelope rather than a bare [`OptStack`] so a stack
//! written by a future build can be *rejected with an explanation* instead of
//! silently deserializing into something half-understood.
//!
//! File IO lives with the caller (`app` owns the file dialogs); this module
//! only converts between a stack and a string.

use serde::{Deserialize, Serialize};

use crate::OptError;
use crate::stack::{OptStack, StackRepairs};

/// Envelope version this build writes and is willing to read.
pub const PRESET_VERSION: u32 = 1;

/// Conventional file extension for a saved stack.
pub const PRESET_EXTENSION: &str = "json";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Preset {
    version: u32,
    /// Free-text provenance, written for a human opening the file in an editor
    /// and ignored on load.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    generator: String,
    stack: OptStack,
}

/// Serialize `stack` as a pretty-printed preset document.
pub fn to_json(stack: &OptStack) -> Result<String, OptError> {
    let preset = Preset {
        version: PRESET_VERSION,
        generator: format!(
            "{} optimize v{}",
            env!("REVIEW_PRODUCT"),
            env!("REVIEW_VERSION")
        ),
        stack: stack.clone(),
    };
    serde_json::to_string_pretty(&preset).map_err(|error| OptError::Preset(error.to_string()))
}

/// Parse a preset document.
///
/// Operation ids are re-keyed from a fresh sequence on the way out: the loaded
/// stack replaces one whose ids the UI may still be holding, and a collision
/// would silently point a selection or an override at the wrong operation. The
/// file may have been edited by hand, so the stack is then held to the rules
/// the chrome keeps while building one ([`OptStack::enforce_rules`]: one LOD
/// operation, overrides that override only settings, one per object) and every
/// setting is clamped into the range the inspector offers
/// ([`OptStack::sanitize`]). Nothing a file can say makes this panic.
///
/// [`from_json_with_repairs`] also says what had to be removed.
pub fn from_json(json: &str) -> Result<OptStack, OptError> {
    from_json_with_repairs(json).map(|(stack, _)| stack)
}

/// [`from_json`], with what the load had to remove so the caller can say so.
pub fn from_json_with_repairs(json: &str) -> Result<(OptStack, StackRepairs), OptError> {
    let preset: Preset =
        serde_json::from_str(json).map_err(|error| OptError::Preset(error.to_string()))?;

    if preset.version > PRESET_VERSION {
        return Err(OptError::PresetVersion {
            found: preset.version,
            supported: PRESET_VERSION,
        });
    }

    let mut stack = preset.stack;
    stack.reassign_ids();
    let repairs = stack.enforce_rules();
    stack.prune_overrides();
    stack.sanitize();
    Ok((stack, repairs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stack::{
        AoQuality, AoTarget, BakeAoParams, LodParams, NormalMode, NormalParams, OpKind,
        ReduceParams, ShellTarget, SimplifyAlgorithm, TargetMode, WeldParams,
    };

    #[test]
    fn a_stack_round_trips() {
        let mut stack = OptStack::default();
        stack.push_op(OpKind::Weld(WeldParams {
            attribute_tolerance: 0.05,
            compare_normals: false,
            compare_uvs: true,
            compare_colors: true,
        }));
        stack.push_op(OpKind::SimplifyLod(LodParams::default()));
        stack.push_op(OpKind::Overdraw { threshold: 1.2 });
        stack.node_override_mut(2).exclude = true;
        stack.export.format = crate::stack::FbxFormat::Ascii;

        let json = to_json(&stack).expect("serializes");
        let loaded = from_json(&json).expect("parses");

        assert_eq!(loaded.ops.len(), stack.ops.len());
        assert_eq!(loaded.ops[0].kind, stack.ops[0].kind);
        assert_eq!(loaded.export, stack.export);
        assert_eq!(loaded.overrides, stack.overrides);
    }

    #[test]
    fn a_reduce_operation_round_trips() {
        let mut stack = OptStack::default();
        let mut reduce = ReduceParams::default();
        reduce.simplify.algorithm = SimplifyAlgorithm::Sloppy;
        reduce.target.target_ratio = 0.3;
        stack.push_op(OpKind::Reduce(reduce));

        let loaded = from_json(&to_json(&stack).expect("serializes")).expect("parses");
        assert_eq!(loaded.ops[0].kind, OpKind::Reduce(reduce));
    }

    #[test]
    fn a_bake_ao_operation_round_trips() {
        let mut stack = OptStack::default();
        let params = BakeAoParams {
            quality: AoQuality::Ultra,
            max_distance: 2.5,
            intensity: 1.5,
            target: AoTarget::MultiplyRgb,
            srgb: true,
            source: crate::stack::BakeSource::Original,
        };
        stack.push_op(OpKind::BakeAo(params));

        let json = to_json(&stack).expect("serializes");
        assert!(
            json.contains("\"BakeAo\""),
            "the wire name is pinned — renaming the variant breaks saved presets: {json}"
        );

        let loaded = from_json(&json).expect("parses");
        assert_eq!(loaded.ops[0].kind, OpKind::BakeAo(params));
    }

    /// The simplifier settings live in their own struct now but are flattened on
    /// the wire, so a preset written before that split still loads — and a new one
    /// still names them at the operation's top level.
    #[test]
    fn simplifier_settings_stay_flat_on_disk() {
        let json = r#"{
            "version": 1,
            "stack": {
                "ops": [{
                    "id": 7,
                    "enabled": true,
                    "kind": {
                        "SimplifyLod": {
                            "algorithm": "Sloppy",
                            "levels": [{ "target_ratio": 0.25, "target_error": 0.5 }]
                        }
                    }
                }]
            }
        }"#;

        let loaded = from_json(json).expect("an older preset still parses");
        let OpKind::SimplifyLod(params) = &loaded.ops[0].kind else {
            panic!(
                "the operation survives as a LOD op: {:?}",
                loaded.ops[0].kind
            );
        };
        assert_eq!(params.simplify.algorithm, SimplifyAlgorithm::Sloppy);
        assert_eq!(params.levels.len(), 1);
        assert_eq!(params.levels[0].target_ratio, 0.25);

        let written = to_json(&loaded).expect("serializes");
        assert!(
            written.contains("\"algorithm\""),
            "the settings are written at the operation's top level: {written}"
        );
    }

    /// A preset written before the v1.3 flags existed loads with them off, so it
    /// reproduces the mesh it always did; once set, they survive a round trip.
    #[test]
    fn the_newer_simplifier_flags_default_off_and_round_trip() {
        let json = r#"{
            "version": 1,
            "stack": { "ops": [{ "id": 1, "enabled": true, "kind": {
                "Reduce": { "algorithm": "WithAttributes", "flags": { "permissive": true } }
            } }] }
        }"#;
        let loaded = from_json(json).expect("an older preset still parses");
        let OpKind::Reduce(params) = &loaded.ops[0].kind else {
            panic!(
                "the operation survives as a Reduce: {:?}",
                loaded.ops[0].kind
            );
        };
        assert!(params.simplify.flags.permissive);
        assert!(!params.simplify.flags.preserve_folds);
        assert!(!params.simplify.flags.clamp_attribute_error);

        let mut stack = loaded.clone();
        if let OpKind::Reduce(params) = &mut stack.ops[0].kind {
            params.simplify.flags.preserve_folds = true;
            params.simplify.flags.clamp_attribute_error = true;
        }
        let reloaded = from_json(&to_json(&stack).expect("serializes")).expect("parses");
        assert_eq!(reloaded.ops[0].kind, stack.ops[0].kind);
    }

    /// A target saved before counts existed is still a share; a count is written
    /// beside the operation's other settings, flat, as `--reduce 1500t` and the
    /// Inspector both make it, and a count of zero is clamped to the one triangle
    /// the range allows.
    #[test]
    fn a_triangle_count_target_round_trips_and_older_targets_stay_shares() {
        let json = r#"{
            "version": 1,
            "stack": { "ops": [{ "id": 1, "enabled": true, "kind": {
                "Reduce": { "algorithm": "WithAttributes", "target_ratio": 0.25, "target_error": 0.5 }
            } }] }
        }"#;
        let loaded = from_json(json).expect("an older preset still parses");
        let OpKind::Reduce(params) = &loaded.ops[0].kind else {
            panic!("the operation survives as a Reduce");
        };
        assert_eq!(params.target.target_mode, TargetMode::Ratio);
        assert_eq!(params.target.target_ratio, 0.25);

        let counted = r#"{
            "version": 1,
            "stack": { "ops": [{ "id": 1, "enabled": true, "kind": {
                "Reduce": { "target_mode": "Triangles", "target_triangles": 1500 }
            } }, { "id": 2, "enabled": true, "kind": {
                "SimplifyLod": { "levels": [{ "target_mode": "Triangles", "target_triangles": 0 }] }
            } }] }
        }"#;
        let loaded = from_json(counted).expect("a count parses");
        let OpKind::Reduce(params) = &loaded.ops[0].kind else {
            panic!("the operation survives as a Reduce");
        };
        assert_eq!(params.target.target_mode, TargetMode::Triangles);
        assert_eq!(params.target.target_triangles, 1500);
        let OpKind::SimplifyLod(lods) = &loaded.ops[1].kind else {
            panic!("the chain survives as a chain");
        };
        assert_eq!(lods.levels[0].target_triangles, 1, "clamped into the range");

        let text = to_json(&loaded).expect("serializes");
        assert!(
            text.contains("\"target_triangles\": 1500"),
            "flat beside the rest: {text}"
        );
        let reloaded = from_json(&text).expect("parses");
        assert_eq!(reloaded.ops, loaded.ops);
    }

    /// The quality limits sit with the simplifier's other settings, off when a
    /// preset leaves them out; one past its range is brought into it, and one that
    /// is not a number is no limit.
    #[test]
    fn quality_limits_round_trip_and_are_clamped() {
        let json = r#"{
            "version": 1,
            "stack": { "ops": [{ "id": 1, "enabled": true, "kind": {
                "Reduce": { "limits": { "max_volume_change": 5.0, "max_distance": 0.02 } }
            } }, { "id": 2, "enabled": true, "kind": { "SimplifyLod": {} } }] }
        }"#;
        let loaded = from_json(json).expect("parses");
        let OpKind::Reduce(params) = &loaded.ops[0].kind else {
            panic!("a Reduce");
        };
        assert_eq!(
            params.simplify.limits.max_volume_change,
            Some(1.0),
            "clamped"
        );
        assert_eq!(params.simplify.limits.max_distance, Some(0.02));
        let OpKind::SimplifyLod(lods) = &loaded.ops[1].kind else {
            panic!("a chain");
        };
        assert!(
            !lods.simplify.limits.any(),
            "off when the preset leaves them out"
        );
        let reloaded = from_json(&to_json(&loaded).expect("serializes")).expect("parses");
        assert_eq!(reloaded.ops, loaded.ops);
    }

    /// A Remesh or Shrinkwrap saved before rebuilt surfaces could generate
    /// their normals keeps projecting them, so it reproduces what it always did.
    #[test]
    fn older_rebuilds_keep_projecting_their_normals() {
        let json = r#"{
            "version": 1,
            "stack": { "ops": [
                { "id": 1, "enabled": true, "kind": { "Shrinkwrap": { "resolution": 48 } } },
                { "id": 2, "enabled": true, "kind": { "Remesh": { "ratio": 0.5 } } }
            ] }
        }"#;
        let loaded = from_json(json).expect("an older preset still parses");
        let OpKind::Shrinkwrap(wrap) = &loaded.ops[0].kind else {
            panic!("a Shrinkwrap: {:?}", loaded.ops[0].kind);
        };
        let OpKind::Remesh(remesh) = &loaded.ops[1].kind else {
            panic!("a Remesh: {:?}", loaded.ops[1].kind);
        };
        assert_eq!(wrap.resolution, 48);
        assert_eq!(wrap.normals, NormalMode::Project);
        assert_eq!(remesh.normals, NormalMode::Project);

        let mut stack = loaded.clone();
        stack.push_op(OpKind::RecalculateNormals(NormalParams {
            crease_angle: 30.0,
            smoothing: 1.0,
            ..Default::default()
        }));
        let reloaded = from_json(&to_json(&stack).expect("serializes")).expect("parses");
        assert_eq!(
            reloaded.ops.last().map(|op| &op.kind),
            stack.ops.last().map(|op| &op.kind)
        );
    }

    /// Every preset names a target for the voxel method, whichever method it
    /// wraps with. One saved when that was the only method with a target keeps
    /// its distance-field shell whole, and its voxel one reduced as before.
    #[test]
    fn an_older_wraps_target_stays_with_the_voxel_method() {
        let wrap = |method: &str| {
            let json = format!(
                r#"{{ "version": 1, "stack": {{ "ops": [{{ "id": 1, "enabled": true, "kind": {{
                    "Shrinkwrap": {{ "method": "{method}", "resolution": 64, "voxel_target": "Ratio",
                        "voxel_ratio": 0.5, "voxel_triangles": 700, "voxel_regularize": true }}
                }} }}] }} }}"#
            );
            let loaded = from_json(&json).expect("an older preset still parses");
            let reloaded = from_json(&to_json(&loaded).expect("serializes")).expect("parses");
            assert_eq!(reloaded.ops, loaded.ops);
            match loaded.ops[0].kind {
                OpKind::Shrinkwrap(params) => params,
                ref other => panic!("a Shrinkwrap: {other:?}"),
            }
        };
        assert_eq!(wrap("Winding").target(), ShellTarget::Keep);
        let voxel = wrap("Voxel");
        assert_eq!(voxel.target(), ShellTarget::Ratio);
        assert_eq!(
            (voxel.target_ratio, voxel.target_triangles, voxel.regularize),
            (0.5, 700, true)
        );
    }

    #[test]
    fn loading_re_keys_operation_ids_and_their_overrides() {
        let mut stack = OptStack::default();
        // Push and remove so the surviving operation has a non-1 id, making a
        // failure to re-key visible.
        stack.push_op(OpKind::FilterTriangles);
        stack.push_op(OpKind::FilterTriangles);
        let id = stack.push_op(OpKind::VertexCache);
        stack.remove_op(1);
        stack
            .node_override_mut(0)
            .ops
            .push(crate::stack::OpInstance {
                id,
                enabled: true,
                kind: OpKind::VertexCache,
            });

        let loaded = from_json(&to_json(&stack).expect("serializes")).expect("parses");

        let new_id = loaded
            .ops
            .iter()
            .find(|op| op.kind == OpKind::VertexCache)
            .expect("the operation survives")
            .id;
        assert_eq!(
            loaded.overrides[0].ops[0].id, new_id,
            "an override follows its operation's new id"
        );
    }

    #[test]
    fn a_newer_preset_version_is_refused_with_both_numbers() {
        let json = r#"{"version": 99, "stack": {}}"#;
        match from_json(json) {
            Err(OptError::PresetVersion { found, supported }) => {
                assert_eq!(found, 99);
                assert_eq!(supported, PRESET_VERSION);
            }
            other => panic!("expected a version error, got {other:?}"),
        }
    }

    #[test]
    fn malformed_json_reports_a_preset_error() {
        assert!(matches!(from_json("not json"), Err(OptError::Preset(_))));
    }

    #[test]
    fn an_overrides_object_name_survives_the_round_trip() {
        let mut stack = OptStack::default();
        stack.node_override_mut(2).exclude = true;
        stack.stamp_node_names(&[
            review_model::SceneNode::default(),
            review_model::SceneNode::default(),
            review_model::SceneNode {
                name: "hero_prop".to_owned(),
                ..review_model::SceneNode::default()
            },
        ]);

        let loaded = from_json(&to_json(&stack).expect("serializes")).expect("parses");
        assert_eq!(
            loaded.overrides[0].name, "hero_prop",
            "the name is what rebinds the override to another model"
        );
    }

    #[test]
    fn an_override_written_before_object_names_still_loads() {
        // Exactly what a preset from an older build deserializes to: a `node`
        // index and no `name`. `#[serde(default)]` is what keeps it readable.
        let json = r#"{"version": 1, "stack": {"overrides": [{"node": 3, "exclude": true}]}}"#;
        let stack = from_json(json).expect("parses");
        assert_eq!(stack.overrides.len(), 1);
        assert_eq!(stack.overrides[0].node, 3);
        assert!(stack.overrides[0].name.is_empty());
    }

    #[test]
    fn a_minimal_document_loads_as_an_empty_stack() {
        // Every stack field carries `#[serde(default)]`, so a hand-written
        // preset need only name the version.
        let stack = from_json(r#"{"version": 1, "stack": {}}"#).expect("parses");
        assert!(stack.ops.is_empty());
        assert_eq!(stack.export, crate::stack::ExportOptions::default());
    }

    /// A preset is a file anyone can edit, and nothing past the loader checks
    /// what the inspector would have refused: every value comes back inside the
    /// inspector's own ranges.
    #[test]
    fn a_hand_edited_preset_is_clamped_into_the_inspectors_ranges() {
        use crate::stack::limits::*;
        use crate::stack::{LodLevel, RemeshParams};

        let mut stack = OptStack::default();
        stack.push_op(OpKind::SimplifyLod(LodParams {
            levels: vec![LodLevel::default(); 1000],
            ..LodParams::default()
        }));
        stack.push_op(OpKind::Remesh(RemeshParams {
            faces: u32::MAX,
            smooth_iterations: u32::MAX,
            ratio: 1.0e9,
            ..RemeshParams::default()
        }));
        stack.push_op(OpKind::Weld(WeldParams {
            attribute_tolerance: -3.0,
            ..WeldParams::default()
        }));
        // Edited in the text, as a hand would: an error limit fifty times the
        // mesh extent.
        let json = to_json(&stack)
            .expect("serializes")
            .replace("\"target_error\": 0.01", "\"target_error\": 50.0");

        let loaded = from_json(&json).expect("a preset loads");
        let OpKind::SimplifyLod(lod) = &loaded.ops[0].kind else {
            panic!("the LOD operation came back as something else");
        };
        assert_eq!(lod.levels.len(), MAX_LOD_LEVELS);
        assert!(
            lod.levels
                .iter()
                .all(|level| level.target_error <= LOD_ERROR_MAX)
        );
        let OpKind::Remesh(remesh) = &loaded.ops[1].kind else {
            panic!("the remesh came back as something else");
        };
        assert_eq!(remesh.faces, REMESH_FACES_MAX);
        assert_eq!(remesh.smooth_iterations, REMESH_SMOOTH_MAX);
        assert_eq!(remesh.ratio, REMESH_RATIO_MAX);
        let OpKind::Weld(weld) = &loaded.ops[2].kind else {
            panic!("the weld came back as something else");
        };
        assert_eq!(weld.attribute_tolerance, WELD_TOLERANCE_MIN);
    }

    /// Edited by hand: an override that holds a Weld in the slot of a vertex
    /// cache reorder, and a second LOD operation. Loaded as written, the first
    /// welded that object; both come back repaired, and the load says so.
    #[test]
    fn a_hand_edited_preset_is_held_to_the_stacks_rules() {
        let json = r#"{
            "version": 1,
            "stack": {
                "ops": [
                    { "id": 4, "enabled": true, "kind": "VertexCache" },
                    { "id": 5, "enabled": true, "kind": { "SimplifyLod": {} } },
                    { "id": 6, "enabled": true, "kind": { "SimplifyLod": {} } }
                ],
                "overrides": [{
                    "node": 2,
                    "ops": [{ "id": 4, "enabled": true, "kind": { "Weld": {} } }]
                }]
            }
        }"#;
        let (stack, repairs) = from_json_with_repairs(json).expect("a preset loads");
        assert_eq!(
            repairs,
            StackRepairs {
                lods_removed: 1,
                overrides_dropped: 1
            }
        );
        assert_eq!(stack.ops.len(), 2);
        assert!(
            stack.overrides.is_empty(),
            "the mismatched override is gone, and nothing is left of its entry: {:?}",
            stack.overrides
        );
        assert_eq!(from_json(json).expect("loads").ops, stack.ops);
    }

    #[test]
    fn a_setting_that_is_not_a_number_falls_back_to_its_default() {
        use crate::stack::limits::fit;
        let mut value = f32::NAN;
        fit(&mut value, 0.0, 1.0, 0.25);
        assert_eq!(value, 0.25);
        let mut value = f32::INFINITY;
        fit(&mut value, 0.0, 1.0, 0.25);
        assert_eq!(value, 1.0);
    }
}
