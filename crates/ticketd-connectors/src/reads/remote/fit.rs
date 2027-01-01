//! Whether a tool the service changed still takes every request ticketd writes
//! for it. Only the inputs ticketd sends count, so a tool a person reviewed
//! survives new wording and options ticketd never fills in. Anything this
//! module cannot read with certainty is a difference.

use serde_json::{Map, Value};

use crate::reads::Input;

const MAX_DEPTH: usize = 24;
/// Words for people, not rules.
const WORDING: [&str; 6] = [
    "title",
    "description",
    "examples",
    "$comment",
    "default",
    "deprecated",
];
/// Keywords that hold a map from a name to a schema.
const SCHEMA_MAPS: [&str; 5] = [
    "properties",
    "patternProperties",
    "$defs",
    "definitions",
    "dependentSchemas",
];
/// Keywords that hold a schema or a list of them.
const SCHEMAS: [&str; 16] = [
    "items",
    "additionalProperties",
    "additionalItems",
    "contains",
    "propertyNames",
    "not",
    "if",
    "then",
    "else",
    "unevaluatedItems",
    "unevaluatedProperties",
    "contentSchema",
    "allOf",
    "anyOf",
    "oneOf",
    "prefixItems",
];
/// Definitions matter only where an input that ticketd sends reaches them.
const DEFINITIONS: [&str; 2] = ["$defs", "definitions"];
/// References whose target depends on the place they are used from.
const DYNAMIC: [&str; 2] = ["$dynamicRef", "$recursiveRef"];

/// The saved input rules against the live ones, for the requests ticketd sends.
pub(super) fn input_fits(saved: &Value, live: &Value, sent: &[Input]) -> bool {
    let requests: Vec<Value> = sent.iter().cloned().map(Value::Object).collect();
    let Some(first) = sent.first() else {
        return false;
    };
    // An input every request carries may become required without turning the tool off.
    let always: Vec<&str> = first
        .keys()
        .map(String::as_str)
        .filter(|key| sent.iter().all(|request| request.contains_key(*key)))
        .collect();
    let sent: Vec<&Value> = requests.iter().collect();
    Position {
        saved: (saved, saved),
        live: (live, live),
    }
    .same(&sent, &always, 0)
}

/// The saved output rules against the live ones. Added fields and new wording
/// are fine. A field that went, or whose rules changed, is not.
pub(super) fn output_fits(saved: Option<&Value>, live: Option<&Map<String, Value>>) -> bool {
    match (saved, live) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(saved), Some(live)) => {
            let live = Value::Object(live.clone());
            covers((saved, saved), (&live, &live), 0)
        }
    }
}

/// A schema and the whole document it sits in, for `$ref`.
type Side<'a> = (&'a Value, &'a Value);

struct Position<'a> {
    saved: Side<'a>,
    live: Side<'a>,
}

impl Position<'_> {
    fn same(&self, sent: &[&Value], always: &[&str], depth: usize) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let (Some(saved), Some(live)) = (
            resolve(self.saved.0, self.saved.1),
            resolve(self.live.0, self.live.1),
        ) else {
            return false;
        };
        if let (Value::Object(saved), Value::Object(live)) = (&saved, &live) {
            if !sent.is_empty() && sent.iter().all(|value| value.is_object()) {
                return self.object(saved, live, sent, always, depth);
            }
            if !sent.is_empty()
                && sent.iter().all(|value| value.is_array())
                && !saved.get("items").is_some_and(Value::is_array)
                && !live.get("items").is_some_and(Value::is_array)
            {
                return self.array(saved, live, sent, depth);
            }
        }
        equal((&saved, self.saved.1), (&live, self.live.1))
    }

    fn object(
        &self,
        saved: &Map<String, Value>,
        live: &Map<String, Value>,
        sent: &[&Value],
        always: &[&str],
        depth: usize,
    ) -> bool {
        if !same_but(
            saved,
            self.saved.1,
            live,
            self.live.1,
            &["properties", "required"],
        ) {
            return false;
        }
        let required = |map: &Map<String, Value>| -> Option<Vec<String>> {
            match map.get("required") {
                None => Some(Vec::new()),
                Some(Value::Array(names)) => names
                    .iter()
                    .map(|name| name.as_str().map(str::to_owned))
                    .collect(),
                Some(_) => None,
            }
        };
        let (Some(saved_required), Some(live_required)) = (required(saved), required(live)) else {
            return false;
        };
        if live_required
            .iter()
            .any(|name| !saved_required.contains(name) && !always.contains(&name.as_str()))
        {
            return false;
        }
        let mut keys: Vec<&String> = sent
            .iter()
            .filter_map(|value| value.as_object())
            .flat_map(Map::keys)
            .collect();
        keys.sort();
        keys.dedup();
        keys.into_iter().all(|key| {
            let (Some(saved_rule), Some(live_rule)) = (property(saved, key), property(live, key))
            else {
                return false;
            };
            let values: Vec<&Value> = sent.iter().filter_map(|value| value.get(key)).collect();
            Position {
                saved: (&saved_rule, self.saved.1),
                live: (&live_rule, self.live.1),
            }
            .same(&values, &[], depth + 1)
        })
    }

    fn array(
        &self,
        saved: &Map<String, Value>,
        live: &Map<String, Value>,
        sent: &[&Value],
        depth: usize,
    ) -> bool {
        if !same_but(saved, self.saved.1, live, self.live.1, &["items"]) {
            return false;
        }
        let items =
            |map: &Map<String, Value>| map.get("items").cloned().unwrap_or(Value::Bool(true));
        let elements: Vec<&Value> = sent
            .iter()
            .filter_map(|value| value.as_array())
            .flatten()
            .collect();
        Position {
            saved: (&items(saved), self.saved.1),
            live: (&items(live), self.live.1),
        }
        .same(&elements, &[], depth + 1)
    }
}

/// What the schema says about one field: its own rule, else the rule for any
/// other field. `None` when the field is not allowed at all.
fn property(schema: &Map<String, Value>, key: &str) -> Option<Value> {
    let rule = schema
        .get("properties")
        .and_then(Value::as_object)
        .and_then(|properties| properties.get(key))
        .or_else(|| schema.get("additionalProperties"))
        .cloned()
        .unwrap_or(Value::Bool(true));
    (rule != Value::Bool(false)).then_some(rule)
}

fn covers(saved: Side<'_>, live: Side<'_>, depth: usize) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    let (Some(saved_rule), Some(live_rule)) = (resolve(saved.0, saved.1), resolve(live.0, live.1))
    else {
        return false;
    };
    let (Value::Object(saved_map), Value::Object(live_map)) = (&saved_rule, &live_rule) else {
        return equal((&saved_rule, saved.1), (&live_rule, live.1));
    };
    let kept = ["properties", "required", "additionalProperties", "items"];
    if !same_but(saved_map, saved.1, live_map, live.1, &kept) {
        return false;
    }
    if let Some(bound) = saved_map.get("additionalProperties") {
        let same = live_map
            .get("additionalProperties")
            .is_some_and(|other| equal((bound, saved.1), (other, live.1)));
        if !same {
            return false;
        }
    }
    let names = |map: &Map<String, Value>| -> Option<Vec<String>> {
        match map.get("required") {
            None => Some(Vec::new()),
            Some(Value::Array(names)) => names
                .iter()
                .map(|name| name.as_str().map(str::to_owned))
                .collect(),
            Some(_) => None,
        }
    };
    let (Some(saved_required), Some(live_required)) = (names(saved_map), names(live_map)) else {
        return false;
    };
    if saved_required
        .iter()
        .any(|name| !live_required.contains(name))
    {
        return false;
    }
    if let Some(properties) = saved_map.get("properties") {
        let Some(properties) = properties.as_object() else {
            return false;
        };
        let live_properties = live_map.get("properties").and_then(Value::as_object);
        for (name, rule) in properties {
            let Some(other) = live_properties.and_then(|live| live.get(name)) else {
                return false;
            };
            if !covers((rule, saved.1), (other, live.1), depth + 1) {
                return false;
            }
        }
    }
    match (saved_map.get("items"), live_map.get("items")) {
        (None, _) => true,
        (Some(items), Some(other)) if !items.is_array() && !other.is_array() => {
            covers((items, saved.1), (other, live.1), depth + 1)
        }
        (Some(items), Some(other)) => equal((items, saved.1), (other, live.1)),
        (Some(_), None) => false,
    }
}

/// The same rules once wording is ignored. What cannot be read is not the same.
fn equal(saved: Side<'_>, live: Side<'_>) -> bool {
    if let (Some(saved), Some(live)) = (whole(saved.0, saved.1), whole(live.0, live.1)) {
        return saved == live;
    }
    // A definition that refers to itself cannot be laid out flat. Then the
    // schema and every definition of both documents must match, which only
    // covers a reference that points into a definition.
    only_definitions(saved.1)
        && only_definitions(live.1)
        && plain(saved.0) == plain(live.0)
        && definitions(saved.1) == definitions(live.1)
}

/// Whether every reference in the document points into `$defs` or `definitions`.
fn only_definitions(value: &Value) -> bool {
    match value {
        Value::Object(map) => map.iter().all(|(key, value)| match (key.as_str(), value) {
            ("$dynamicRef" | "$recursiveRef", _) => false,
            ("$ref", Value::String(reference)) => DEFINITIONS
                .iter()
                .any(|name| reference.starts_with(&format!("#/{name}/"))),
            _ => only_definitions(value),
        }),
        Value::Array(items) => items.iter().all(only_definitions),
        _ => true,
    }
}

fn definitions(root: &Value) -> Value {
    plain(&Value::Object(
        DEFINITIONS
            .iter()
            .filter_map(|key| Some(((*key).to_owned(), root.get(*key)?.clone())))
            .collect(),
    ))
}

/// The same, leaving out the keywords the caller compares itself.
fn same_but(
    saved: &Map<String, Value>,
    saved_root: &Value,
    live: &Map<String, Value>,
    live_root: &Value,
    left_out: &[&str],
) -> bool {
    let rest = |map: &Map<String, Value>| {
        Value::Object(
            map.iter()
                .filter(|(key, _)| !left_out.contains(&key.as_str()))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        )
    };
    equal((&rest(saved), saved_root), (&rest(live), live_root))
}

/// The schema with its own `$ref` followed, so its keywords can be read.
fn resolve(schema: &Value, root: &Value) -> Option<Value> {
    let mut current = schema.clone();
    for _ in 0..MAX_DEPTH {
        let Value::Object(map) = &current else {
            return Some(current);
        };
        if DYNAMIC.iter().any(|key| map.contains_key(*key)) {
            return None;
        }
        let Some(reference) = map.get("$ref") else {
            return Some(current);
        };
        let Value::Object(mut merged) = target(reference.as_str()?, root)?.clone() else {
            return None;
        };
        for (key, value) in map {
            if key == "$ref" {
                continue;
            }
            // Both the reference and its neighbour apply. Merging could not say so.
            if merged.contains_key(key) && !WORDING.contains(&key.as_str()) {
                return None;
            }
            merged.insert(key.clone(), value.clone());
        }
        current = Value::Object(merged);
    }
    None
}

fn target<'a>(reference: &str, root: &'a Value) -> Option<&'a Value> {
    let pointer = reference.strip_prefix('#')?;
    if !(pointer.is_empty() || pointer.starts_with('/')) {
        return None;
    }
    root.pointer(pointer)
}

/// Every rule in the schema, with each `$ref` replaced by what it points to and
/// the wording taken out. `None` for a reference that cannot be followed.
fn whole(schema: &Value, root: &Value) -> Option<Value> {
    inline(schema, root, 0).map(|inlined| plain(&inlined))
}

fn inline(schema: &Value, root: &Value, depth: usize) -> Option<Value> {
    if depth > MAX_DEPTH {
        return None;
    }
    let Value::Object(map) = schema else {
        return Some(schema.clone());
    };
    // What these point to depends on where the schema is used. Not laid out flat.
    if DYNAMIC.iter().any(|key| map.contains_key(*key)) {
        return None;
    }
    let mut out = match map.get("$ref") {
        Some(reference) => {
            let followed = inline(target(reference.as_str()?, root)?, root, depth + 1)?;
            let Value::Object(followed) = followed else {
                return None;
            };
            followed
        }
        None => Map::new(),
    };
    for (key, value) in map {
        if key == "$ref" || DEFINITIONS.contains(&key.as_str()) {
            continue;
        }
        if out.contains_key(key) && !WORDING.contains(&key.as_str()) {
            return None;
        }
        let value = if SCHEMA_MAPS.contains(&key.as_str()) {
            match value {
                Value::Object(rules) => Value::Object(
                    rules
                        .iter()
                        .map(|(name, rule)| Some((name.clone(), inline(rule, root, depth + 1)?)))
                        .collect::<Option<_>>()?,
                ),
                other => other.clone(),
            }
        } else if SCHEMAS.contains(&key.as_str()) {
            match value {
                Value::Array(rules) => Value::Array(
                    rules
                        .iter()
                        .map(|rule| inline(rule, root, depth + 1))
                        .collect::<Option<_>>()?,
                ),
                other => inline(other, root, depth + 1)?,
            }
        } else {
            value.clone()
        };
        out.insert(key.clone(), value);
    }
    for key in DEFINITIONS {
        out.remove(key);
    }
    Some(Value::Object(out))
}

fn plain(schema: &Value) -> Value {
    let Value::Object(map) = schema else {
        return schema.clone();
    };
    Value::Object(
        map.iter()
            .filter(|(key, _)| !WORDING.contains(&key.as_str()))
            .map(|(key, value)| {
                let value = if SCHEMA_MAPS.contains(&key.as_str()) {
                    match value {
                        Value::Object(rules) => Value::Object(
                            rules
                                .iter()
                                .map(|(name, rule)| (name.clone(), plain(rule)))
                                .collect(),
                        ),
                        other => other.clone(),
                    }
                } else if SCHEMAS.contains(&key.as_str()) {
                    match value {
                        Value::Array(rules) => Value::Array(rules.iter().map(plain).collect()),
                        other => plain(other),
                    }
                } else {
                    value.clone()
                };
                (key.clone(), value)
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests;
