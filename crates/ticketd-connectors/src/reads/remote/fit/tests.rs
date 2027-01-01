use serde_json::{Value, json};

use super::{input_fits, output_fits};
use crate::reads::Input;

fn request(value: Value) -> Input {
    let Value::Object(input) = value else {
        panic!("a request is an object")
    };
    input
}

/// A create tool: two inputs ticketd sends, one it doesn't, and a nested one.
fn saved() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["cloudId", "summary"],
        "properties": {
            "cloudId": {"type": "string", "description": "The site."},
            "summary": {"type": "string", "maxLength": 255},
            "assignToSprint": {"type": "string"},
            "fields": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {"id": {"type": "string"}, "value": {"type": "string"}},
                    "required": ["id"]
                }
            }
        }
    })
}

fn sent() -> Vec<Input> {
    vec![
        request(json!({
            "cloudId": "site", "summary": "Title",
            "fields": [{"id": "description", "value": "Text"}]
        })),
        request(json!({"cloudId": "site", "summary": "Title"})),
    ]
}

fn fits(change: impl FnOnce(&mut Value)) -> bool {
    let mut live = saved();
    change(&mut live);
    input_fits(&saved(), &live, &sent())
}

#[test]
fn an_identical_definition_fits() {
    assert!(fits(|_| {}));
}

#[test]
fn new_wording_fits_anywhere_it_appears() {
    assert!(fits(|live| {
        live["description"] = json!("A new summary of the tool.");
        live["properties"]["cloudId"]["description"] = json!("Another site.");
        live["properties"]["summary"]["title"] = json!("Summary");
        live["properties"]["summary"]["examples"] = json!(["Fix it"]);
        live["properties"]["fields"]["items"]["properties"]["id"]["default"] = json!("x");
        live["properties"]["fields"]["items"]["properties"]["id"]["$comment"] = json!("c");
        live["properties"]["fields"]["items"]["properties"]["id"]["deprecated"] = json!(true);
    }));
}

#[test]
fn a_field_named_like_wording_is_still_a_field() {
    let saved = json!({
        "type": "object",
        "properties": {"title": {"type": "string"}, "default": {"type": "string"}},
        "required": ["title"]
    });
    let sent = [request(json!({"title": "A", "default": "B"}))];
    let mut live = saved.clone();
    live["properties"]["title"] = json!({"type": "integer"});
    assert!(!input_fits(&saved, &live, &sent));
    assert!(input_fits(&saved, &saved, &sent));
}

#[test]
fn an_optional_input_ticketd_never_sends_can_be_renamed_added_or_dropped() {
    assert!(fits(|live| {
        let fields = live["properties"].as_object_mut().unwrap();
        let sprint = fields.remove("assignToSprint").unwrap();
        fields.insert("sprint".into(), sprint);
    }));
    assert!(fits(|live| {
        live["properties"]["labels"] = json!({"type": "array", "items": {}});
    }));
    assert!(fits(|live| {
        live["properties"]
            .as_object_mut()
            .unwrap()
            .remove("assignToSprint");
    }));
}

#[test]
fn a_new_required_input_turns_the_tool_off_unless_every_request_sends_it() {
    assert!(!fits(|live| {
        live["properties"]["priority"] = json!({"type": "string"});
        live["required"] = json!(["cloudId", "summary", "priority"]);
    }));
    // Every sample carries `cloudId`, so requiring it was never a change of rules.
    let mut live = saved();
    live["required"] = json!(["summary"]);
    let mut stricter = saved();
    stricter["required"] = json!([]);
    assert!(input_fits(&stricter, &live, &sent()));
    // `fields` is sent by one request only.
    let mut live = saved();
    live["required"] = json!(["cloudId", "summary", "fields"]);
    assert!(!input_fits(&saved(), &live, &sent()));
}

#[test]
fn a_narrowed_or_retyped_input_ticketd_sends_turns_the_tool_off() {
    assert!(!fits(
        |live| live["properties"]["summary"]["maxLength"] = json!(100)
    ));
    assert!(!fits(
        |live| live["properties"]["summary"]["type"] = json!("integer")
    ));
    assert!(!fits(
        |live| live["properties"]["summary"]["enum"] = json!(["A"])
    ));
}

#[test]
fn a_rule_at_depth_counts_where_ticketd_fills_it_in() {
    assert!(!fits(|live| {
        live["properties"]["fields"]["items"]["properties"]["value"]["type"] = json!("object");
    }));
    assert!(!fits(|live| {
        live["properties"]["fields"]["items"]["required"] = json!(["id", "value"]);
    }));
    assert!(!fits(
        |live| live["properties"]["fields"]["minItems"] = json!(2)
    ));
}

#[test]
fn an_input_that_disappeared_turns_the_tool_off() {
    assert!(!fits(|live| {
        live["properties"]
            .as_object_mut()
            .unwrap()
            .remove("summary");
    }));
    assert!(!fits(|live| {
        live["properties"]["fields"]["items"]["properties"]
            .as_object_mut()
            .unwrap()
            .remove("id");
        live["properties"]["fields"]["items"]["additionalProperties"] = json!(false);
    }));
}

#[test]
fn any_other_rule_of_the_whole_schema_must_stay() {
    assert!(!fits(|live| live["additionalProperties"] = json!(true)));
    assert!(!fits(
        |live| live["anyOf"] = json!([{"required": ["summary"]}])
    ));
    assert!(!fits(|live| live["minProperties"] = json!(2)));
    assert!(!fits(|live| live["unknownKeyword"] = json!({"a": 1})));
    assert!(!fits(|live| live["type"] = json!(["object", "null"])));
}

#[test]
fn a_reference_counts_by_what_it_reaches() {
    let saved = json!({
        "type": "object",
        "required": ["body"],
        "properties": {"body": {"$ref": "#/$defs/text"}, "extra": {"$ref": "#/$defs/other"}},
        "$defs": {"text": {"type": "string", "maxLength": 10}, "other": {"type": "string"}}
    });
    let sent = [request(json!({"body": "Hello"}))];
    let mut live = saved.clone();
    // A definition only an input ticketd never sends reaches may change freely.
    live["$defs"]["other"] = json!({"type": "integer"});
    assert!(input_fits(&saved, &live, &sent));
    live["$defs"]["text"]["maxLength"] = json!(5);
    assert!(!input_fits(&saved, &live, &sent));
    // The same rule written inline is the same rule.
    let mut inline = saved.clone();
    inline["properties"]["body"] = json!({"type": "string", "maxLength": 10});
    assert!(input_fits(&saved, &inline, &sent));
    // A reference that points nowhere cannot be read, so it is a difference.
    let mut broken = saved.clone();
    broken["properties"]["body"] = json!({"$ref": "#/$defs/missing"});
    assert!(!input_fits(&saved, &broken, &sent));
    let mut elsewhere = saved.clone();
    elsewhere["properties"]["body"] = json!({"$ref": "https://example.test/text.json"});
    assert!(!input_fits(&saved, &elsewhere, &sent));
}

#[test]
fn a_definition_that_refers_to_itself_must_match_in_every_definition() {
    let saved = json!({
        "type": "object",
        "properties": {"tree": {"$ref": "#/$defs/node"}, "note": {"type": "string"}},
        "$defs": {"node": {"type": "object", "properties": {"child": {"$ref": "#/$defs/node"}}}}
    });
    let sent = [request(json!({"tree": "anything"}))];
    let mut live = saved.clone();
    live["properties"]["note"]["description"] = json!("Words.");
    live["$defs"]["node"]["description"] = json!("Words.");
    assert!(input_fits(&saved, &live, &sent));
    live["$defs"]["node"]["maxProperties"] = json!(1);
    assert!(!input_fits(&saved, &live, &sent));
}

#[test]
fn a_reference_the_comparison_cannot_follow_is_a_difference() {
    // A definition that refers to itself forces the fallback comparison.
    let cyclic = |reference: &str| {
        json!({
            "type": "object",
            "properties": {
                "tree": {"$ref": "#/$defs/node"},
                "other": {"type": "string"},
                "note": {"type": "string"}
            },
            "$defs": {"node": {
                "type": "object",
                "properties": {"child": {"$ref": "#/$defs/node"}, "extra": {"$ref": reference}}
            }}
        })
    };
    let sent = [request(json!({"tree": "anything"}))];
    let cases = [
        ("#/properties/other", "/properties/other/type"),
        ("#", "/properties/note/type"),
    ];
    for (reference, changed) in cases {
        let saved = cyclic(reference);
        // Even against itself: the fallback cannot see where this reference lands.
        assert!(!input_fits(&saved, &saved, &sent), "{reference}");
        let mut live = saved.clone();
        *live.pointer_mut(changed).unwrap() = json!("integer");
        assert!(!input_fits(&saved, &live, &sent), "{reference}");
    }
    // A reference into a definition still counts by what it reaches.
    let mut saved = cyclic("#/$defs/leaf");
    saved["$defs"]["leaf"] = json!({"type": "string"});
    assert!(input_fits(&saved, &saved, &sent));
    let mut live = saved.clone();
    live["$defs"]["leaf"]["type"] = json!("integer");
    assert!(!input_fits(&saved, &live, &sent));
}

#[test]
fn a_dynamic_or_recursive_reference_is_a_difference() {
    let cases = [
        ("$dynamicRef", "#node", "$dynamicAnchor", json!("node")),
        ("$recursiveRef", "#", "$recursiveAnchor", json!(true)),
    ];
    for (keyword, target, anchor, marker) in cases {
        let saved = json!({
            "type": "object",
            "properties": {"body": {keyword: target}},
            "$defs": {"text": {anchor: marker, "type": "string"}}
        });
        let sent = [request(json!({"body": "Hello"}))];
        // Not even the same definition is trusted: where it lands is unknown.
        assert!(!input_fits(&saved, &saved, &sent), "{keyword}");
        let mut live = saved.clone();
        live["$defs"]["text"]["type"] = json!("integer");
        assert!(!input_fits(&saved, &live, &sent), "{keyword}");
    }
}

#[test]
fn a_reference_and_its_neighbour_that_repeat_a_rule_cannot_be_read() {
    // Both apply, so this really allows 5 characters. Merging would say 100.
    let saved = json!({
        "type": "object",
        "properties": {"body": {"$ref": "#/$defs/text", "maxLength": 100}},
        "$defs": {"text": {"type": "string", "maxLength": 5}}
    });
    let sent = [request(json!({"body": "Hello"}))];
    let mut plain = saved.clone();
    plain["properties"]["body"] = json!({"type": "string", "maxLength": 100});
    assert!(!input_fits(&saved, &plain, &sent));
    assert!(!input_fits(&plain, &saved, &sent));
    // Not even against itself, or against the same rules written again.
    assert!(!input_fits(&saved, &saved, &sent));
    let mut again = saved.clone();
    again["properties"]["body"]["$comment"] = json!("words");
    assert!(!input_fits(&saved, &again, &sent));
    // A neighbour that adds another rule, or only words, is a plain merge.
    let mut distinct = saved.clone();
    distinct["properties"]["body"] =
        json!({"$ref": "#/$defs/text", "minLength": 1, "description": "A body."});
    assert!(input_fits(&distinct, &distinct, &sent));
    let mut inline = saved.clone();
    inline["properties"]["body"] = json!({"type": "string", "maxLength": 5, "minLength": 1});
    assert!(input_fits(&distinct, &inline, &sent));
}

#[test]
fn nothing_is_sent_means_no_loosening() {
    assert!(!input_fits(&saved(), &saved(), &[]));
}

fn output() -> Value {
    json!({
        "type": "object",
        "required": ["key"],
        "properties": {
            "key": {"type": "string", "description": "The key."},
            "links": {"type": "array", "items": {"type": "object", "properties": {"url": {"type": "string"}}}}
        }
    })
}

fn output_after(change: impl FnOnce(&mut Value)) -> bool {
    let mut live = output();
    change(&mut live);
    output_fits(Some(&output()), live.as_object())
}

#[test]
fn an_output_may_gain_fields_and_wording_but_not_lose_or_change_them() {
    assert!(output_after(|_| {}));
    assert!(output_after(|live| {
        live["properties"]["key"]["description"] = json!("Another.");
        live["properties"]["id"] = json!({"type": "string"});
        live["properties"]["links"]["items"]["properties"]["label"] = json!({"type": "string"});
        live["required"] = json!(["key", "id"]);
    }));
    assert!(!output_after(|live| {
        live["properties"].as_object_mut().unwrap().remove("key");
    }));
    assert!(!output_after(
        |live| live["properties"]["key"]["type"] = json!("integer")
    ));
    assert!(!output_after(|live| live["required"] = json!([])));
    assert!(!output_after(|live| {
        live["properties"]["links"]["items"]["properties"]["url"]["type"] = json!("integer");
    }));
    assert!(!output_after(|live| {
        live["properties"]["links"]["items"]["properties"]
            .as_object_mut()
            .unwrap()
            .remove("url");
    }));
}

#[test]
fn an_output_schema_may_appear_but_not_disappear() {
    assert!(output_fits(None, output().as_object()));
    assert!(output_fits(None, None));
    assert!(!output_fits(Some(&output()), None));
}
