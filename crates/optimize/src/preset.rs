//! Saving and loading an operation stack as JSON.
//!
//! The file is a versioned envelope rather than a bare [`OptStack`] so a stack
//! written by a future build can be *rejected with an explanation* instead of
//! silently deserializing into something half-understood.
//!
//! File IO lives with the caller (`app` owns the file dialogs); this module
//! only converts between a stack and a string.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::OptError;
use crate::stack::{NodeOverride, OpInstance, OpKind, OptStack, StackRepairs, UnknownSetting};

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
/// [`from_json_with_repairs`] also says what had to be removed, and which of the
/// file's operations and settings this version does not have.
pub fn from_json(json: &str) -> Result<OptStack, OptError> {
    from_json_with_repairs(json).map(|(stack, _)| stack)
}

/// [`from_json`], with what the load left out so the caller can say so.
pub fn from_json_with_repairs(json: &str) -> Result<(OptStack, StackRepairs), OptError> {
    let unreadable = |error: serde_json::Error| OptError::Preset(error.to_string());
    let mut document: Value = serde_json::from_str(json).map_err(unreadable)?;
    let unknown_operations = drop_unknown_operations(&mut document);
    // From the text wherever it can be: its errors say which line they are on.
    let preset: Preset = if unknown_operations.is_empty() {
        serde_json::from_str(json).map_err(unreadable)?
    } else {
        Preset::deserialize(&document).map_err(unreadable)?
    };

    if preset.version > PRESET_VERSION {
        return Err(OptError::PresetVersion {
            found: preset.version,
            supported: PRESET_VERSION,
        });
    }

    let mut stack = preset.stack;
    stack.reassign_ids();
    let mut repairs = stack.enforce_rules();
    stack.prune_overrides();
    stack.sanitize();
    repairs.unknown_operations = unknown_operations;
    repairs.unknown_settings = unknown_settings(document);
    Ok((stack, repairs))
}

/// Take the operations this version does not have out of a preset, with the
/// per-object settings given for them, and name each.
///
/// One of them would otherwise fail the whole file, and every other operation in it
/// along with it.
fn drop_unknown_operations(document: &mut Value) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut sift = |ops: Option<&mut Value>| {
        let Some(Value::Array(ops)) = ops else {
            return;
        };
        ops.retain(|op| match op.get("kind").and_then(operation_name) {
            Some(name) if !is_operation(name) => {
                if !found.iter().any(|known| known == name) {
                    found.push(name.to_owned());
                }
                false
            }
            _ => true,
        });
    };
    sift(document.pointer_mut("/stack/ops"));
    if let Some(Value::Array(overrides)) = document.pointer_mut("/stack/overrides") {
        for entry in overrides {
            sift(entry.get_mut("ops"));
        }
    }
    found
}

/// What a preset calls the operation `kind` is: a bare word for one without
/// settings, else the one name its settings are under.
fn operation_name(kind: &Value) -> Option<&str> {
    match kind {
        Value::String(name) => Some(name),
        Value::Object(settings) if settings.len() == 1 => {
            settings.keys().next().map(String::as_str)
        }
        _ => None,
    }
}

/// Whether this version has an operation called `name`. Asked of the reader, which
/// knows older spellings too: given the name with no settings, it takes offence at the
/// name only when it does not know it.
fn is_operation(name: &str) -> bool {
    match OpKind::deserialize(Value::from(name)) {
        Ok(_) => true,
        Err(error) => !error.to_string().starts_with("unknown variant"),
    }
}

/// The settings of a preset that reading it passed over.
///
/// Read an operation at a time, so a long list of per-object settings costs what
/// it holds and no more.
fn unknown_settings(mut document: Value) -> Vec<UnknownSetting> {
    let mut take_list = |place: &str| match document.pointer_mut(place) {
        Some(Value::Array(items)) => std::mem::take(items),
        _ => Vec::new(),
    };
    let mut ops = take_list("/stack/ops");
    let mut overrides = take_list("/stack/overrides");
    for entry in &mut overrides {
        if let Some(Value::Array(items)) = entry.get_mut("ops") {
            ops.append(items);
        }
    }

    let mut found: Vec<UnknownSetting> = Vec::new();
    let mut note = |op: Option<OpKind>, names: Vec<String>| {
        for name in names {
            let known = |setting: &UnknownSetting| {
                setting.name == name
                    && setting.op.as_ref().map(std::mem::discriminant)
                        == op.as_ref().map(std::mem::discriminant)
            };
            if !found.iter().any(known) {
                found.push(UnknownSetting {
                    op: op.clone(),
                    name,
                });
            }
        }
    };
    note(None, unread::<Preset>(document));
    for op in ops {
        let kind = OpInstance::deserialize(&op).ok().map(|op| op.kind);
        note(kind, unread::<OpInstance>(op));
    }
    for entry in overrides {
        note(None, unread::<NodeOverride>(entry));
    }
    found
}

/// The names in `given` that reading it as a `T` ignores.
///
/// Found by trying: each value is replaced in turn, and a name nobody reads takes
/// anything. What a `T` has cannot be asked for instead, since a name can also be
/// an older spelling, which is read and never written.
fn unread<T: DeserializeOwned>(mut given: Value) -> Vec<String> {
    fn search<T: DeserializeOwned>(whole: &mut Value, at: &str, names: &mut Vec<String>) {
        let keys: Vec<String> = match whole.pointer(at) {
            Some(Value::Object(fields)) => fields
                .keys()
                .map(|key| key.replace('~', "~0").replace('/', "~1"))
                .collect(),
            Some(Value::Array(items)) => (0..items.len()).map(|at| at.to_string()).collect(),
            _ => return,
        };
        for key in keys {
            let place = format!("{at}/{key}");
            let mut accepts = |instead: Value| {
                let Some(kept) = whole
                    .pointer_mut(&place)
                    .map(|slot| std::mem::replace(slot, instead))
                else {
                    return false;
                };
                let read = T::deserialize(&*whole).is_ok();
                if let Some(slot) = whole.pointer_mut(&place) {
                    *slot = kept;
                }
                read
            };
            // No setting is both a word and a fraction.
            if accepts(json!("")) && accepts(json!(-0.5)) {
                names.push(readable(&place));
            } else {
                search::<T>(whole, &place, names);
            }
        }
    }
    let mut names = Vec::new();
    search::<T>(&mut given, "", &mut names);
    names
}

/// A place in an operation as its setting's name: without the wire name of the
/// operation in front, or which entry of a list it is.
fn readable(place: &str) -> String {
    let place = place.strip_prefix("/kind/").map_or(place, |settings| {
        settings.split_once('/').map_or("", |(_, name)| name)
    });
    place
        .split('/')
        .filter(|step| !step.is_empty() && step.parse::<usize>().is_err())
        .map(|step| step.replace("~1", "/").replace("~0", "~"))
        .collect::<Vec<_>>()
        .join(".")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stack::{
        AoQuality, AoTarget, BakeAoParams, LodParams, NormalMode, NormalParams, OpKind,
        ReduceParams, SeamSource, SimplifyAlgorithm, TargetMode, WeldParams,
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

    /// A Remesh saved before rebuilt surfaces could generate their normals keeps
    /// projecting them, so it reproduces what it always did.
    #[test]
    fn older_rebuilds_keep_projecting_their_normals() {
        let json = r#"{
            "version": 1,
            "stack": { "ops": [
                { "id": 1, "enabled": true, "kind": { "Remesh": { "ratio": 0.5 } } }
            ] }
        }"#;
        let loaded = from_json(json).expect("an older preset still parses");
        let OpKind::Remesh(remesh) = &loaded.ops[0].kind else {
            panic!("a Remesh: {:?}", loaded.ops[0].kind);
        };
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

    /// The same for every number of every operation, however far out: none comes
    /// back as it was written.
    #[test]
    fn no_setting_of_any_operation_keeps_a_number_out_of_range() {
        fn numbers(value: &mut Value, path: &str, each: &mut impl FnMut(&str, &mut Value)) {
            match value {
                Value::Number(_) => each(path, value),
                Value::Array(items) => {
                    for item in items {
                        numbers(item, path, each);
                    }
                }
                Value::Object(fields) => {
                    for (name, field) in fields {
                        numbers(field, &format!("{path}.{name}"), each);
                    }
                }
                Value::Null | Value::Bool(_) | Value::String(_) => {}
            }
        }

        let mut stack = OptStack::default();
        for make in OpKind::ALL {
            stack.push_op(make());
        }
        for op in &mut stack.ops {
            match &mut op.kind {
                OpKind::Reduce(ReduceParams { simplify, .. })
                | OpKind::SimplifyLod(LodParams { simplify, .. }) => {
                    simplify.limits.max_volume_change = Some(0.1);
                    simplify.limits.max_distance = Some(0.1);
                }
                OpKind::Unwrap(params) => {
                    params.reference_set = Some(0);
                    params.seams = SeamSource::UvSetU(0);
                }
                _ => {}
            }
        }
        let preset: Value = serde_json::from_str(&to_json(&stack).expect("serializes"))
            .expect("what it writes is JSON");

        for far in [1.0e30, -1.0e30] {
            let mut written = preset.clone();
            let mut changed = 0;
            for op in written["stack"]["ops"].as_array_mut().expect("a list") {
                numbers(&mut op["kind"], "", &mut |_, number| {
                    *number = if number.is_f64() {
                        json!(far)
                    } else {
                        json!(u32::MAX)
                    };
                    changed += 1;
                });
            }
            assert!(changed > 40, "only {changed} numbers were found");

            let loaded = from_json(&written.to_string()).expect("a preset loads");
            let mut read: Value =
                serde_json::from_str(&to_json(&loaded).expect("serializes")).expect("JSON");
            for op in read["stack"]["ops"].as_array_mut().expect("a list") {
                numbers(&mut op["kind"], "", &mut |path, number| {
                    let value = number.as_f64().expect("a number");
                    assert!(
                        value.abs() < 1.0e9,
                        "{path} came back as {value}, which the Inspector cannot set"
                    );
                });
            }
        }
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
                overrides_dropped: 1,
                ..StackRepairs::default()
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

    /// An operation that was removed, or is newer than this version, is left out and
    /// named; the rest of the stack loads as it was saved, whatever it was above or
    /// below, and nothing is said of the settings it had.
    #[test]
    fn an_operation_this_version_does_not_have_is_left_out_and_named() {
        let json = r#"{
            "version": 1,
            "stack": {
                "ops": [
                    { "id": 1, "enabled": true, "kind": "FilterTriangles" },
                    { "id": 2, "enabled": true, "kind": { "Shrinkwrap": {
                        "method": "Winding", "resolution": 64
                    } } },
                    { "id": 3, "enabled": true, "kind": { "Reduce": { "target_ratio": 0.4 } } },
                    { "id": 4, "enabled": true, "kind": "Sparkle" }
                ],
                "overrides": [{ "node": 2, "ops": [
                    { "id": 2, "enabled": true, "kind": { "Shrinkwrap": { "resolution": 96 } } },
                    { "id": 3, "enabled": true, "kind": { "Reduce": { "target_ratio": 0.8 } } }
                ] }]
            }
        }"#;
        let (stack, repairs) = from_json_with_repairs(json).expect("the rest loads");
        assert_eq!(
            repairs,
            StackRepairs {
                unknown_operations: vec!["Shrinkwrap".to_owned(), "Sparkle".to_owned()],
                ..StackRepairs::default()
            }
        );
        let [filter, reduce] = &stack.ops[..] else {
            panic!("two are left: {:?}", stack.ops);
        };
        assert_eq!(filter.kind, OpKind::FilterTriangles);
        assert!(matches!(&reduce.kind, OpKind::Reduce(kept) if kept.target.target_ratio == 0.4));
        let [own] = &stack.overrides[0].ops[..] else {
            panic!("the object keeps its Reduce: {:?}", stack.overrides);
        };
        assert_eq!(own.id, reduce.id);

        // A mistake in an operation there is, is still a mistake, and says where.
        let wrong = r#"{ "version": 1, "stack": { "ops": [
            { "id": 1, "enabled": true, "kind": { "Remesh": { "topology": "Hexagons" } } }
        ] } }"#;
        let error = from_json(wrong).expect_err("not a topology").to_string();
        assert!(
            error.contains("Hexagons") && error.contains("line 2"),
            "{error}"
        );
    }

    /// A misspelt setting, or one from a newer version, still loads, and the load
    /// names each: beside the operations, on one, in a group of its settings, in a
    /// list of them, and on a single object.
    #[test]
    fn settings_this_version_does_not_know_are_named() {
        let json = r#"{
            "version": 1,
            "author": "me",
            "stack": {
                "ops": [
                    { "id": 1, "enabled": true, "muted": true, "kind": { "Reduce": {
                        "ratoi": 0.1, "target_ratio": 0.5,
                        "limits": { "max_volume": 0.1, "max_distance": 0.02 }
                    } } },
                    { "id": 2, "enabled": true, "kind": { "SimplifyLod": {
                        "levels": [{ "ratio": 0.5 }, { "ratio": 0.25, "target_ratio": 0.25 }]
                    } } },
                    { "id": 3, "enabled": true, "kind": "VertexCache" }
                ],
                "overrides": [{ "node": 2, "nmae": "wheel", "ops": [
                    { "id": 1, "enabled": true, "kind": { "Reduce": { "ratoi": 0.2, "a/b~c": [1] } } }
                ] }],
                "export": { "format": "Ascii", "axis": "z" }
            }
        }"#;
        let (stack, repairs) = from_json_with_repairs(json).expect("a preset loads");
        assert_eq!(stack.ops.len(), 3);
        let OpKind::Reduce(reduce) = &stack.ops[0].kind else {
            panic!("a Reduce");
        };
        assert_eq!(reduce.target.target_ratio, 0.5, "the rest is read");
        assert_eq!(reduce.simplify.limits.max_distance, Some(0.02));

        let named: Vec<(&str, &str)> = repairs
            .unknown_settings
            .iter()
            .map(|setting| {
                let op = match &setting.op {
                    Some(OpKind::Reduce(_)) => "Reduce",
                    Some(OpKind::SimplifyLod(_)) => "SimplifyLod",
                    None => "",
                    other => panic!("nothing is wrong with {other:?}"),
                };
                (op, setting.name.as_str())
            })
            .collect();
        assert_eq!(
            named,
            [
                ("", "author"),
                ("", "stack.export.axis"),
                ("Reduce", "limits.max_volume"),
                ("Reduce", "ratoi"),
                ("Reduce", "muted"),
                ("SimplifyLod", "levels.ratio"),
                ("Reduce", "a/b~c"),
                ("", "nmae"),
            ]
        );
    }

    /// Nothing this version writes is unknown to it, whatever the operation, nor
    /// any older spelling it still answers to.
    #[test]
    fn settings_this_version_knows_are_not_named() {
        let mut stack = OptStack::default();
        for make in OpKind::ALL {
            let id = stack.push_op(make());
            let op = stack.op(id).expect("just added").clone();
            stack.node_override_mut(3).ops.push(op);
        }
        stack.node_override_mut(4).exclude = true;
        let (_, repairs) =
            from_json_with_repairs(&to_json(&stack).expect("serializes")).expect("parses");
        assert!(repairs.is_empty(), "{repairs:?}");

        let older = r#"{ "version": 1, "stack": { "ops": [
            { "id": 1, "enabled": true, "kind": { "Unwrap": {
                "split_at_reference_seams": true, "island_stretch_limit": 0.4
            } } },
            { "id": 2, "enabled": true, "kind": { "Remesh": { "topology": "PureQuads" } } }
        ] } }"#;
        let (_, repairs) = from_json_with_repairs(older).expect("parses");
        assert!(repairs.is_empty(), "{repairs:?}");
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
