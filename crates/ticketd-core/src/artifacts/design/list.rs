//! Changing the text of a list of screens (ADR 0066) without writing it anew: what is
//! not replaced keeps its bytes, so fields and entries ticketd does not know stay, in
//! their order. A move by hand, an import and a combine all write the list through these.

use std::collections::BTreeMap;

use serde_json::value::RawValue;

/// The members of an object in the order they are written, with their values.
pub(crate) fn members(object: &str) -> Option<Vec<(String, &str)>> {
    let parsed: BTreeMap<String, &RawValue> = serde_json::from_str(object).ok()?;
    let mut members: Vec<(String, &str)> = parsed
        .into_iter()
        .map(|(key, value)| (key, value.get()))
        .collect();
    // A raw value borrowed from the text stands where it is written.
    members.sort_by_key(|(_, value)| value.as_ptr() as usize);
    Some(members)
}

/// The entries of an array.
pub(crate) fn entries(array: &str) -> Option<Vec<&str>> {
    let parsed: Vec<&RawValue> = serde_json::from_str(array).ok()?;
    Some(parsed.into_iter().map(RawValue::get).collect())
}

/// Where `part`, borrowed from `whole`, starts.
fn offset(whole: &str, part: &str) -> usize {
    part.as_ptr() as usize - whole.as_ptr() as usize
}

/// `object` with one member replaced, added after the last one, or (with `None`) removed.
/// Text that is not an object comes back as it is.
pub(crate) fn with_field(object: &str, key: &str, value: Option<&str>) -> String {
    let Some(members) = members(object) else {
        return object.to_owned();
    };
    let found = members.iter().position(|(name, _)| name == key);
    let span = |at: usize| {
        let start = offset(object, members[at].1);
        (start, start + members[at].1.len())
    };
    match (found, value) {
        (Some(at), Some(value)) => {
            let (start, end) = span(at);
            format!("{}{value}{}", &object[..start], &object[end..])
        }
        (Some(at), None) => {
            // With the comma that joins it to a neighbour.
            let (from, to) = if at == 0 {
                let open = object.find('{').map_or(0, |open| open + 1);
                let next = object[span(0).1..]
                    .find(',')
                    .filter(|_| members.len() > 1)
                    .map_or(span(0).1, |comma| span(0).1 + comma + 1);
                (open, next)
            } else {
                (span(at - 1).1, span(at).1)
            };
            format!("{}{}", &object[..from], &object[to..])
        }
        (None, Some(value)) => {
            let key = serde_json::Value::from(key).to_string();
            let close = object.rfind('}').unwrap_or(object.len());
            match members.len() {
                0 => format!(
                    "{}{key}: {value}{}",
                    &object[..close],
                    &object[close..]
                ),
                count => {
                    let end = span(count - 1).1;
                    // The last member's key starts after the one before it.
                    let lead = &object[..span(count - 1).0];
                    let indent = lead
                        .rfind('\n')
                        .map(|line| {
                            let rest = &lead[line..];
                            let text = rest[1..].len() - rest[1..].trim_start().len();
                            format!(",{}", &rest[..1 + text])
                        })
                        .unwrap_or_else(|| ", ".to_owned());
                    format!("{}{indent}{key}: {value}{}", &object[..end], &object[end..])
                }
            }
        }
        (None, None) => object.to_owned(),
    }
}

/// `array` holding exactly `wanted`, each as it is given. The space around and between
/// the entries stays as the first two had it.
pub(crate) fn with_entries(array: &str, wanted: &[&str]) -> String {
    let now = entries(array).unwrap_or_default();
    if now == wanted {
        return array.to_owned();
    }
    let open = array.find('[').map_or(0, |open| open + 1);
    let close = array.rfind(']').unwrap_or(array.len());
    let (lead, trail) = match (now.first(), now.last()) {
        (Some(first), Some(last)) => (
            array[open..offset(array, first)].to_owned(),
            array[offset(array, last) + last.len()..close].to_owned(),
        ),
        _ => (String::new(), String::new()),
    };
    let between = match now.as_slice() {
        [first, second, ..] => {
            array[offset(array, first) + first.len()..offset(array, second)].to_owned()
        }
        _ => format!(",{}", if lead.is_empty() { " " } else { &lead }),
    };
    if wanted.is_empty() {
        return "[]".to_owned();
    }
    format!("[{lead}{}{trail}]", wanted.join(&between))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "{\n  \"made_by\": \"x\",\n  \"screens\": [\n    { \"id\": \"a\",  \"odd\": 1 },\n    { \"id\": \"b\" }\n  ]\n}\n";

    #[test]
    fn a_change_keeps_every_other_byte() {
        let cases = [
            (
                with_field(r#"{ "a" : 1,  "b":2 }"#, "a", Some("9")),
                r#"{ "a" : 9,  "b":2 }"#,
            ),
            (
                with_field(r#"{"a":1, "b":2}"#, "a", None),
                r#"{ "b":2}"#,
            ),
            (with_field(r#"{"a":1, "b":2}"#, "b", None), r#"{"a":1}"#),
            (with_field(r#"{"a":1}"#, "a", None), "{}"),
            (with_field("{}", "a", Some("1")), r#"{"a": 1}"#),
            (
                with_field("{\n  \"a\": 1\n}", "b", Some("2")),
                "{\n  \"a\": 1,\n  \"b\": 2\n}",
            ),
            (with_entries("[1, 2]", &["2", "1", "3"]), "[2, 1, 3]"),
            (with_entries("[\n  1\n]", &["1", "2"]), "[\n  1,\n  2\n]"),
            (with_entries("[1, 2]", &[]), "[]"),
            (with_entries("[]", &["1", "2"]), "[1, 2]"),
        ];
        for (got, wanted) in cases {
            assert_eq!(got, wanted);
        }
    }

    #[test]
    fn a_list_keeps_its_unknown_fields_in_place() {
        let screens = members(LIST).unwrap()[1].1;
        let kept = entries(screens).unwrap();
        let moved = with_field(kept[1], "page", Some("\"p\""));
        let changed = with_field(
            LIST,
            "screens",
            Some(&with_entries(screens, &[kept[0], &moved])),
        );
        assert_eq!(
            changed,
            LIST.replace("{ \"id\": \"b\" }", "{ \"id\": \"b\", \"page\": \"p\" }")
        );
    }
}
