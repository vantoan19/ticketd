//! Finds the links, folders, addresses and keys that perhaps only a template's maker should
//! have, and takes out the ones nobody asked to keep.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    ops::Range,
    sync::LazyLock,
};

use regex::Regex;
use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{MapAccess, SeqAccess, Visitor},
    ser::{SerializeMap, SerializeSeq},
};

use super::{Template, TemplateError};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrivateKind {
    Key,
    Link,
    Address,
    Folder,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivateText {
    pub kind: PrivateKind,
    // As a person reads it, without the editor's backslashes. Give it back to keep it.
    pub text: String,
    // The parts of the template that hold it, such as "Agent guide" or "Bug Fixing / Fixing".
    pub places: Vec<String>,
}

/// In the order they win when two would overlap at the same place. A group named
/// `it` limits the find to that part.
static PATTERNS: LazyLock<Vec<(PrivateKind, Regex)>> = LazyLock::new(|| {
    [
        (
            PrivateKind::Key,
            r"-----BEGIN [A-Z ]*PRIVATE KEY-----(?s:.*?)(?:-----END [A-Z ]*PRIVATE KEY-----|\z)",
        ),
        (
            PrivateKind::Key,
            r"\b(?:(?:sk|pk|rk)[-_][A-Za-z0-9_-]{8,}|gh[pousr]_[A-Za-z0-9]{16,}|github_pat_\w{20,}|glpat-[A-Za-z0-9_-]{16,}|xox[abposr]-[A-Za-z0-9-]{8,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{30,}|npm_[A-Za-z0-9]{30,}|eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]+)",
        ),
        (
            PrivateKind::Key,
            r#"(?i)(?:password|passwd|secret|token|api[_-]?key|access[_-]?key)["']?\s*[:=]\s*["']?(?P<it>[^\s"'`,;]{6,})|\bbearer\s+(?P<it2>[A-Za-z0-9._~+/-]{16,}=*)"#,
        ),
        (
            PrivateKind::Link,
            r#"(?i)\b(?:[a-z][a-z0-9+.-]*://|mailto:|www\.)[^\s<>"'`|\[\]()]+(?:\([^\s<>()]*\)[^\s<>"'`|\[\]()]*)*|\bgit@[\w.-]+:[\w./-]+"#,
        ),
        (
            PrivateKind::Address,
            r"\b[\w.+-]+@[\w-]+(?:\.[\w-]+)+|\b(?:\d{1,3}\.){3}\d{1,3}(?::\d{1,5})?(?:/[^\s)\]]*)?|\blocalhost:\d{2,5}(?:/[^\s)\]]*)?",
        ),
        (
            PrivateKind::Folder,
            // A drive or share keeps names with spaces as long as another separator follows.
            r#"(?:\b[A-Za-z]:[\\/]|\\\\[\w.$-]+\\)(?:[^\\/\r\n"'`<>|]+[\\/])*[^\s\\/"'`<>|)\]]*"#,
        ),
        (
            PrivateKind::Folder,
            r#"(?:^|[\s("'`=:\[<])(?P<it>(?:~|\$HOME|%USERPROFILE%|/(?:Users|home|var|etc|opt|srv|tmp|mnt|Volumes|private|usr|root|data|workspace))[/\\][^\s"'`<>()\[\]|]*)"#,
        ),
    ]
    .into_iter()
    .filter_map(|(kind, pattern)| Regex::new(pattern).ok().map(|regex| (kind, regex)))
    .collect()
});

struct Found {
    kind: PrivateKind,
    /// In the text as it is written.
    range: Range<usize>,
    text: String,
}

/// Markdown escapes punctuation with a backslash. Reads the text without those,
/// keeping where each byte stood.
fn unescape(written: &str) -> (String, Vec<usize>) {
    let mut plain = String::with_capacity(written.len());
    let mut at = Vec::with_capacity(written.len() + 1);
    let mut chars = written.char_indices().peekable();
    while let Some((index, character)) = chars.next() {
        // A backslash before a backslash starts a Windows share, which stays.
        let escape = character == '\\'
            && chars
                .peek()
                .is_some_and(|(_, next)| next.is_ascii_punctuation() && *next != '\\');
        if escape {
            continue;
        }
        plain.push(character);
        at.extend(std::iter::repeat_n(index, character.len_utf8()));
    }
    at.push(written.len());
    (plain, at)
}

fn scan(written: &str) -> Vec<Found> {
    let (plain, at) = unescape(written);
    let mut all = Vec::new();
    for (order, (kind, regex)) in PATTERNS.iter().enumerate() {
        for captures in regex.captures_iter(&plain) {
            let Some(found) = captures
                .name("it")
                .or_else(|| captures.name("it2"))
                .or_else(|| captures.get(0))
            else {
                continue;
            };
            let text = found
                .as_str()
                .trim_end_matches(['.', ',', ';', ':', '!', '?', '*', '_', '~']);
            if !text.is_empty() {
                all.push((found.start(), order, *kind, text.to_owned()));
            }
        }
    }
    all.sort_by_key(|(start, order, ..)| (*start, *order));
    // Two that overlap are one: the end of the later one must not stay behind.
    let mut joined: Vec<(Range<usize>, PrivateKind)> = Vec::new();
    for (start, _, kind, text) in all {
        let end = start + text.len();
        match joined.last_mut() {
            Some((last, _)) if start < last.end => last.end = last.end.max(end),
            _ => joined.push((start..end, kind)),
        }
    }
    let mut found = Vec::new();
    for (range, kind) in joined {
        let last = at[range.end - 1];
        let width = written[last..].chars().next().map_or(0, char::len_utf8);
        found.push(Found {
            kind,
            range: at[range.start]..last + width,
            text: plain[range].to_owned(),
        });
    }
    found
}

/// A JSON value that keeps the order of its entries.
enum Json {
    Null,
    Bool(bool),
    Number(serde_json::Number),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Read;
        impl<'de> Visitor<'de> for Read {
            type Value = Json;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a JSON value")
            }

            fn visit_unit<E>(self) -> Result<Json, E> {
                Ok(Json::Null)
            }

            fn visit_bool<E>(self, value: bool) -> Result<Json, E> {
                Ok(Json::Bool(value))
            }

            fn visit_i64<E>(self, value: i64) -> Result<Json, E> {
                Ok(Json::Number(value.into()))
            }

            fn visit_u64<E>(self, value: u64) -> Result<Json, E> {
                Ok(Json::Number(value.into()))
            }

            fn visit_f64<E>(self, value: f64) -> Result<Json, E> {
                Ok(serde_json::Number::from_f64(value).map_or(Json::Null, Json::Number))
            }

            fn visit_str<E>(self, value: &str) -> Result<Json, E> {
                Ok(Json::String(value.into()))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Json, A::Error> {
                let mut values = Vec::new();
                while let Some(value) = seq.next_element()? {
                    values.push(value);
                }
                Ok(Json::Array(values))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Json, A::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(Json::Object(entries))
            }
        }
        deserializer.deserialize_any(Read)
    }
}

impl Serialize for Json {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Json::Null => serializer.serialize_unit(),
            Json::Bool(value) => serializer.serialize_bool(*value),
            Json::Number(value) => value.serialize(serializer),
            Json::String(value) => serializer.serialize_str(value),
            Json::Array(values) => {
                let mut seq = serializer.serialize_seq(Some(values.len()))?;
                for value in values {
                    seq.serialize_element(value)?;
                }
                seq.end()
            }
            Json::Object(entries) => {
                let mut map = serializer.serialize_map(Some(entries.len()))?;
                for (key, value) in entries {
                    map.serialize_entry(key, value)?;
                }
                map.end()
            }
        }
    }
}

/// Entries whose value is running text. Every other string is a name that parts of the
/// file may point to, so what is left out of it must read the same everywhere.
const RUNNING_TEXT: [&str; 13] = [
    "about",
    "ask",
    "body",
    "for",
    "instructions",
    "lead",
    "open",
    "proof",
    "result",
    "says",
    "starting_description",
    "text",
    "title",
];

/// Calls `visit` for every string of the file, names of entries included.
fn walk(
    value: &mut Json,
    place: &str,
    running: bool,
    visit: &mut impl FnMut(&mut String, &str, bool),
) {
    match value {
        Json::String(text) => visit(text, place, running),
        Json::Array(values) => {
            for value in values {
                walk(value, place, running, visit);
            }
        }
        Json::Object(entries) => {
            let named = entries.iter().find_map(|(key, value)| match value {
                Json::String(name) if key == "name" || key == "title" => Some(name.clone()),
                _ => None,
            });
            // A step is named with its Workflow.
            let place = match named {
                Some(name) if place.is_empty() || place == "Template" => name,
                Some(name) => format!("{place} / {name}"),
                None => place.to_owned(),
            };
            for (key, value) in entries {
                visit(key, &place, false);
                let running = running || RUNNING_TEXT.contains(&key.as_str());
                // The template's own name is no place for its parts.
                let within = match key.as_str() {
                    "types" | "workflows" | "fields" | "tags" | "instructions" | "agents"
                    | "examples"
                        if matches!(value, Json::Array(_)) =>
                    {
                        "Template"
                    }
                    _ => &place,
                };
                walk(value, within, running, visit);
            }
        }
        Json::Null | Json::Bool(_) | Json::Number(_) => {}
    }
}

impl Template {
    fn as_json(&self) -> Result<Json, TemplateError> {
        self.write()
            .and_then(|text| serde_json::from_str(&text))
            .map_err(|error| TemplateError::Damaged(error.to_string()))
    }

    /// Links, folders, addresses and keys in every text of the file, names and tags too.
    /// It looks for their usual shapes, so it can miss some.
    pub fn private_texts(&self) -> Result<Vec<PrivateText>, TemplateError> {
        let mut texts: Vec<PrivateText> = Vec::new();
        walk(&mut self.as_json()?, "", false, &mut |text, place, _| {
            for found in scan(text) {
                let index = texts
                    .iter()
                    .position(|known| known.text == found.text)
                    .unwrap_or_else(|| {
                        texts.push(PrivateText {
                            kind: found.kind,
                            text: found.text,
                            places: Vec::new(),
                        });
                        texts.len() - 1
                    });
                if !texts[index].places.iter().any(|known| known == place) {
                    texts[index].places.push(place.to_owned());
                }
            }
        });
        Ok(texts)
    }

    /// The template with every private text left out, except those in `keep`.
    pub fn without_private(&self, keep: &BTreeSet<String>) -> Result<Self, TemplateError> {
        let mut json = self.as_json()?;
        // Two names stay two names, and one name stays the same everywhere.
        let mut names = BTreeMap::<String, String>::new();
        walk(&mut json, "", false, &mut |text, _, running| {
            for found in scan(text).into_iter().rev() {
                if keep.contains(&found.text) {
                    continue;
                }
                if running {
                    text.replace_range(found.range, "[left out]");
                    continue;
                }
                let number = names.len() + 1;
                let name = names.entry(found.text).or_insert_with(|| match number {
                    1 => "left-out".to_owned(),
                    _ => format!("left-out-{number}"),
                });
                text.replace_range(found.range, name);
            }
        });
        let bytes =
            serde_json::to_vec(&json).map_err(|error| TemplateError::Damaged(error.to_string()))?;
        Self::read(&bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pattern_is_valid() {
        assert_eq!(PATTERNS.len(), 7);
    }

    #[test]
    fn two_that_overlap_are_left_out_to_the_end_of_the_later_one() {
        let text = "See https://build.example/?token=abc|defghi now";
        let found = scan(text);
        assert_eq!(found.len(), 1);
        assert_eq!(&text[found[0].range.clone()], found[0].text);
        assert_eq!(found[0].text, "https://build.example/?token=abc|defghi");
    }
}
