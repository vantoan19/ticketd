#![allow(clippy::unwrap_used)]

use super::*;

const SITE: &str = "https://mori.atlassian.net";

fn args(value: Value) -> Input {
    value.as_object().unwrap().clone()
}

fn mcp(value: Value) -> Value {
    json!({"content": [{"type": "text", "text": value.to_string()}]})
}

#[test]
fn jira_comments_supply_ticket_text_and_the_approved_reply_has_a_link() {
    let connector = Atlassian;
    let read = connector
        .prepare_read(
            "listJiraIssueComments",
            args(json!({
                "cloudId": SITE, "issueIdOrKey": "APP-21"
            })),
        )
        .unwrap();
    let source = connector.project_read(&read, mcp(json!({
        "comments":[{"id":"101","body":"Add a keyboard shortcut.","author":{"emailAddress":"private@example.test"}}],
        "startAt":0,"total":1
    }))).unwrap();
    assert!(source.text.contains("Add a keyboard shortcut."));
    assert!(!source.text.contains("private@example.test"));
    assert_eq!(
        source.link.as_deref(),
        Some("https://mori.atlassian.net/browse/APP-21")
    );

    let reply = connector.prepare_change("addOrEditJiraIssueComment", args(json!({
        "cloudId": SITE, "issueIdOrKey": "APP-21", "commentBody": "Shipped in the keyboard update."
    }))).unwrap();
    assert_eq!(
        reply.input,
        args(json!({
            "cloudId": SITE, "issueIdOrKey": "APP-21", "commentBody": "Shipped in the keyboard update."
        }))
    );
    assert!(connector.prepare_change("addOrEditJiraIssueComment", args(json!({
        "cloudId": SITE, "issueIdOrKey": "APP-21", "commentBody": "Overwrite", "commentId": "101"
    }))).is_err());
    let result = connector
        .project_change(
            &reply,
            &[],
            mcp(json!({
                "id":"102","body":"Shipped in the keyboard update."
            })),
        )
        .unwrap();
    assert_eq!(
        result.link.as_deref(),
        Some("https://mori.atlassian.net/browse/APP-21?focusedCommentId=102")
    );
}

#[test]
fn confluence_compares_unique_passages_and_requires_the_fresh_version() {
    let connector = Atlassian;
    let change = connector
        .prepare_change(
            "updateConfluenceContent",
            args(json!({
                "cloudId": SITE,"pageId":"718","version":4,
                "passages":[{"old":"Ship focus first.","new":"Ship focus and shortcuts first."},
                            {"old":"Release: June.","new":"Release: July."}]
            })),
        )
        .unwrap();
    let read = connector
        .prepare_read(
            "getConfluenceContent",
            args(json!({
                "cloudId": SITE, "pageId": "718"
            })),
        )
        .unwrap();
    let snapshot = |version, markdown| {
        connector
            .project_read(
                &read,
                mcp(json!({
                    "id":"718","title":"Keyboard launch","version":{"number":version},
                    "body":{"markdown":{"value":markdown}}
                })),
            )
            .unwrap()
    };
    let markdown = "# Plan\n\nShip focus first.\n\nRelease: June.";
    assert_eq!(
        connector.compare(&change, snapshot(4, markdown)).unwrap(),
        vec![
            ConnectorChangePassage {
                label: Some("Plan".into()),
                before: "Ship focus first.".into(),
                after: "Ship focus and shortcuts first.".into()
            },
            ConnectorChangePassage {
                label: Some("Plan".into()),
                before: "Release: June.".into(),
                after: "Release: July.".into()
            },
        ]
    );
    assert!(connector.compare(&change, snapshot(5, markdown)).is_err());
    assert!(
        connector
            .compare(
                &change,
                snapshot(4, "Ship focus first. Ship focus first. Release: June.")
            )
            .is_err()
    );
    assert!(
        connector
            .project_change(
                &change,
                &[],
                mcp(json!({"id":"718","version":{"number":5}}))
            )
            .is_err()
    );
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
    let edit = connector
        .prepare_change(
            "editJiraIssue",
            args(json!({
                "cloudId":SITE,"issueIdOrKey":"APP-21","fields":{"summary":"New keyboard shortcuts"}
            })),
        )
        .unwrap();
    let issue = connector
        .prepare_read(
            "getJiraIssue",
            args(json!({
                "cloudId":SITE,"issueIdOrKey":"APP-21"
            })),
        )
        .unwrap();
    let snapshot = connector
        .project_read(
            &issue,
            mcp(json!({
                "key":"APP-21","fields":{"summary":"Keyboard draft","status":{"name":"Open"}}
            })),
        )
        .unwrap();
    assert_eq!(
        connector.compare(&edit, snapshot).unwrap(),
        vec![ConnectorChangePassage {
            label: Some("Summary".into()),
            before: "Keyboard draft".into(),
            after: "New keyboard shortcuts".into()
        }]
    );
    assert!(
        connector
            .project_read(
                &issue,
                mcp(json!({"key":"APP-22","fields":{"summary":"Other issue"}}))
            )
            .is_err()
    );
}

#[test]
fn jira_reports_a_transition_only_when_its_approved_status_is_returned() {
    let connector = Atlassian;
    let input = args(json!({
        "cloudId":SITE,"issueIdOrKey":"APP-21","transition":{"id":"31"}
    }));
    let change = connector.prepare_change(JIRA_STATUS, input).unwrap();
    let read = connector
        .prepare_read(
            JIRA_ISSUE,
            change.comparison.as_ref().unwrap().input.clone(),
        )
        .unwrap();
    let issue = connector
        .project_read(
            &read,
            mcp(json!({
                "key":"APP-21","fields":{"summary":"Keyboard draft","status":{"name":"Open"}},
                "transitions":[{"id":"31","to":{"name":"Done"}}]
            })),
        )
        .unwrap();
    let approved = connector.compare(&change, issue).unwrap();
    let reply = |status| {
        mcp(json!({
            "key":"APP-21","fields":{"summary":"Keyboard draft","status":{"name":status}},
            "transition":{"id":"31"}
        }))
    };
    assert!(
        connector
            .project_change(&change, &approved, reply("Open"))
            .is_err()
    );
    assert!(
        connector
            .project_change(&change, &approved, reply("Done"))
            .is_ok()
    );
}

#[test]
fn jira_comparisons_distinguish_no_description_from_the_word_empty() {
    let connector = Atlassian;
    let change = connector
        .prepare_change(
            JIRA_EDIT,
            args(json!({
                "cloudId":SITE,"issueIdOrKey":"APP-21","fields":{"description":"New text"}
            })),
        )
        .unwrap();
    let read = connector
        .prepare_read(
            JIRA_ISSUE,
            change.comparison.as_ref().unwrap().input.clone(),
        )
        .unwrap();
    let compare = |description| {
        let before = connector.project_read(&read, mcp(json!({
            "key":"APP-21","fields":{"summary":"Keyboard draft","status":{"name":"Open"},"description":description}
        }))).unwrap();
        connector.compare(&change, before).unwrap()
    };
    assert_ne!(compare(Value::Null), compare(json!("Empty")));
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
    let page_edit = connector
        .prepare_change(
            "updateConfluenceContent",
            args(json!({
                "cloudId": SITE,"pageId":"718","version":4,
                "passages":[{"old":"Ship focus first.","new":"Ship focus and shortcuts first."}]
            })),
        )
        .unwrap();
    let page = connector
        .prepare_read(
            "getConfluenceContent",
            args(json!({"cloudId": SITE, "pageId": "718"})),
        )
        .unwrap();
    let page_now = connector
        .project_read(
            &page,
            mcp(json!({
                "id":"718","title":"Keyboard launch","version":{"number":4},
                "body":{"markdown":{"value":"# Plan\n\nShip focus first."}}
            })),
        )
        .unwrap();
    let named = connector.compared_item(&page_edit, &page_now).unwrap();
    assert_eq!(named.title, "Keyboard launch");
    assert_eq!(named.target.as_deref(), Some("“Keyboard launch”"));

    let issue_edit = connector
        .prepare_change(
            "editJiraIssue",
            args(json!({
                "cloudId":SITE,"issueIdOrKey":"APP-21","fields":{"summary":"New keyboard shortcuts"}
            })),
        )
        .unwrap();
    assert_eq!(issue_edit.target, "APP-21");
    let issue = connector
        .prepare_read(
            "getJiraIssue",
            args(json!({"cloudId":SITE,"issueIdOrKey":"APP-21"})),
        )
        .unwrap();
    let issue_now = connector
        .project_read(
            &issue,
            mcp(json!({
                "key":"APP-21","fields":{"summary":"Keyboard draft","status":{"name":"Open"}}
            })),
        )
        .unwrap();
    let named = connector.compared_item(&issue_edit, &issue_now).unwrap();
    assert_eq!(named.title, "Keyboard draft");
    assert_eq!(named.target, None);
}
