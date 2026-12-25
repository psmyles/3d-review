//! A glTF's custom properties (its `extras`) as FBX user properties.
//!
//! `extras` may be any JSON, and is in practice an object whose members are the
//! properties an artist gave the part in Blender. Each member becomes one
//! property, of the FBX type Blender's own FBX export gives the same value. What
//! FBX has no type for (a list, an object, a number too large) goes out as the
//! JSON it was, so nothing of it is lost.

use std::collections::BTreeMap;

use review_model::extras::{Prop, PropFlags, PropType};
use serde_json::Value;
use serde_json::value::RawValue;

/// `RVO_FLAG_CUSTOM` in `export_bridge.c`: a property that FBX's own of the same
/// name must not be taken for.
const CUSTOM: u32 = 0x8000_0000;

/// The user properties `extras` stands for, by name.
pub(crate) fn user_props(extras: Option<&str>) -> Vec<Prop> {
    let Some(extras) = extras else {
        return Vec::new();
    };
    match serde_json::from_str::<BTreeMap<String, Box<RawValue>>>(extras) {
        Ok(members) => members
            .into_iter()
            .map(|(name, value)| user_prop(name, value.get()))
            .collect(),
        // Not an object: the one value there is, under the name glTF gives it.
        Err(_) => vec![user_prop("extras".to_owned(), extras)],
    }
}

fn user_prop(name: String, json: &str) -> Prop {
    let mut prop = Prop {
        name,
        kind: PropType::Text,
        flags: PropFlags(PropFlags::USER_DEFINED | CUSTOM),
        value_int: 0,
        value_real: [0.0; 4],
        value_str: String::new(),
        value_blob: Vec::new(),
    };
    match serde_json::from_str(json).unwrap_or(Value::Null) {
        Value::Bool(value) => {
            prop.kind = PropType::Boolean;
            prop.value_int = i64::from(value);
        }
        Value::String(text) => prop.value_str = text,
        value => {
            if let Some(whole) = value.as_i64().filter(|&whole| fits_i32(whole)) {
                prop.kind = PropType::Integer;
                prop.value_int = whole;
            } else if let Some(real) = as_real(&value) {
                prop.kind = PropType::Number;
                prop.value_real[0] = real;
            } else if let Some([x, y, z]) = as_vector(&value) {
                prop.kind = PropType::Vector;
                prop.value_real = [x, y, z, 0.0];
            } else {
                prop.value_str = json.to_owned();
            }
        }
    }
    prop
}

/// FBX's integer property is 32 bits wide.
fn fits_i32(value: i64) -> bool {
    i32::try_from(value).is_ok()
}

/// The number `value` is, when an `f64` holds it exactly.
fn as_real(value: &Value) -> Option<f64> {
    /// The largest whole numbers with an `f64` each.
    const EXACT: u64 = 1 << 53;
    let whole = value.as_i64().map(i64::unsigned_abs).or(value.as_u64());
    value
        .as_f64()
        .filter(|_| whole.is_none_or(|whole| whole <= EXACT))
}

fn as_vector(value: &Value) -> Option<[f64; 3]> {
    let [x, y, z] = value.as_array()?.as_slice() else {
        return None;
    };
    Some([as_real(x)?, as_real(y)?, as_real(z)?])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every property of `extras`, as its name and the value it carries.
    fn listed(extras: &str) -> Vec<String> {
        user_props(Some(extras))
            .iter()
            .map(|prop| {
                assert!(prop.user_defined());
                let value = match prop.kind {
                    PropType::Boolean => format!("bool {}", prop.value_int != 0),
                    PropType::Integer => format!("int {}", prop.value_int),
                    PropType::Number => format!("real {}", prop.value_real[0]),
                    PropType::Vector => format!("vector {:?}", &prop.value_real[..3]),
                    PropType::Text => format!("text {}", prop.value_str),
                    other => panic!("{} is a {other:?}", prop.name),
                };
                format!("{} = {value}", prop.name)
            })
            .collect()
    }

    #[test]
    fn each_value_takes_the_fbx_type_it_has_one_for() {
        assert_eq!(
            listed(
                r#"{ "part": "weapon", "lod": 2, "hp": 40.0, "locked": true,
                     "aim": [0, 0.5, -1], "score": 0.9209926312659023 }"#
            ),
            [
                "aim = vector [0.0, 0.5, -1.0]",
                "hp = real 40",
                "locked = bool true",
                "lod = int 2",
                "part = text weapon",
                "score = real 0.9209926312659023"
            ]
        );
    }

    #[test]
    fn what_fbx_has_no_type_for_goes_out_as_its_json() {
        assert_eq!(
            listed(
                r#"{ "limits": [-45,45], "tags": ["a", "b"], "none": null,
                     "nested": {"b": 1, "a": 2}, "big": 9007199254740993,
                     "wide": 4294967296 }"#
            ),
            [
                "big = text 9007199254740993",
                "limits = text [-45,45]",
                r#"nested = text {"b": 1, "a": 2}"#,
                "none = text null",
                r#"tags = text ["a", "b"]"#,
                "wide = real 4294967296"
            ]
        );
    }

    #[test]
    fn extras_that_are_no_object_are_one_property() {
        assert_eq!(listed(r#""a note""#), ["extras = text a note"]);
        assert_eq!(listed("[1, 2]"), ["extras = text [1, 2]"]);
        assert!(user_props(None).is_empty());
    }
}
