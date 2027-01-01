#![allow(clippy::unwrap_used)]

use ticketd_core::connector_setup::LINEAR_CREATE_ISSUE;

use super::*;

const UPDATE: &str = "update_issue";
const COMMENT: &str = "create_comment";
const ISSUE_ID: &str = "d28a49a7-acdd-49f3-924f-2a8a49644403";
const OTHER_ID: &str = "d28a49a7-acdd-49f3-924f-2a8a49644404";

/// The renamed tools as Linear listed them on 2026-12-31, without their
/// descriptions and the optional inputs ticketd never sends.
pub(in crate::builtins) fn current_tools() -> Vec<ToolShape> {
    let tools: Vec<Value> = serde_json::from_str(include_str!("current_tools.json")).unwrap();
    tools
        .into_iter()
        .map(|tool| {
            let name = tool["name"].as_str().unwrap();
            ToolShape {
                kind: match name {
                    LINEAR_RETRIEVE => ToolKind::Read,
                    "PostComment" => ToolKind::Send,
                    _ => ToolKind::Change,
                },
                name: name.into(),
                input: tool["inputSchema"].clone(),
                output: None,
            }
        })
        .collect()
}

fn input(value: Value) -> Input {
    value.as_object().unwrap().clone()
}

fn schema(name: &str) -> Value {
    current_tools()
        .into_iter()
        .find(|tool| tool.name == LinearTools::default().wire_tool(name))
        .unwrap()
        .input
}

fn accepted(name: &str, request: &Input) -> bool {
    jsonschema::validator_for(&schema(name))
        .unwrap()
        .is_valid(&Value::Object(request.clone()))
}

#[test]
fn linear_does_not_confirm_a_change_that_contradicts_the_approved_issue_or_text() {
    let actual = "d28a49a7-acdd-49f3-924f-2a8a49644403";
    let other = "d28a49a7-acdd-49f3-924f-2a8a49644404";
    let issue = LinearTools::default();
    let update = issue
        .prepare_change(
            UPDATE,
            Input::from_iter([
                ("id".into(), json!(actual)),
                ("title".into(), json!("Updated title")),
            ]),
        )
        .unwrap();
    let comment = issue
        .prepare_change(
            COMMENT,
            Input::from_iter([
                ("issueId".into(), json!(actual)),
                ("body".into(), json!("Updated text")),
            ]),
        )
        .unwrap();
    let result = |body| json!({"structuredContent":body,"content":[]});
    let success = result(json!({"id":actual,"identifier":"APP-21","title":"Updated title"}));
    let old_title = result(json!({"id":actual,"identifier":"APP-21","title":"Old title"}));
    let failed = result(json!({"id":actual,"identifier":"APP-21","error":"denied"}));
    let wrong_issue = result(json!({"id":actual,"issueId":other}));
    assert_eq!(update.place, actual);
    assert_eq!(comment.place, actual);
    assert!(issue.project_change(&update, &[], success).is_ok());
    assert!(issue.project_change(&update, &[], old_title).is_err());
    assert!(issue.project_change(&update, &[], failed).is_err());
    assert!(issue.project_change(&comment, &[], wrong_issue).is_err());
}

#[test]
fn linear_confirmation_rejects_the_wrong_team_and_conflicting_issue_ids() {
    let expected = "d28a49a7-acdd-49f3-924f-2a8a49644403";
    let other = "d28a49a7-acdd-49f3-924f-2a8a49644404";
    let linear = LinearTools::default();
    let create = linear
        .prepare_change(
            LINEAR_CREATE_ISSUE,
            Input::from_iter([
                ("team".into(), json!(expected)),
                ("title".into(), json!("New issue")),
            ]),
        )
        .unwrap();
    let comment = linear
        .prepare_change(
            COMMENT,
            Input::from_iter([
                ("issueId".into(), json!("APP-21")),
                ("body".into(), json!("Approved text")),
            ]),
        )
        .unwrap();
    let result = |body| json!({"structuredContent":body,"content":[]});
    let created = |team| result(json!({"id":other,"identifier":"APP-22","teamId":team}));
    assert!(
        linear
            .project_change(&create, &[], created(expected))
            .is_ok()
    );
    assert!(linear.project_change(&create, &[], created(other)).is_err());
    let create_by_alias = linear
        .prepare_change(
            LINEAR_CREATE_ISSUE,
            Input::from_iter([
                ("team".into(), json!("Engineering")),
                ("title".into(), json!("New issue")),
            ]),
        )
        .unwrap();
    let created_by_alias = |team| {
        result(json!({
            "id":other,"identifier":"APP-22","teamId":expected,
            "team":{"id":team,"name":"Engineering","key":"APP"},
        }))
    };
    assert!(
        linear
            .project_change(&create_by_alias, &[], created_by_alias(other))
            .is_err()
    );
    assert!(
        linear
            .project_change(&create_by_alias, &[], created_by_alias(expected))
            .is_ok()
    );

    let update = linear
        .prepare_change(
            UPDATE,
            Input::from_iter([("id".into(), json!(other)), ("state".into(), json!("Done"))]),
        )
        .unwrap();
    let updated = |state| {
        result(json!({
            "id":other,"identifier":"APP-22","status":"Done","state":{"name":state},
        }))
    };
    assert!(
        linear
            .project_change(&update, &[], updated("Open"))
            .is_err()
    );
    assert!(linear.project_change(&update, &[], updated("Done")).is_ok());

    let commented = |issue| {
        result(json!({
            "id":other,"issueId":expected,"issue":{"id":issue,"identifier":"APP-21"},
        }))
    };
    assert!(
        linear
            .project_change(&comment, &[], commented(expected))
            .is_ok()
    );
    assert!(
        linear
            .project_change(&comment, &[], commented(other))
            .is_err()
    );
}

#[test]
fn a_linear_change_is_named_by_the_issue_key_even_when_the_request_used_the_id() {
    let id = "d28a49a7-acdd-49f3-924f-2a8a49644403";
    let linear = LinearTools::default();
    let comment = |issue: &str| {
        linear
            .prepare_change(
                COMMENT,
                Input::from_iter([
                    ("issueId".into(), json!(issue)),
                    ("body".into(), json!("Approved text")),
                ]),
            )
            .unwrap()
    };
    assert_eq!(comment("APP-21").target, "APP-21");
    let by_id = comment(id);
    assert_eq!(by_id.target, "an issue");

    let read_back = |identifier: &str| ReadAnswer {
        text: json!([{"identifier": identifier, "title": "Old title"}]).to_string(),
        link: None,
        target: None,
    };
    let named = linear.compared_item(&by_id, &read_back("APP-21")).unwrap();
    assert_eq!(named.title, "Old title");
    assert_eq!(named.target.as_deref(), Some("APP-21"));
    let unnamed = linear
        .compared_item(&by_id, &read_back("not a key"))
        .unwrap();
    assert_eq!(unnamed.title, "Old title");
    assert_eq!(unnamed.target, None);
}

#[test]
fn renamed_changes_send_nested_destinations_that_linear_accepts() {
    let linear = LinearTools::default();
    let cases = [
        (
            "CreateIssue",
            json!({"team": "APP", "title": "New issue", "description": "Text"}),
            json!({"team": {"key": "APP"}, "title": "New issue", "description": "Text"}),
            "APP",
        ),
        (
            "CreateIssue",
            json!({"team": OTHER_ID, "title": "New issue"}),
            json!({"team": {"id": OTHER_ID}, "title": "New issue"}),
            OTHER_ID,
        ),
        (
            "UpdateIssue",
            json!({"id": ISSUE_ID, "title": "Title", "description": "", "state": "In Progress"}),
            json!({"issue": {"id": ISSUE_ID}, "title": "Title", "description": "",
                "state": {"name": "In Progress"}}),
            ISSUE_ID,
        ),
        (
            "PostComment",
            json!({"issueId": ISSUE_ID, "body": "Text"}),
            json!({"target": {"type": "Issue", "id": ISSUE_ID}, "body": "Text"}),
            ISSUE_ID,
        ),
    ];
    for (tool, given, sent, place) in cases {
        let change = linear.prepare_change(tool, input(given)).unwrap();
        assert_eq!(Value::Object(change.input.clone()), sent);
        assert_eq!(change.place, place);
        assert!(accepted(tool, &change.input), "{tool}");
    }
}

#[test]
fn renamed_changes_refuse_inputs_that_leave_the_destination_or_status_unclear() {
    let linear = LinearTools::default();
    for (tool, given) in [
        ("UpdateIssue", json!({"id": "APP-21", "title": "Title"})),
        ("UpdateIssue", json!({"id": ISSUE_ID, "state": OTHER_ID})),
        ("UpdateIssue", json!({"id": ISSUE_ID})),
        (
            "UpdateIssue",
            json!({"id": ISSUE_ID, "title": "Title", "assignee": "someone"}),
        ),
        ("PostComment", json!({"issueId": "APP-21", "body": "Text"})),
        (
            "PostComment",
            json!({"issueId": ISSUE_ID, "body": "Text", "target": {"type": "Project"}}),
        ),
        ("CreateIssue", json!({"title": "New issue"})),
    ] {
        assert!(
            linear.prepare_change(tool, input(given.clone())).is_err(),
            "{given}"
        );
    }
}

#[test]
fn an_issue_read_never_opens_other_records_or_fields() {
    let linear = LinearTools::default();
    for (tool, given) in [
        (
            LINEAR_READ_ISSUE,
            json!({"id": "APP-21", "type": "Customer"}),
        ),
        (LINEAR_READ_ISSUE, json!({"id": "APP-21", "offset": 1})),
        (LINEAR_READ_ISSUE, json!({"id": "a-customer-slug"})),
        (
            LINEAR_READ_ISSUE,
            json!({"entities": [{"type": "Customer", "id": ISSUE_ID}]}),
        ),
        (
            LINEAR_READ_COMMENTS,
            json!({"issueId": "APP-21", "offset": -1}),
        ),
        (
            LINEAR_READ_COMMENTS,
            json!({"issueId": "APP-21", "selectByType": {"Issue": {"attachments": true}}}),
        ),
    ] {
        assert!(
            linear.prepare_read(tool, input(given.clone())).is_err(),
            "{given}"
        );
    }

    let sent = |tool: &str, given: Value| {
        let call = linear.prepare_read(tool, input(given)).unwrap();
        let request = linear
            .read_arguments(tool, &schema(tool), call.input)
            .unwrap();
        assert!(accepted(tool, &request), "{tool}");
        request
    };
    let issue = sent(LINEAR_READ_ISSUE, json!({"id": "APP-21"}));
    assert_eq!(
        issue["entities"],
        json!([{"type": "Issue", "id": "APP-21"}])
    );
    let fields = &issue["selectByType"]["Issue"];
    assert_eq!(fields["description"], true);
    assert!(fields.get("comments").is_none());
    assert_eq!(
        Value::Object(sent(
            LINEAR_READ_COMMENTS,
            json!({"issueId": ISSUE_ID, "offset": 50})
        )),
        json!({
            "entities": [{"type": "Issue", "id": ISSUE_ID}],
            "selectByType": {"Issue": {
                "id": true, "identifier": true, "title": true,
                "comments": {"limit": 50, "offset": 50},
            }},
        })
    );
}

fn retrieved(entities: Value) -> Value {
    // The text form of these replies is not JSON.
    json!({
        "content": [{"type": "text", "text": "entities:\n -\n  type: Issue"}],
        "structuredContent": {"entities": entities},
    })
}

fn issue_entity() -> Value {
    json!({
        "entityName": "Issue", "type": "Issue", "id": ISSUE_ID, "identifier": "APP-21",
        "title": "Old title", "description": null, "status": "Backlog",
        "url": "https://linear.app/sample/issue/APP-21/old-title",
        "customerRequests": [{"id": OTHER_ID}],
    })
}

#[test]
fn an_issue_read_answers_with_one_matching_issue_and_only_the_fields_it_asked_for() {
    let linear = LinearTools::default();
    let read = |id: &str| {
        linear
            .prepare_read(LINEAR_READ_ISSUE, input(json!({"id": id})))
            .unwrap()
    };
    let answer = linear
        .project_read(&read("APP-21"), retrieved(json!([issue_entity()])))
        .unwrap();
    let issue: Value = serde_json::from_str(&answer.text).unwrap();
    assert_eq!(issue["title"], "Old title");
    assert!(issue.get("customerRequests").is_none());
    assert_eq!(answer.target.as_deref(), Some("APP-21"));
    assert_eq!(
        answer.link.as_deref(),
        Some("https://linear.app/sample/issue/APP-21/old-title")
    );

    let missing = linear
        .project_read(&read("APP-22"), retrieved(json!([])))
        .err()
        .unwrap();
    assert_eq!(missing.why.to_string(), "Linear did not find this issue.");
    let mut project = issue_entity();
    project["type"] = json!("Project");
    for wrong in [
        json!([project]),
        json!([issue_entity(), issue_entity()]),
        json!(["APP-21"]),
    ] {
        assert!(
            linear
                .project_read(&read("APP-21"), retrieved(wrong))
                .is_err()
        );
    }
    assert!(
        linear
            .project_read(&read(OTHER_ID), retrieved(json!([issue_entity()])))
            .is_err()
    );
}

#[test]
fn a_renamed_edit_compares_current_values_and_a_comment_names_its_issue() {
    let linear = LinearTools::default();
    let compare = |change: &PreparedChange, issue: Value| {
        let source = change.comparison.as_ref().unwrap();
        let read = linear
            .prepare_read(&source.tool, source.input.clone())
            .unwrap();
        let current = linear.project_comparison(&read, retrieved(json!([issue])))?;
        let item = linear.compared_item(change, &current);
        linear
            .compare(change, current)
            .map(|passages| (passages, item.unwrap()))
    };
    let edit = linear
        .prepare_change(
            "UpdateIssue",
            input(json!({"id": ISSUE_ID, "description": "New text", "state": "Done"})),
        )
        .unwrap();
    let (passages, item) = compare(&edit, issue_entity()).unwrap();
    let shown: Vec<_> = passages
        .iter()
        .map(|passage| {
            (
                passage.label.as_deref().unwrap(),
                passage.before.as_str(),
                passage.after.as_str(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            ("Description", "", "New text"),
            ("Status", "Backlog", "Done")
        ]
    );
    assert_eq!(item.key.as_deref(), Some("APP-21"));
    assert_eq!(
        item.link.as_deref(),
        Some("https://linear.app/sample/issue/APP-21/old-title")
    );

    let comment = linear
        .prepare_change(
            "PostComment",
            input(json!({"issueId": ISSUE_ID, "body": "Text"})),
        )
        .unwrap();
    let (passages, item) = compare(&comment, issue_entity()).unwrap();
    assert!(passages.is_empty());
    assert_eq!(item.title, "Old title");
    assert_eq!(item.key.as_deref(), Some("APP-21"));

    let mut other = issue_entity();
    other["id"] = json!(OTHER_ID);
    let mut unnamed = issue_entity();
    unnamed["identifier"] = json!("not a key");
    assert!(compare(&edit, other.clone()).is_err());
    assert!(compare(&comment, other).is_err());
    assert!(compare(&comment, unnamed).is_err());
}

#[test]
fn a_renamed_change_is_confirmed_only_for_the_approved_destination_and_title() {
    let linear = LinearTools::default();
    let confirms = |tool: &str, given: Value, body: Value| {
        let change = linear.prepare_change(tool, input(given)).unwrap();
        linear
            .project_change(
                &change,
                &[],
                json!({"content": [{"type": "text", "text": "not JSON"}], "structuredContent": body}),
            )
            .is_ok()
    };
    let issue = |id: &str, key: &str, title: &str| json!({"issue": {"id": id, "identifier": key, "title": title}});

    let create = json!({"team": "APP", "title": "New  issue "});
    for (key, title, expected) in [
        ("APP-22", "New issue", true),
        ("OPS-22", "New issue", false),
        ("APP-22", "Another title", false),
    ] {
        let reply = issue(OTHER_ID, key, title);
        assert_eq!(
            confirms("CreateIssue", create.clone(), reply),
            expected,
            "{key} {title}"
        );
    }
    let edit = json!({"id": ISSUE_ID, "title": "New title"});
    for (id, title, expected) in [
        (ISSUE_ID, "New title", true),
        (OTHER_ID, "New title", false),
        (ISSUE_ID, "Old title", false),
    ] {
        let reply = issue(id, "APP-21", title);
        assert_eq!(
            confirms("UpdateIssue", edit.clone(), reply),
            expected,
            "{id} {title}"
        );
    }
    let comment = json!({"issueId": ISSUE_ID, "body": "Text"});
    for (parent, expected) in [
        (json!({"type": "Issue", "id": ISSUE_ID}), true),
        (json!({"type": "Issue", "id": OTHER_ID}), false),
        (json!({"type": "Project", "id": ISSUE_ID}), false),
    ] {
        let reply = json!({"comment": {"id": OTHER_ID, "type": "Comment", "parent": parent}});
        assert_eq!(
            confirms("PostComment", comment.clone(), reply),
            expected,
            "{parent}"
        );
    }
    assert!(!confirms("PostComment", comment, json!({})));
}

#[test]
fn renamed_tools_are_offered_only_with_the_reviewed_input_shape() {
    let linear = LinearTools::default();
    let offered = |tools: &[ToolShape]| -> Vec<&str> {
        let retrieve = tools.iter().find(|tool| tool.name == LINEAR_RETRIEVE);
        LINEAR_ISSUE_READS
            .iter()
            .filter(|read| retrieve.is_some_and(|tool| linear.supports(read.name, &tool.input)))
            .map(|read| read.name)
            .chain(
                LINEAR_CHANGES
                    .iter()
                    .filter(|tool| tool.checked_shape(tools).is_some())
                    .map(|tool| tool.name),
            )
            .collect()
    };
    assert_eq!(
        offered(&current_tools()),
        [
            LINEAR_READ_ISSUE,
            LINEAR_READ_COMMENTS,
            "CreateIssue",
            "UpdateIssue",
            "PostComment"
        ]
    );

    let changed = |name: &str, change: &dyn Fn(&mut Value)| {
        let mut tools = current_tools();
        let tool = tools.iter_mut().find(|tool| tool.name == name).unwrap();
        change(&mut tool.input);
        tools
    };
    // Without the read, neither the edit nor the comment can name its issue.
    let no_selection = changed(LINEAR_RETRIEVE, &|schema| {
        schema["properties"]
            .as_object_mut()
            .unwrap()
            .remove("selectByType");
    });
    assert_eq!(offered(&no_selection), ["CreateIssue"]);
    let all_but = |missing: &str| -> Vec<&str> {
        offered(&current_tools())
            .into_iter()
            .filter(|name| *name != missing)
            .collect()
    };
    let flat_issue = changed("UpdateIssue", &|schema| {
        schema["properties"]["issue"] = json!({"type": "string"});
    });
    assert_eq!(offered(&flat_issue), all_but("UpdateIssue"));
    let anchored = changed("PostComment", &|schema| {
        schema["required"] = json!(["body", "target", "anchor"]);
    });
    assert_eq!(offered(&anchored), all_but("PostComment"));
    let undescribed = changed("CreateIssue", &|schema| *schema = json!({"type": "object"}));
    assert_eq!(offered(&undescribed), all_but("CreateIssue"));
}

fn recorded(name: &str) -> rmcp::model::Tool {
    let shape = current_tools()
        .into_iter()
        .find(|tool| tool.name == name)
        .unwrap();
    serde_json::from_value(json!({"name": name, "inputSchema": shape.input})).unwrap()
}

fn reworked(tool: &rmcp::model::Tool, change: impl FnOnce(&mut Value)) -> rmcp::model::Tool {
    let mut value = serde_json::to_value(tool).unwrap();
    change(&mut value);
    serde_json::from_value(value).unwrap()
}

fn still_on(saved: &rmcp::model::Tool, live: &rmcp::model::Tool) -> bool {
    let connector = LinearTools::default();
    let shape = ToolShape {
        name: saved.name.to_string(),
        kind: connector.kind(&saved.name),
        input: Value::Object((*saved.input_schema).clone()),
        output: None,
    };
    crate::reads::remote::verified_tool(&connector, &saved.name, &shape, std::slice::from_ref(live))
}

#[test]
fn the_sample_inputs_name_every_input_a_change_declares() {
    let connector = LinearTools::default();
    for tool in connector.change_tools() {
        let action = linear_change_tool(&tool.tool).unwrap().action;
        let mut sampled: Vec<String> = sample_inputs(action)
            .iter()
            .flat_map(|input| input.keys().cloned())
            .collect();
        sampled.sort();
        sampled.dedup();
        let mut declared: Vec<String> = tool.input["properties"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        declared.sort();
        assert_eq!(sampled, declared, "{}", tool.tool);
    }
}

#[test]
fn every_request_ticketd_sends_is_in_the_samples_of_its_service_tool() {
    let connector = LinearTools::default();
    for tool in LINEAR_CHANGES {
        let samples = connector.sent_requests(tool.wire, &Value::Null).unwrap();
        assert!(!samples.is_empty(), "{}", tool.name);
        for fields in sample_inputs(tool.action) {
            let sent = connector.prepare_change(tool.name, fields).unwrap().input;
            assert!(samples.contains(&sent), "{}", tool.name);
        }
    }
    let reads = connector
        .sent_requests(LINEAR_RETRIEVE, &Value::Null)
        .unwrap();
    assert_eq!(reads.len(), LINEAR_ISSUE_READS.len());
    for read in LINEAR_ISSUE_READS {
        let sent = connector
            .read_arguments(
                read.name,
                &Value::Null,
                input(json!({(read.issue): ISSUE_ID})),
            )
            .unwrap();
        // Only the issue differs between requests for the same read.
        assert!(reads.iter().any(|sample| sample.keys().eq(sent.keys())));
    }
    // Reads that hand the service's own schema to the agent keep the exact match.
    for name in ["get_issue", "list_issues", "ListIssues", "search_issues"] {
        assert!(
            connector.sent_requests(name, &Value::Null).is_none(),
            "{name}"
        );
    }
}

#[test]
fn a_reworded_linear_change_stays_on() {
    for name in ["UpdateIssue", "CreateIssue", "PostComment"] {
        let saved = recorded(name);
        let live = reworked(&saved, |tool| {
            tool["description"] = json!("Now described differently.");
            tool["inputSchema"]["properties"]["brandNewOption"] = json!({"type": "boolean"});
        });
        assert!(still_on(&saved, &live), "{name}");
    }
}

#[test]
fn a_linear_change_to_an_input_ticketd_sends_turns_it_off() {
    let saved = recorded("UpdateIssue");
    assert!(!still_on(
        &saved,
        &reworked(&saved, |tool| {
            tool["inputSchema"]["properties"]["brandNewOption"] = json!({"type": "boolean"});
            tool["inputSchema"]["required"]
                .as_array_mut()
                .unwrap()
                .push(json!("brandNewOption"));
        })
    ));
    assert!(!still_on(
        &saved,
        &reworked(&saved, |tool| {
            tool["inputSchema"]["properties"]["issue"]["required"] = json!(["id", "key"]);
        })
    ));
    assert!(!still_on(
        &saved,
        &reworked(&saved, |tool| {
            tool["inputSchema"]["properties"]["title"]["maxLength"] = json!(3);
        })
    ));
}

#[test]
fn a_reworded_issue_read_stays_on_and_a_changed_selection_goes_off() {
    let saved = recorded(LINEAR_RETRIEVE);
    let live = reworked(&saved, |tool| {
        tool["description"] = json!("Retrieve records.");
        tool["inputSchema"]["properties"]["entities"]["description"] = json!("Which.");
    });
    assert!(still_on(&saved, &live));
    let live = reworked(&saved, |tool| {
        tool["inputSchema"]["properties"]["entities"]["maxItems"] = json!(1);
    });
    assert!(!still_on(&saved, &live));
}
