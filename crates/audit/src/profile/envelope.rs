//! Saving and loading a profile as JSON.
//!
//! The file is a versioned envelope rather than a bare [`AuditProfile`], the
//! same shape as an Opt preset, so a profile written by another build is
//! *rejected with an explanation* instead of silently half-understood.
//!
//! Version 2 holds the profile as a plain map of rule settings, the same shape
//! as a category's `defaults` in Asset Check's rules (rules format 3, Lookout's
//! `docs/FORMAT.md`), with the built-in set it started from:
//!
//! ```json
//! {"version": 2, "generator": "3D Review audit v0.12.0", "name": "Studio props",
//!  "set": "unity",
//!  "defaults": {"skin.influences": {"severity": "error", "params": {"max": 4}}, ...}}
//! ```
//!
//! Version 1 files (the old Asset Check rules files' envelope) aren't read.
//!
//! File IO lives with the caller (`app` owns the file dialogs and the config
//! dir); this module only converts between a profile and a string.

use asset_rules::rules::{EffectiveSetting, SettingSeverity};
use serde_json::{Map, Value, json};

use super::{AuditProfile, Engine, ParamValue, RuleConfig, config, default_config};
use crate::AuditError;
use crate::rule::RuleId;

/// Envelope version this build writes and is willing to read.
pub const PROFILE_VERSION: u32 = 2;

/// Conventional file extension for a saved profile.
pub const PROFILE_EXTENSION: &str = "json";

/// Serialize `profile` as a pretty-printed profile document: every rule's
/// setting, in rule order.
pub fn to_json(profile: &AuditProfile) -> Result<String, AuditError> {
    let defaults: Map<String, Value> = RuleId::ALL
        .iter()
        .map(|&rule| (rule.as_str().to_owned(), setting_json(&profile.rule(rule))))
        .collect();
    let document = json!({
        "version": PROFILE_VERSION,
        "generator": format!("{} audit v{}", env!("REVIEW_PRODUCT"), env!("REVIEW_VERSION")),
        "name": profile.name,
        "set": profile.base.as_str(),
        "defaults": defaults,
    });
    serde_json::to_string_pretty(&document).map_err(|error| AuditError::Profile(error.to_string()))
}

/// A rule's settings as a category's defaults write them: Off when it's off.
fn setting_json(config: &RuleConfig) -> Value {
    let mut setting = Map::new();
    let severity = if config.enabled {
        serde_json::to_value(config.severity).unwrap_or(Value::Null)
    } else {
        json!(SettingSeverity::Off.as_str())
    };
    setting.insert("severity".into(), severity);
    if !config.params.is_empty() {
        let params: Map<String, Value> = config
            .params
            .iter()
            .map(|(key, value)| (key.clone(), param_json(value)))
            .collect();
        setting.insert("params".into(), Value::Object(params));
    }
    if let Some(note) = &config.note {
        setting.insert("note".into(), json!(note));
    }
    Value::Object(setting)
}

fn param_json(value: &ParamValue) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// Parse a profile document. Each rule's setting is read as asset-rules reads a
/// category's defaults for every checker (`Rule::settings`): a parameter left
/// out, or given a value the rule can't take, is the catalog's; a rule the file
/// doesn't list is the set's default. Rules this build doesn't have are passed
/// over; [`problems`] lists them, and everything else passed over.
pub fn from_json(json: &str) -> Result<AuditProfile, AuditError> {
    let document: Value =
        serde_json::from_str(json).map_err(|error| AuditError::Profile(error.to_string()))?;
    let version = document
        .get("version")
        .and_then(Value::as_u64)
        .and_then(|version| u32::try_from(version).ok())
        .unwrap_or(0);
    if version != PROFILE_VERSION {
        return Err(AuditError::ProfileVersion {
            found: version,
            supported: PROFILE_VERSION,
        });
    }
    let base = document
        .get("set")
        .and_then(Value::as_str)
        .and_then(|set| {
            Engine::ALL
                .into_iter()
                .find(|engine| engine.as_str() == set)
        })
        .unwrap_or(Engine::Generic);
    let defaults = document.get("defaults").and_then(Value::as_object);
    let rules = RuleId::ALL
        .into_iter()
        .map(|rule| {
            let setting = defaults
                .and_then(|defaults| defaults.get(rule.as_str()))
                .and_then(|entry| effective(rule, base, entry));
            let config = match setting {
                Some(setting) => config(rule, &rule.rule().settings(Some(&setting)), base),
                None => default_config(base, rule),
            };
            (rule, config)
        })
        .collect();
    let mut profile = AuditProfile {
        name: document
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        base,
        rules,
    };
    profile.sanitize();
    Ok(profile)
}

/// One rule's entry as an effective setting, over the set's default for what
/// it leaves out. `None` for an entry that isn't an object.
fn effective(rule: RuleId, base: Engine, entry: &Value) -> Option<EffectiveSetting> {
    let entry = entry.as_object()?;
    let defaults = rule.rule().defaults(Some(base.as_str()));
    let severity = entry
        .get("severity")
        .and_then(Value::as_str)
        .and_then(SettingSeverity::parse)
        .unwrap_or(defaults.severity);
    let mut params: Vec<(String, Value)> = defaults.params.into_iter().collect();
    for (key, value) in entry
        .get("params")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        params.retain(|(k, _)| k != key);
        params.push((key.clone(), value.clone()));
    }
    Some(EffectiveSetting {
        severity,
        params,
        note: entry.get("note").and_then(Value::as_str).map(str::to_owned),
    })
}

/// What a profile document sets that [`from_json`] passes over, read strictly
/// against the catalog: a rule this build doesn't have, a severity it doesn't
/// know, a parameter it doesn't have or a value of the wrong kind or out of
/// range. One line each, as `<where>: <what>`; empty for a document with
/// nothing passed over, or one that isn't JSON (which `from_json` refuses).
pub fn problems(json: &str) -> Vec<String> {
    let Ok(document) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (id, entry) in document
        .get("defaults")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        let at = format!("defaults.{id}");
        let Some(rule) = RuleId::from_wire(id).map(RuleId::rule) else {
            out.push(format!("{at}: review3d-cli has no rule \"{id}\""));
            continue;
        };
        if let Some(severity) = entry.get("severity")
            && severity.as_str().and_then(SettingSeverity::parse).is_none()
        {
            out.push(format!(
                "{at}: severity {severity} isn't off, info, warning or error"
            ));
        }
        for (key, value) in entry
            .get("params")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            match rule.param(key) {
                None => out.push(format!("{at}: \"{key}\" isn't a parameter of this rule")),
                Some(param) => {
                    if let Err(why) = param.check_value(value, false) {
                        out.push(format!("{at}.params.{key}: {why}"));
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::ParamValue;
    use crate::rule::Severity;

    #[test]
    fn a_profile_round_trips() {
        let mut profile = AuditProfile::builtin(Engine::Unreal);
        profile.name = "Studio props".to_owned();
        let config = profile.rules.get_mut(&RuleId::Influences).unwrap();
        config.severity = Severity::Error;
        config.params.insert("max".into(), ParamValue::Number(6.0));
        let json = to_json(&profile).unwrap();
        assert!(
            json.contains("\"skin.influences\""),
            "rules key on wire ids"
        );
        assert!(json.contains("\"set\": \"unreal\""), "{json}");
        assert_eq!(from_json(&json).unwrap(), profile);
    }

    #[test]
    fn another_version_is_rejected_with_both_numbers() {
        for found in [1, 99] {
            let json = format!(r#"{{"version": {found}, "set": "unity"}}"#);
            match from_json(&json) {
                Err(AuditError::ProfileVersion {
                    found: was,
                    supported,
                }) => {
                    assert_eq!((was, supported), (found, PROFILE_VERSION));
                }
                other => panic!("expected a version error, got {other:?}"),
            }
        }
    }

    /// A rule written by hand says what it changes and no more: what it leaves
    /// out is the set's.
    #[test]
    fn a_rule_written_by_hand_needs_only_what_it_changes() {
        let json = r#"{"version": 2, "set": "unity", "defaults": {
            "geometry.triangle_budget": {"severity": "error",
                "params": {"max_per_object": 5000}, "note": "Quest budget for props."},
            "skin.influences": {"params": {"max": 2}},
            "geometry.ngons": {"severity": "off"}
        }}"#;
        let profile = from_json(json).unwrap();
        let unity = AuditProfile::builtin(Engine::Unity);

        let budget = profile.rule(RuleId::TriangleBudget);
        assert!(budget.enabled);
        assert_eq!(budget.severity, Severity::Error);
        assert_eq!(budget.number("max_per_object"), Some(5000.0));
        assert_eq!(
            budget.number("max_total"),
            unity.rule(RuleId::TriangleBudget).number("max_total"),
            "a parameter left out is the set's"
        );
        assert_eq!(budget.note.as_deref(), Some("Quest budget for props."));

        let influences = profile.rule(RuleId::Influences);
        assert_eq!(influences.enabled, unity.rule(RuleId::Influences).enabled);
        assert_eq!(influences.severity, unity.rule(RuleId::Influences).severity);
        assert_eq!(influences.number("max"), Some(2.0));

        assert!(!profile.rule(RuleId::Ngons).enabled);
        assert_eq!(
            profile.rule(RuleId::Ngons).severity,
            unity.rule(RuleId::Ngons).severity,
            "a rule turned off keeps the severity it gets when turned on"
        );
    }

    #[test]
    fn a_profile_with_no_set_is_generic() {
        let json = r#"{"version": 2, "name": "models/prop", "defaults": {}}"#;
        let profile = from_json(json).unwrap();
        assert_eq!(profile.base, Engine::Generic);
        assert!(profile.is_builtin());
    }

    /// A note is written by hand; the profile editor shows none of it, so it
    /// has to come through the editor's load - edit - save untouched.
    #[test]
    fn a_hand_written_note_survives_a_re_save() {
        let json = r#"{"version": 2, "name": "Props", "set": "unity", "defaults": {
            "geometry.triangle_budget": {"severity": "error",
                "params": {"max_per_object": 5000, "max_total": 20000},
                "note": "  Quest budget for props.  "},
            "skin.influences": {"severity": "warning", "note": "   "}
        }}"#;
        let mut profile = from_json(json).unwrap();
        let budget = profile.rule(RuleId::TriangleBudget);
        assert_eq!(budget.note.as_deref(), Some("Quest budget for props."));
        assert_eq!(profile.rule(RuleId::Influences).note, None, "a blank note");
        assert_eq!(profile.rule(RuleId::Ngons).note, None, "a rule left out");

        // What the editor does: change a value in place, then save.
        let config = profile.rules.get_mut(&RuleId::TriangleBudget).unwrap();
        config.severity = Severity::Warning;
        let saved = to_json(&profile).unwrap();
        assert!(
            saved.contains("\"note\": \"Quest budget for props.\""),
            "{saved}"
        );
        assert_eq!(
            saved.matches("\"note\"").count(),
            1,
            "no empty notes written"
        );
        assert_eq!(from_json(&saved).unwrap(), profile);
    }

    /// A note explains a rule; it changes nothing it finds.
    #[test]
    fn a_note_changes_neither_the_finding_key_nor_the_digest() {
        let plain = AuditProfile::builtin(Engine::Unity);
        let mut noted = plain.clone();
        let config = noted.rules.get_mut(&RuleId::TriangleBudget).unwrap();
        config.note = Some("Quest budget for props.".to_owned());
        assert_eq!(
            noted.rule(RuleId::TriangleBudget).finding_key(),
            plain.rule(RuleId::TriangleBudget).finding_key()
        );
        assert_eq!(noted.digest(), plain.digest());
    }

    #[test]
    fn unknown_rules_are_skipped_and_missing_ones_filled() {
        let json = r#"{"version": 2, "name": "x", "set": "unity", "defaults": {
            "geometry.from_the_future": {"severity": "error"},
            "skin.influences": {"severity": "error", "params": {"max": 2}}
        }}"#;
        let profile = from_json(json).unwrap();
        assert_eq!(profile.rules.len(), RuleId::ALL.len());
        assert_eq!(profile.rule(RuleId::Influences).number("max"), Some(2.0));
        assert_eq!(
            profile.rule(RuleId::Ngons),
            AuditProfile::builtin(Engine::Unity).rule(RuleId::Ngons)
        );
        let problems = problems(json);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("geometry.from_the_future"));
    }
}
