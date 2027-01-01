#![allow(clippy::unwrap_used)]

use super::*;
use crate::builtins::setup_fixture::atlassian_tools;

const SITE: &str = "https://mori.atlassian.net";

fn args(value: Value) -> Input {
    value.as_object().unwrap().clone()
}

fn mcp(value: Value) -> Value {
    json!({"content": [{"type": "text", "text": value.to_string()}]})
}

/// The service's own envelope around every reply.
fn reply(value: Value) -> Value {
    mcp(json!({"data": value}))
}

/// Reads an issue as the service answers now, with one description format.
fn issue(summary: &str, status: &str, description: &str, format: &str) -> ReadAnswer {
    let read = Atlassian
        .prepare_read(
            JIRA_ISSUE,
            args(json!({"cloudId": SITE, "issueIdOrKey": "APP-21"})),
        )
        .unwrap();
    Atlassian
        .project_read(
            &read,
            reply(json!({
                "appliedContentFormat": format, "id": "10018", "key": "APP-21",
                "fields": {
                    "summary": summary, "description": description,
                    "status": {"name": status, "statusCategory": {"name": "To Do"}}
                }
            })),
        )
        .unwrap()
}

fn read(tool: &str, input: Value) -> PreparedRead {
    let mut input = args(input);
    input.insert("cloudId".into(), json!(SITE));
    Atlassian.prepare_read(tool, input).unwrap()
}

/// Reads a page the way a change is compared with it.
fn page(snapshot: &str, html: &str) -> ReadAnswer {
    let read = read(CONFLUENCE_PAGE, json!({"pageId":"718","format":"html"}));
    Atlassian
        .project_read(
            &read,
            reply(json!({
                "id":"718","type":"page","title":"Keyboard launch","status":"current","spaceId":"65",
                "snapshotToken":snapshot,"detail":"full","body":{"format":"html","value":html},
                "metadata":{"version":{"by":{"displayName":"Private Person"}}}
            })),
        )
        .unwrap()
}

const PAGE: &str = concat!(
    r#"<h1 data-local-id="c1d1">Plan</h1><p data-local-id="a5e1">Ship focus first.</p>"#,
    r#"<ul data-local-id="b2f4"><li data-local-id="b3a0"><p data-local-id="b4c9">Menu</p></li></ul>"#,
    r#"<h2 data-local-id="d7e2">Dates</h2><p data-local-id="e8f3">Release: June.</p>"#,
);

fn change(tool: &str, input: Value) -> PreparedChange {
    let mut input = args(input);
    input.insert("cloudId".into(), json!(SITE));
    Atlassian.prepare_change(tool, input).unwrap()
}

#[test]
fn jira_comments_supply_ticket_text_and_the_approved_reply_has_a_link() {
    let connector = Atlassian;
    let read = connector
        .prepare_read(
            JIRA_COMMENTS,
            args(json!({"cloudId": SITE, "issueIdOrKey": "APP-21"})),
        )
        .unwrap();
    let source = connector.project_read(&read, reply(json!({
        "startAt":0,"maxResults":1,"total":2,"isLast":false,"appliedContentFormat":"markdown",
        "comments":[{"id":"101","body":"Add a keyboard shortcut.","author":{"displayName":"Private Person"}}]
    }))).unwrap();
    assert!(source.text.contains("Add a keyboard shortcut."));
    assert!(source.text.contains(r#""hasMore": true"#));
    assert!(!source.text.contains("Private Person"));
    assert_eq!(
        source.link.as_deref(),
        Some("https://mori.atlassian.net/browse/APP-21")
    );

    let input =
        json!({"issueIdOrKey": "APP-21", "commentBody": "Shipped in the *keyboard* update."});
    let comment = change(JIRA_COMMENT, input);
    assert!(connector.prepare_change(JIRA_COMMENT, args(json!({
        "cloudId": SITE, "issueIdOrKey": "APP-21", "commentBody": "Overwrite", "commentId": "101"
    }))).is_err());
    // Jira returns the text in its own Markdown.
    let made = reply(json!({
        "message":"Comment added to APP-21 successfully","commentId":"102",
        "body":"Shipped in the _keyboard_ update.","appliedContentFormat":"markdown",
        "jsmCommentType":"publicComment"
    }));
    let result = connector.project_change(&comment, &[], made).unwrap();
    assert_eq!(
        result.link.as_deref(),
        Some("https://mori.atlassian.net/browse/APP-21?focusedCommentId=102")
    );
}

#[test]
fn confluence_shows_each_changed_block_and_requires_the_same_snapshot() {
    let connector = Atlassian;
    let edit = |blocks: Value| {
        change(
            CONFLUENCE_EDIT,
            json!({"pageId":"718","snapshot":"v:4","blocks":blocks}),
        )
    };
    let approved = edit(json!([
        {"id":"a5e1","html":r#"<p data-local-id="a5e1">Ship focus and shortcuts first.</p>"#},
        {"id":"e8f3","html":""}
    ]));
    assert_eq!(
        approved.input,
        args(json!({
            "cloudId":SITE,"contentId":"718","snapshotToken":"v:4","edits":[
                {"name":"replaceNode","localId":"a5e1",
                 "value":r#"<p data-local-id="a5e1">Ship focus and shortcuts first.</p>"#},
                {"name":"deleteNode","localId":"e8f3"}
            ]
        }))
    );
    assert_eq!(
        connector.compare(&approved, page("v:4", PAGE)).unwrap(),
        [
            (
                "Plan",
                "Ship focus first.",
                "Ship focus and shortcuts first."
            ),
            ("Dates", "Release: June.", ""),
        ]
        .map(|(label, before, after)| ConnectorChangePassage {
            label: Some(label.into()),
            before: before.into(),
            after: after.into(),
        })
    );
    assert!(connector.compare(&approved, page("v:5", PAGE)).is_err());
    for blocks in [
        json!([{"id":"missing","html":"<p>New</p>"}]),
        json!([{"id":"a5e1","html":"<p>Ship focus first.</p>"}]),
        json!([{"id":"a5e1","html":"<p>One</p>"},{"id":"a5e1","html":"<p>Two</p>"}]),
        // The second block is inside the first.
        json!([{"id":"b2f4","html":""},{"id":"b4c9","html":"<p>New</p>"}]),
    ] {
        let edit = edit(blocks);
        assert!(connector.compare(&edit, page("v:4", PAGE)).is_err());
    }

    let sent = |value| connector.project_change(&approved, &[], reply(value));
    let content = |id: &str, status: &str| {
        json!({
            "ok":true,"content":{"id":id,"type":"page","title":"Keyboard launch","status":status,"version":{"number":5}},
            "snapshot":{"token":"v:5"}
        })
    };
    let made = sent(content("718", "current")).unwrap();
    assert!(made.text.contains(r#""snapshot": "v:5""#));
    assert_eq!(made.link, Some(approved.place.clone()));
    let mut live_doc = content("718", "draft");
    live_doc["content"]["type"] = json!("live_doc");
    assert!(sent(live_doc).is_ok());
    for wrong in [
        content("719", "current"),
        content("718", "draft"),
        // A refused edit still arrives as a successful call.
        json!({"ok":false,"reason":"snapshot_stale","currentSnapshotToken":"v:5"}),
    ] {
        assert!(sent(wrong).is_err());
    }
}

#[test]
fn confluence_reads_name_their_page_and_leave_out_people() {
    let connector = Atlassian;
    let plain = read(CONFLUENCE_PAGE, json!({"pageId":"718"}));
    let sent = connector
        .read_arguments(CONFLUENCE_PAGE, &Value::Null, plain.input.clone())
        .unwrap();
    assert_eq!(
        sent,
        args(json!({"cloudId":SITE,"contentId":"718","content_format":"markdown","detail":"full"}))
    );
    let answer = |id: &str, format: &str| {
        connector.project_read(
            &plain,
            reply(json!({
                "id":id,"type":"page","title":"Keyboard launch","spaceId":"65","snapshotToken":"v:4",
                "body":{"format":format,"value":"# Plan"}
            })),
        )
    };
    assert!(answer("718", "markdown").unwrap().text.contains("# Plan"));
    assert!(answer("719", "markdown").is_err());
    assert!(answer("718", "html").is_err());
    assert!(!page("v:4", PAGE).text.contains("Private Person"));

    let comments = read(CONFLUENCE_COMMENTS, json!({"pageId":"718"}));
    let listed = |page: &str| {
        connector.project_read(
            &comments,
            reply(json!({
                "ok":true,"nextCursor":"next","comments":[{
                    "id":"901","commentType":"footer","parentContentId":page,
                    "authorAccountId":"private-person","body":{"format":"markdown","value":"Looks **good**."}
                }]
            })),
        )
    };
    let found = listed("718").unwrap().text;
    assert!(found.contains("Looks **good**."));
    assert!(found.contains(r#""hasMore": true"#));
    assert!(found.contains("pageId=718&focusedCommentId=901"));
    assert!(!found.contains("private-person"));
    assert!(listed("719").is_err());

    let search = read(CONFLUENCE_SEARCH, json!({"cql":"text ~ focus"}));
    let found = connector
        .project_read(
            &search,
            reply(json!({
                "results":[
                    {"id":"718","type":"page","title":"Keyboard launch","excerpt":"Ship focus"},
                    {"id":"902","type":"attachment","title":"focus.png"}
                ],
                "totalSize":4,"hasMore":true,"cursor":"next"
            })),
        )
        .unwrap()
        .text;
    assert_eq!(
        serde_json::from_str::<Value>(&found).unwrap(),
        json!({
            "results":[{
                "id":"718","title":"Keyboard launch",
                "url":"https://mori.atlassian.net/wiki/pages/viewpage.action?pageId=718"
            }],
            "nextPageToken":null,"hasMore":true
        })
    );
}

#[test]
fn confluence_creates_only_the_approved_page_and_comment() {
    let connector = Atlassian;
    let new = change(
        CONFLUENCE_CREATE,
        json!({"spaceId":"65","title":"Plan","body":"One **line**."}),
    );
    assert_eq!(
        new.input,
        args(json!({
            "cloudId":SITE,"parent":{"spaceId":"65"},"contentType":"page","title":"Plan",
            "body":{"format":"markdown","value":"One **line**."}
        }))
    );
    let made = |title: &str, space: &str| {
        connector.project_change(
            &new,
            &[],
            reply(json!({
                "ok":true,"contentType":"page","snapshot":{"token":"v:1"},
                "content":{"id":"720","type":"page","title":title,"status":"current","spaceId":space}
            })),
        )
    };
    let page = made("Plan", "65").unwrap();
    assert!(page.link.unwrap().ends_with("pageId=720"));
    // Confluence numbers a title that is already taken. The answer gives the real one.
    assert!(made("Plan (2)", "65").unwrap().text.contains("Plan (2)"));
    assert!(made("Plan (draft)", "65").is_err());
    assert!(made("Other", "65").is_err());
    assert!(made("Plan", "66").is_err());

    let comment = change(
        CONFLUENCE_COMMENT,
        json!({"pageId":"718","commentBody":"Looks good."}),
    );
    assert_eq!(
        comment.input,
        args(json!({
            "cloudId":SITE,"contentId":"718","commentType":"footer",
            "body":{"format":"markdown","value":"Looks good."}
        }))
    );
    let made = |page: &str| {
        let value = json!({
            "ok":true,"comment":{"id":"901","commentType":"footer","parentContentId":page}
        });
        connector.project_change(&comment, &[], reply(value))
    };
    let link = made("718").unwrap().link.unwrap();
    assert!(link.ends_with("pageId=718&focusedCommentId=901"));
    assert!(made("719").is_err());
}

#[test]
fn every_reviewed_tool_fits_the_service_and_a_changed_one_is_refused() {
    for entry in ATLASSIAN_TOOLS {
        let [tool] = &atlassian_tools(&[entry.name])[..] else {
            panic!("{} was not recorded", entry.name)
        };
        let schema = &tool["inputSchema"];
        assert!(supports(entry.name, schema), "{}", entry.name);

        let mut extra = schema.clone();
        extra["required"]
            .as_array_mut()
            .unwrap()
            .push(json!("workspace"));
        assert!(!supports(entry.name, &extra), "{}", entry.name);

        for field in sample_request(entry.name).unwrap().keys() {
            let mut renamed = schema.clone();
            let fields = renamed["properties"].as_object_mut().unwrap();
            let old = fields.remove(field).unwrap();
            fields.insert(format!("{field}New"), old);
            assert!(!supports(entry.name, &renamed), "{} {field}", entry.name);
        }
    }
}

#[test]
fn an_atlassian_probe_checks_the_same_sites_and_identifies_silent_expiry() {
    let connector = Atlassian;
    let first = json!({"id":"2a962466-22df-4b8d-a96e-cc6b91d74cde","url":SITE,"scopes":["write:jira-work","read:jira-work"]});
    let second =
        json!({"id":"373deec8-8449-490a-829e-069f41f73c2e","url":"https://sister.atlassian.net"});
    let response = mcp(json!([first, second]));
    let saved = site_binding(&sites(&response).unwrap());
    let reordered = mcp(json!([second, first]));
    let input = args(json!({"cloudId": SITE}));
    assert!(
        connector
            .check_session_probe(&reordered, Some(&input), Some(&saved))
            .is_ok()
    );
    let current = json!({"url":SITE, "cloudId":first["id"], "scopes":first["scopes"]});
    let nested = mcp(json!({"data":{"resources":[second, current]}}));
    assert!(
        connector
            .check_session_probe(&nested, Some(&input), Some(&saved))
            .is_ok()
    );
    for invalid in [
        json!({"resources":[first, second], "data":{"resources":[]}}),
        json!({"data":{"resources":[first, current]}}),
        json!({"data":{"resources":[second, current],"partial":true}}),
        json!({"data":{"resources":[second, {"url":SITE,"cloudId":first["id"],"id":first["id"], "scopes":first["scopes"]}]}}),
        json!({"data":{"resources":[first, second]}, "error":{"code":"invalid_token"}}),
    ] {
        assert!(
            connector
                .check_session_probe(&mcp(invalid), Some(&input), Some(&saved))
                .is_err()
        );
    }
    let outside = args(json!({"cloudId":"https://other.atlassian.net"}));
    assert!(
        matches!(connector.check_session_probe(&response, Some(&outside), Some(&saved)), Err(SessionProbeError::Refused(error)) if error.code == "blocked")
    );
    assert!(matches!(
        connector.check_session_probe(&mcp(json!([first])), Some(&input), Some(&saved)),
        Err(SessionProbeError::Reconnect)
    ));
    assert!(matches!(
        connector.check_session_probe(&mcp(json!([])), Some(&input), Some(&saved)),
        Err(SessionProbeError::Expired)
    ));
    assert!(
        matches!(connector.check_session_probe(&mcp(json!({"unknown":[]})), Some(&input), Some(&saved)), Err(SessionProbeError::Refused(error)) if error.code == "atlassian_unexpected_reply")
    );
}

#[test]
fn jira_shows_old_and_new_values_from_the_same_site_and_issue() {
    let connector = Atlassian;
    let edit = change(
        JIRA_EDIT,
        json!({"issueIdOrKey":"APP-21","fields":{"description":"New *text*.","summary":"New keyboard shortcuts"}}),
    );
    assert_eq!(
        edit.input,
        args(json!({
            "cloudId":SITE,"issueIdOrKey":"APP-21","contentFormat":"markdown","fields":[
                {"id":"description","value":"New *text*."},
                {"id":"summary","value":"New keyboard shortcuts"}
            ]
        }))
    );
    let passages = connector
        .compare(
            &edit,
            issue("Keyboard draft", "To Do", "Old text.", "markdown"),
        )
        .unwrap();
    assert_eq!(
        passages,
        [
            ("Description", "Old text.", "New *text*."),
            ("Summary", "Keyboard draft", "New keyboard shortcuts"),
        ]
        .map(|(label, before, after)| ConnectorChangePassage {
            label: Some(label.into()),
            before: before.into(),
            after: after.into(),
        })
    );

    let edited = |key, summary| {
        reply(json!({
            "id":"10018","key":key,"appliedContentFormat":"markdown","fields":{
                "summary":summary,"description":"New _text_.","status":{"name":"To Do"},
                "reporter":{"emailAddress":"private@example.test"}
            }
        }))
    };
    let made = connector
        .project_change(&edit, &passages, edited("APP-21", "New keyboard shortcuts"))
        .unwrap();
    assert!(!made.text.contains("private@example.test"));
    for wrong in [
        edited("APP-22", "New keyboard shortcuts"),
        edited("APP-21", "Keyboard draft"),
        // A refused edit still arrives as a successful call.
        reply(json!({
            "error":"EDIT_FAILED","status":400,"message":"Jira rejected the edit request.",
            "problems":[{"field":"summary"}]
        })),
    ] {
        assert!(connector.project_change(&edit, &passages, wrong).is_err());
    }
}

#[test]
fn jira_creates_an_issue_only_in_the_approved_project() {
    let connector = Atlassian;
    let new = change(
        JIRA_CREATE,
        json!({"projectKey":"APP","issueType":"Task","summary":"Shortcuts","description":"One **line**."}),
    );
    assert_eq!(
        new.input,
        args(json!({
            "cloudId":SITE,"projectKey":"APP","issueType":"Task","summary":"Shortcuts",
            "description":"One **line**.","contentFormat":"markdown"
        }))
    );
    let made = |value| connector.project_change(&new, &[], reply(value));
    assert_eq!(
        made(json!({"id":"10018","key":"APP-22"}))
            .unwrap()
            .link
            .as_deref(),
        Some("https://mori.atlassian.net/browse/APP-22")
    );
    assert!(made(json!({"id":"10018","key":"OTHER-22"})).is_err());
    assert!(made(json!({"error":"CREATE_FAILED","status":400,"key":"APP-22"})).is_err());
}

#[test]
fn jira_asks_for_html_when_markdown_would_drop_part_of_a_description() {
    let rich = r#"<div data-type="panel-info"><p>In a panel</p></div>"#;
    let edit = |format: Option<&str>| {
        let mut input = json!({"issueIdOrKey":"APP-21","fields":{"description":"<p>New text</p>"}});
        if let Some(format) = format {
            input["contentFormat"] = json!(format);
        }
        change(JIRA_EDIT, input)
    };
    let compare = |change: &PreparedChange| {
        Atlassian.compare(change, issue("Keyboard draft", "To Do", rich, "html"))
    };
    assert_eq!(
        compare(&edit(None)).unwrap_err().code,
        "atlassian_rich_description"
    );
    assert_eq!(compare(&edit(Some("html"))).unwrap()[0].before, rich);
    // The summary holds no formatting, so it can still change on its own.
    let summary = change(
        JIRA_EDIT,
        json!({"issueIdOrKey":"APP-21","fields":{"summary":"New"}}),
    );
    assert!(!summary.input.contains_key("contentFormat"));
    assert_eq!(compare(&summary).unwrap().len(), 1);
}

#[test]
fn jira_reports_a_status_change_only_when_its_approved_status_is_returned() {
    let connector = Atlassian;
    let read = connector
        .prepare_read(
            JIRA_STATUSES,
            args(json!({"cloudId":SITE,"issueIdOrKey":"APP-21"})),
        )
        .unwrap();
    let choices = connector.project_read(&read, reply(json!({"transitions":[
        {"id":"11","name":"Start","to":{"name":"In Progress","statusCategory":{"key":"indeterminate"}}},
        {"id":"31","name":"Finish","to":{"name":"Done","statusCategory":{"key":"done"}}}
    ]}))).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&choices.text).unwrap(),
        json!({"statuses":["In Progress","Done"]})
    );

    let finish = change(
        JIRA_STATUS,
        json!({"issueIdOrKey":"APP-21","status":"done"}),
    );
    assert_eq!(
        finish.input,
        args(json!({"cloudId":SITE,"issueIdOrKey":"APP-21","targetStatus":{"name":"done"}}))
    );
    let now = |status| issue("Keyboard draft", status, "", "markdown");
    let approved = connector.compare(&finish, now("To Do")).unwrap();
    assert_eq!(approved[0].before, "To Do");
    assert!(connector.compare(&finish, now("Done")).is_err());

    let moved = |status| {
        let value = json!({
            "message":"Issue APP-21 transitioned successfully","transitionId":31,"statusName":status
        });
        connector.project_change(&finish, &approved, reply(value))
    };
    assert!(moved("In Progress").is_err());
    assert!(moved("Done").unwrap().text.contains(r#""status": "Done""#));
}

#[test]
fn jira_comparisons_distinguish_no_description_from_the_word_empty() {
    let edit = change(
        JIRA_EDIT,
        json!({"issueIdOrKey":"APP-21","fields":{"description":"New text"}}),
    );
    let compare = |description| {
        let current = issue("Keyboard draft", "To Do", description, "markdown");
        Atlassian.compare(&edit, current).unwrap()
    };
    assert_ne!(compare(""), compare("Empty"));
}

#[test]
fn atlassian_rechecks_product_access_without_depending_on_product_order() {
    let connector = Atlassian;
    let site = |products: Value| {
        mcp(json!({"data":{"resources":[{
            "url":SITE, "cloudId":"2a962466-22df-4b8d-a96e-cc6b91d74cde", "products":products
        }]}}))
    };
    let jira = json!({"id":"jira","access":["read","search"]});
    let pages = json!({"id":"confluence","access":["read"]});
    let active = site_binding(&sites(&site(json!([jira, pages]))).unwrap());
    let input = args(json!({"cloudId":SITE}));
    let check =
        |products| connector.check_session_probe(&site(products), Some(&input), Some(&active));
    assert!(check(json!([pages, jira])).is_ok());
    assert!(check(json!([pages, {"access":["search","read"],"id":"jira"}])).is_ok());
    assert!(matches!(
        check(json!([jira])),
        Err(SessionProbeError::Reconnect)
    ));
    assert!(matches!(
        check(json!([jira,{"id":"confluence","access":["write"]}])),
        Err(SessionProbeError::Reconnect)
    ));
    for invalid in [
        json!([jira, jira]),
        json!([{"id":"jira"}]),
        json!([{"id":"jira","access":null}]),
        json!(["jira"]),
        json!([]),
    ] {
        assert!(matches!(check(invalid), Err(SessionProbeError::Refused(_))));
    }
}

#[test]
fn a_change_names_the_page_by_its_title_and_the_issue_by_the_key_it_was_asked_with() {
    let connector = Atlassian;
    let page_edit = change(
        CONFLUENCE_EDIT,
        json!({"pageId":"718","snapshot":"v:4","blocks":[{"id":"a5e1","html":"<p>New</p>"}]}),
    );
    let named = connector
        .compared_item(&page_edit, &page("v:4", PAGE))
        .unwrap();
    assert_eq!(named.title, "Keyboard launch");
    assert_eq!(named.target.as_deref(), Some("“Keyboard launch”"));

    let issue_edit = change(
        JIRA_EDIT,
        json!({"issueIdOrKey":"APP-21","fields":{"summary":"New keyboard shortcuts"}}),
    );
    assert_eq!(issue_edit.target, "APP-21");
    let now = issue("Keyboard draft", "Open", "", "markdown");
    let named = connector.compared_item(&issue_edit, &now).unwrap();
    assert_eq!(named.title, "Keyboard draft");
    assert_eq!(named.target, None);
}

fn recorded_tool(name: &str) -> rmcp::model::Tool {
    let [tool] = &atlassian_tools(&[name])[..] else {
        panic!("{name} was not recorded")
    };
    serde_json::from_value(tool.clone()).unwrap()
}

/// What a person reviewed: the tool as it was before the service changed it.
fn saved_shape(tool: &rmcp::model::Tool) -> ticketd_core::connector_setup::ToolShape {
    ticketd_core::connector_setup::ToolShape {
        name: tool.name.to_string(),
        kind: Atlassian.kind(&tool.name),
        input: Value::Object((*tool.input_schema).clone()),
        output: tool
            .output_schema
            .as_ref()
            .map(|schema| Value::Object((**schema).clone())),
    }
}

fn changed(tool: &rmcp::model::Tool, change: impl FnOnce(&mut Value)) -> rmcp::model::Tool {
    let mut value = serde_json::to_value(tool).unwrap();
    change(&mut value);
    serde_json::from_value(value).unwrap()
}

fn still_on(saved: &rmcp::model::Tool, live: &rmcp::model::Tool) -> bool {
    crate::reads::remote::verified_tool(
        &Atlassian,
        &saved.name,
        &saved_shape(saved),
        std::slice::from_ref(live),
    )
}

#[test]
fn the_sample_requests_carry_every_input_ticketd_can_send() {
    for entry in ATLASSIAN_TOOLS {
        let samples = Atlassian.sent_requests(entry.name, &Value::Null).unwrap();
        let [full, bare] = &samples[..] else {
            panic!("{} has {} samples", entry.name, samples.len())
        };
        assert!(
            bare.keys().all(|key| full.contains_key(key)),
            "{}",
            entry.name
        );
        // An agent may fill in every input the tool declares.
        let mut fields = sample_fields(entry.name).unwrap();
        for (name, rule) in schema(entry.name)["properties"].as_object().unwrap() {
            fields
                .as_object_mut()
                .unwrap()
                .entry(name.clone())
                .or_insert_with(|| {
                    rule["enum"]
                        .as_array()
                        .map_or(json!("x"), |all| all[all.len() - 1].clone())
                });
        }
        let every = prepared(entry.name, fields).unwrap();
        for key in every.keys() {
            assert!(full.contains_key(key), "{} sends {key}", entry.name);
        }
    }
    assert!(
        Atlassian
            .sent_requests("someNewTool", &Value::Null)
            .is_none()
    );
}

#[test]
fn a_renamed_input_ticketd_never_fills_in_leaves_the_tool_on() {
    // Atlassian renamed createJiraIssue's optional assignToSprint to sprint.
    let live = recorded_tool(JIRA_CREATE);
    let saved = changed(&live, |tool| {
        let fields = tool["inputSchema"]["properties"].as_object_mut().unwrap();
        let sprint = fields.remove("sprint").unwrap();
        fields.insert("assignToSprint".into(), sprint);
    });
    assert_ne!(saved.input_schema, live.input_schema);
    assert!(still_on(&saved, &live));
}

#[test]
fn new_wording_and_an_added_optional_input_leave_the_tool_on() {
    let saved = recorded_tool(JIRA_EDIT);
    let live = changed(&saved, |tool| {
        tool["description"] = json!("Now with more words.");
        tool["inputSchema"]["properties"]["issueIdOrKey"]["description"] = json!("The key.");
        tool["inputSchema"]["properties"]["watchers"] = json!({"type": "array", "items": {}});
    });
    assert!(still_on(&saved, &live));
}

#[test]
fn a_change_to_what_ticketd_sends_turns_the_tool_off() {
    let saved = recorded_tool(JIRA_CREATE);
    let off = |change: fn(&mut Value)| !still_on(&saved, &changed(&saved, change));
    assert!(off(
        |tool| tool["inputSchema"]["properties"]["summary"]["type"] = json!("integer")
    ));
    assert!(off(
        |tool| tool["inputSchema"]["properties"]["summary"]["maxLength"] = json!(10)
    ));
    assert!(off(|tool| {
        tool["inputSchema"]["properties"]["projectKey"]["enum"] = json!(["TEAM"]);
    }));
    assert!(off(|tool| {
        tool["inputSchema"]["properties"]
            .as_object_mut()
            .unwrap()
            .remove("issueType");
    }));
}

#[test]
fn a_new_required_input_turns_the_tool_off() {
    let saved = recorded_tool(JIRA_CREATE);
    let live = changed(&saved, |tool| {
        tool["inputSchema"]["properties"]["workspace"] = json!({"type": "string"});
        tool["inputSchema"]["required"]
            .as_array_mut()
            .unwrap()
            .push(json!("workspace"));
    });
    assert!(!still_on(&saved, &live));
    // Optional for ticketd, so required now changes what it must send.
    let live = changed(&saved, |tool| {
        tool["inputSchema"]["required"]
            .as_array_mut()
            .unwrap()
            .push(json!("description"));
    });
    assert!(!still_on(&saved, &live));
}

#[test]
fn any_other_rule_of_the_whole_input_turns_the_tool_off() {
    let saved = recorded_tool(JIRA_CREATE);
    assert!(!still_on(
        &saved,
        &changed(&saved, |tool| tool["inputSchema"]["additionalProperties"] =
            json!(true))
    ));
    assert!(!still_on(
        &saved,
        &changed(&saved, |tool| tool["inputSchema"]["anyOf"] =
            json!([{"required": ["summary"]}]))
    ));
}

#[test]
fn a_read_that_no_longer_says_it_only_reads_turns_the_tool_off() {
    let saved = recorded_tool(JIRA_ISSUE);
    assert_eq!(Atlassian.kind(JIRA_ISSUE), ToolKind::Read);
    assert!(still_on(&saved, &saved));
    let live = changed(&saved, |tool| {
        tool["annotations"]["readOnlyHint"] = json!(false)
    });
    assert!(!still_on(&saved, &live));
}

#[test]
fn a_tool_the_service_lists_twice_or_not_at_all_is_off() {
    let saved = recorded_tool(JIRA_CREATE);
    let other = recorded_tool(JIRA_EDIT);
    assert!(!crate::reads::remote::verified_tool(
        &Atlassian,
        &saved.name,
        &saved_shape(&saved),
        &[other]
    ));
    let twice = [
        saved.clone(),
        changed(&saved, |tool| tool["description"] = json!("Again")),
    ];
    assert!(!crate::reads::remote::verified_tool(
        &Atlassian,
        &saved.name,
        &saved_shape(&saved),
        &twice
    ));
}

#[test]
fn a_live_schema_the_adapter_cannot_use_turns_the_tool_off() {
    // Renaming an input ticketd sends fails `supports`, which a loose match cannot skip.
    let saved = recorded_tool(JIRA_CREATE);
    let live = changed(&saved, |tool| {
        let fields = tool["inputSchema"]["properties"].as_object_mut().unwrap();
        let summary = fields.remove("summary").unwrap();
        fields.insert("title".into(), summary);
        tool["inputSchema"]["required"] = json!(["cloudId", "projectKey", "title", "issueType"]);
    });
    assert!(!still_on(&saved, &live));
}

#[test]
fn a_changed_output_keeps_the_tool_on_only_while_its_fields_stay() {
    let live = recorded_tool(JIRA_ISSUE);
    let with_output = changed(&live, |tool| {
        tool["outputSchema"] = json!({
            "type": "object", "required": ["key"],
            "properties": {"key": {"type": "string"}, "self": {"type": "string"}}
        });
    });
    // No output before, one now: fine. The other way round: not.
    assert!(still_on(&live, &with_output));
    assert!(!still_on(&with_output, &live));
    let wider = changed(&with_output, |tool| {
        tool["outputSchema"]["properties"]["id"] = json!({"type": "string"});
        tool["outputSchema"]["properties"]["key"]["description"] = json!("The key.");
    });
    assert!(still_on(&with_output, &wider));
    let smaller = changed(&with_output, |tool| {
        tool["outputSchema"]["properties"]
            .as_object_mut()
            .unwrap()
            .remove("self");
    });
    assert!(!still_on(&with_output, &smaller));
    let retyped = changed(&with_output, |tool| {
        tool["outputSchema"]["properties"]["key"]["type"] = json!("integer");
    });
    assert!(!still_on(&with_output, &retyped));
}

#[test]
fn the_session_probe_always_goes_out_empty_and_survives_harmless_changes() {
    assert_eq!(
        Atlassian.sent_requests(RESOURCES, &Value::Null),
        Some(vec![Input::new()])
    );
    let saved = recorded_tool(RESOURCES);
    assert!(still_on(
        &saved,
        &changed(&saved, |tool| {
            tool["description"] = json!("Lists your sites.");
            tool["inputSchema"]["properties"]["verbose"] = json!({"type": "boolean"});
        })
    ));
    // A required input ticketd would have to send makes the probe impossible.
    assert!(!still_on(
        &saved,
        &changed(&saved, |tool| {
            tool["inputSchema"]["properties"]["verbose"] = json!({"type": "boolean"});
            tool["inputSchema"]["required"] = json!(["verbose"]);
        })
    ));
}
