//! Changes to a tablet's settings.
//!
//! The app applies a partial settings object and leaves the rest alone, so
//! the server keeps only the changes the tablet has not confirmed yet.

use serde_json::{Map, Value};

/// The groups of the app's settings object.
const GROUPS: [&str; 4] = ["general", "display", "security", "advanced"];
/// The secret settings the app accepts. It never reports the PIN back.
const SECRETS: [&str; 4] = ["pin", "mqttPassword", "restApiKey", "httpBasicAuthPassword"];

/// Joins `change` into `base`. Objects are joined, anything else replaced.
pub fn merge(base: &mut Map<String, Value>, change: Map<String, Value>) {
    for (key, value) in change {
        match (base.get_mut(&key), value) {
            (Some(Value::Object(old)), Value::Object(new)) => merge(old, new),
            (_, value) => {
                base.insert(key, value);
            }
        }
    }
}

/// Checks a change. With `reported`, the settings the tablet runs with, a
/// setting it does not know or of another type is refused: the app would
/// ignore the first without a word, and misread the second.
pub fn check(change: &Map<String, Value>, reported: Option<&Value>) -> Result<(), String> {
    for (group, value) in change {
        if !GROUPS.contains(&group.as_str()) {
            return Err(format!(
                "unknown settings group \"{group}\"; known: {}",
                GROUPS.join(", ")
            ));
        }
        if !value.is_object() {
            return Err(format!("\"{group}\" must be an object"));
        }
    }
    no_nulls(change, "")?;
    match reported {
        Some(Value::Object(known)) => compare(change, known, ""),
        _ => Ok(()),
    }
}

fn no_nulls(change: &Map<String, Value>, path: &str) -> Result<(), String> {
    for (key, value) in change {
        let path = join(path, key);
        match value {
            // The one setting where the app gives `null` a meaning: no limit.
            Value::Null if path != "general.printOrigins" => {
                return Err(format!("\"{path}\" is null, which the app ignores"));
            }
            Value::Object(inner) => no_nulls(inner, &path)?,
            _ => {}
        }
    }
    Ok(())
}

fn compare(
    change: &Map<String, Value>,
    known: &Map<String, Value>,
    path: &str,
) -> Result<(), String> {
    for (key, value) in change {
        let path = join(path, key);
        match (known.get(key), value) {
            (None, _) => return Err(format!("the tablet has no setting \"{path}\"")),
            (Some(Value::Object(known)), Value::Object(value)) if !known.is_empty() => {
                compare(value, known, &path)?;
            }
            (Some(Value::Null), _) | (_, Value::Null) => {}
            (Some(old), new) if kind(old) != kind(new) => {
                return Err(format!(
                    "\"{path}\" is a {} on the tablet, not a {}",
                    kind(old),
                    kind(new)
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

pub fn check_secrets(secrets: &Map<String, Value>) -> Result<(), String> {
    for (key, value) in secrets {
        if !SECRETS.contains(&key.as_str()) {
            return Err(format!(
                "unknown secret \"{key}\"; known: {}",
                SECRETS.join(", ")
            ));
        }
        let Some(text) = value.as_str() else {
            return Err(format!("the secret \"{key}\" must be text"));
        };
        let digits = text.bytes().all(|b| b.is_ascii_digit());
        if key == "pin" && !(digits && (4..=6).contains(&text.len())) {
            return Err("the PIN must be 4 to 6 digits".into());
        }
    }
    Ok(())
}

fn join(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "true/false value",
        Value::Number(_) => "number",
        Value::String(_) => "text",
        Value::Array(_) => "list",
        Value::Object(_) => "object",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn object(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn merge_joins_objects_and_replaces_the_rest() {
        let mut base = object(json!({"general": {"url": "a", "list": [1, 2]}}));
        merge(
            &mut base,
            object(json!({"general": {"list": [3]}, "display": {"x": 1}})),
        );
        assert_eq!(
            Value::Object(base),
            json!({"general": {"url": "a", "list": [3]}, "display": {"x": 1}})
        );
    }

    #[test]
    fn check_finds_what_the_app_would_ignore_or_misread() {
        let known = json!({"general": {"url": "", "autoReload": false, "printOrigins": null}});
        let try_it = |change| check(&object(change), Some(&known));
        assert!(try_it(json!({"general": {"url": "https://a.example"}})).is_ok());
        assert!(try_it(json!({"general": {"printOrigins": ["x"]}})).is_ok());
        assert!(try_it(json!({"general": {"printOrigins": null}})).is_ok());
        assert!(try_it(json!({"general": {"ulr": "x"}})).is_err());
        assert!(try_it(json!({"general": {"autoReload": "true"}})).is_err());
        assert!(try_it(json!({"general": {"url": null}})).is_err());
        assert!(try_it(json!({"general": "x"})).is_err());
        assert!(try_it(json!({"url": "x"})).is_err());
        // Before the first heartbeat only the groups can be checked.
        assert!(check(&object(json!({"general": {"ulr": "x"}})), None).is_ok());
    }

    #[test]
    fn secrets_are_known_names_and_the_pin_is_digits() {
        let try_it = |secrets| check_secrets(&object(secrets));
        assert!(try_it(json!({"pin": "2468", "mqttPassword": ""})).is_ok());
        for bad in ["123", "1234567", "12a4", ""] {
            assert!(try_it(json!({ "pin": bad })).is_err(), "{bad}");
        }
        assert!(try_it(json!({"password": "x"})).is_err());
        assert!(try_it(json!({"pin": 2468})).is_err());
    }
}
