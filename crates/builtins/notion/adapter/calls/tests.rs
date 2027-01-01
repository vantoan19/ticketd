use super::*;

const BRIEF: &str = "c3667537-ef48-490f-9e0a-2765ccd6f796";
const CHILD: &str = "4673bdf1-48b0-471a-bd98-ce692372a48a";
const RESULT: &str = "7a3364d3-3183-42a5-a8d7-d53cd979ef4e";

fn args(value: Value) -> Input {
    value.as_object().unwrap().clone()
}

fn mcp(value: Value) -> Value {
    json!({"content": [{"type": "text", "text": value.to_string()}]})
}

#[test]
fn synthetic_launch_brief_flows_to_a_private_result_and_source_link() {
    let connector = Notion;
    let search = connector
        .prepare_read(SEARCH, args(json!({"query":"Keyboard launch"})))
        .unwrap();
    assert_eq!(
        search.input,
        args(json!({"query":"Keyboard launch","query_type":"internal"}))
    );
    let link = format!(
        "https://acme.notion.site/Keyboard-launch-{}?from=share#details",
        BRIEF.replace('-', "")
    );
    let matches = connector.project_read(&search, mcp(json!({
        "type": "workspace_search",
        "results": [
            {"type":"page", "title":"Keyboard launch", "url":link},
            {"type":"connector","title":"Same words", "url":"https://drive.google.com/file/d/secret"}
        ]
    }))).unwrap();
    let source_link = "https://www.notion.so/c3667537ef48490f9e0a2765ccd6f796";
    assert!(matches.text.contains(source_link));
    assert!(!matches.text.contains("secret"));

    let page = connector
        .prepare_read(FETCH, args(json!({"id":link})))
        .unwrap();
    let comments = connector
        .prepare_read(COMMENTS, args(json!({"page_id":link})))
        .unwrap();
    assert_eq!(page.input["id"], BRIEF);
    assert_eq!(comments.input["page_id"], BRIEF);
    let brief = connector.project_read(&page, mcp(json!({
        "metadata":{"type":"page"}, "url":source_link, "title":"Keyboard launch",
        "text":format!("<page url=\"{source_link}\">\n<content>\n# Keyboard launch\nAdd keyboard shortcuts to the toolbar.\n</content>\n</page>")
    }))).unwrap();
    assert_eq!(brief.link.as_deref(), Some(source_link));
    assert!(
        brief
            .text
            .contains("Add keyboard shortcuts to the toolbar.")
    );
    let comments = connector.project_read(&comments, mcp(json!({
        "results":[{"rich_text":[{"plain_text":"Include a shortcut for closing the menu."}],"created_by":{"person":{"email":"private@example.net"}}}]
    }))).unwrap();
    assert!(
        comments
            .text
            .contains("Include a shortcut for closing the menu.")
    );
    assert!(!comments.text.contains("private@example.net"));

    let markdown =
        format!("## Result\nShip focus and escape shortcuts.\n\n[Source brief]({source_link})");
    let create = connector
        .prepare_change(
            CREATE,
            args(json!({"title":"Keyboard launch result","markdown":markdown})),
        )
        .unwrap();
    assert_eq!(create.place, "Private in Notion");
    assert_eq!(
        create.input,
        args(json!({
            "creation_mode":"draft","pages":[{"properties":{"title":"Keyboard launch result"},"content":markdown}]
        }))
    );
    let created = connector.project_change(&create, &[], mcp(json!({
        "pages":[{"id":RESULT,"url":format!("https://www.notion.so/{}",RESULT.replace('-', ""))}]
    }))).unwrap();
    assert_eq!(
        created.link.as_deref(),
        Some("https://www.notion.so/7a3364d3318342a5a8d7d53cd979ef4e")
    );
}

#[test]
fn a_page_edit_compares_exact_passages_and_withholds_partial_success() {
    let connector = Notion;
    let edit = connector.prepare_change(UPDATE, args(json!({
        "page_id":BRIEF,"passages":[
            {"old":"Ship focus shortcuts first.\nKeep current toolbar labels.","new":"Ship focus and escape shortcuts first.\nKeep toolbar labels."},
            {"old":"Target release: June.","new":"Target release: July."}
        ]
    }))).unwrap();
    let wire = args(json!({
        "page_id":BRIEF,"command":"update_content","allow_deleting_content":false,
        "content_updates":[
            {"old_str":"Ship focus shortcuts first.\nKeep current toolbar labels.","new_str":"Ship focus and escape shortcuts first.\nKeep toolbar labels."},
            {"old_str":"Target release: June.","new_str":"Target release: July."}
        ]
    }));
    assert_eq!(edit.input, wire);

    let page = connector
        .prepare_read(FETCH, args(json!({"id":BRIEF})))
        .unwrap();
    let snapshot = |markdown: &str| {
        connector.project_read(&page, mcp(json!({
            "metadata":{"type":"page"}, "url": page.place, "title":"Keyboard launch", "text":markdown
        }))).unwrap()
    };
    let markdown = format!(
        "# Keyboard launch\n\nShip focus shortcuts first.\nKeep current toolbar labels.\n\nTarget release: June.\n\n<page url=\"https://www.notion.so/{CHILD}\">Research</page>"
    );
    let passages = connector.compare(&edit, snapshot(&markdown)).unwrap();
    assert_eq!(
        passages,
        vec![
            ConnectorChangePassage {
                label: Some("Keyboard launch".into()),
                before: "Ship focus shortcuts first.\nKeep current toolbar labels.".into(),
                after: "Ship focus and escape shortcuts first.\nKeep toolbar labels.".into()
            },
            ConnectorChangePassage {
                label: Some("Keyboard launch".into()),
                before: "Target release: June.".into(),
                after: "Target release: July.".into()
            }
        ]
    );
    assert!(
        connector
            .compare(
                &edit,
                snapshot(&markdown.replace("Ship focus shortcuts first.", "Wait for design."))
            )
            .is_err()
    );
    assert!(connector.compare(&edit, snapshot("Ship focus shortcuts first.\nKeep current toolbar labels.\n\nTarget release: June.")).is_err());

    let warned = connector.project_change(
        &edit,
        &[],
        mcp(json!({
            "page_id":BRIEF,"warnings":[{"code":"fuzzy_match","message":"private provider details"}]
        })),
    );
    let error = warned.err().unwrap();
    assert_eq!(error.code, "notion_change_uncertain");
    assert!(!error.why.to_string().contains("private provider details"));
    assert!(
        connector
            .project_change(
                &edit,
                &[],
                mcp(json!({"object":"async_task","id":"task_123"}))
            )
            .is_err()
    );
}

#[test]
fn comment_confirmation_rejects_conflicting_page_or_outcome_evidence() {
    let connector = Notion;
    let call = connector
        .prepare_change(
            COMMENT,
            args(json!({"page_id":BRIEF,"markdown":"Ship shortcuts."})),
        )
        .unwrap();
    let response = json!({"comment_id":RESULT,"page_id":BRIEF});
    assert!(
        connector
            .project_change(&call, &[], mcp(response.clone()))
            .is_ok()
    );
    for result in [
        mcp(json!({"comment_id":RESULT,"page_id":CHILD})),
        mcp(json!({"comment":{"id":RESULT,"parent":{"type":"page_id","page_id":CHILD}}})),
        json!({"structuredContent":response,"content":[{"type":"text","text":"{\"success\":false}"}]}),
        json!({"structuredContent":response,"content":[{"type":"text","text":json!({"page_id":CHILD}).to_string()}]}),
    ] {
        let error = connector.project_change(&call, &[], result).err().unwrap();
        assert_eq!(error.code, "notion_change_uncertain");
    }
}

#[test]
fn only_the_reviewed_notion_surface_accepts_requests() {
    let connector = Notion;
    assert_eq!(connector.read_tools().len(), 4);
    assert_eq!(connector.change_tools().len(), 3);
    for id in [
        "memory",
        "self",
        "https://drive.google.com/file",
        "https://notion.so.example.com/c3667537ef48490f9e0a2765ccd6f796",
        "https://user@www.notion.so/c3667537ef48490f9e0a2765ccd6f796",
        "http://www.notion.so/c3667537ef48490f9e0a2765ccd6f796",
    ] {
        for (tool, field) in [(FETCH, "id"), (COMMENTS, "page_id")] {
            assert!(
                connector
                    .prepare_read(tool, args(json!({(field):id})))
                    .is_err()
            );
        }
    }
    for tool in [
        "notion-get-self",
        "notion-get-async-task",
        "notion-delete-pages",
        "notion-connector-search",
    ] {
        assert!(connector.prepare_read(tool, Input::new()).is_err());
        assert!(connector.prepare_change(tool, Input::new()).is_err());
    }
    let attempt = args(
        json!({"page_id":BRIEF,"passages":[{"old":"A passage","new":"New passage"}],"command":"replace_content"}),
    );
    assert!(connector.prepare_change(UPDATE, attempt).is_err());
    let attempt = args(
        json!({"page_id":BRIEF,"passages":[{"old":"<page>Research</page>","new":"Replacement"}]}),
    );
    assert!(connector.prepare_change(UPDATE, attempt).is_err());
    assert!(!connector.supports(
        UPDATE,
        &json!({"type":"object","properties":{"page_id":{},"command":{},"content_updates":{}}})
    ));
}

#[test]
fn notion_fetch_requires_a_schema_that_can_accept_the_page_id() {
    let connector = Notion;
    for (shape, supported) in [
        (schema(json!({"id":{"type":"string"}}), &["id"]), true),
        (schema(json!({"id":{}}), &["id"]), true),
        (
            schema(
                json!({"id":{"type":["string","null"]},"workspace":{"type":"string"}}),
                &["id"],
            ),
            true,
        ),
        (
            schema(
                json!({"id":{"type":"string"},"workspace":{"type":"string"}}),
                &["id", "workspace"],
            ),
            false,
        ),
        (schema(json!({"id":{"type":"number"}}), &["id"]), false),
        (
            schema(json!({"id":{"type":"string","maxLength":32}}), &["id"]),
            false,
        ),
        (
            schema(
                json!({"id":{"type":"string","minLength":36,"maxLength":36}}),
                &["id"],
            ),
            true,
        ),
    ] {
        assert_eq!(connector.supports(FETCH, &shape), supported, "{shape}");
    }
}

#[test]
fn notion_creation_keeps_supported_parent_and_private_draft_variants() {
    let mut shape = schema(
        json!({
            "pages":{"type":"array","minItems":1},
            "parent":{"type":"object", "properties":{
                "page_id":{"type":"string","minLength":36}
            },"required":["page_id"],"additionalProperties":false},
            "creation_mode":{"type":"string","enum":["draft"]}
        }),
        &["pages", "parent"],
    );
    assert!(Notion.supports(CREATE, &shape));
    shape["required"] = json!(["pages", "creation_mode"]);
    assert!(Notion.supports(CREATE, &shape));
    shape["maxProperties"] = json!(1);
    assert!(!Notion.supports(CREATE, &shape));
}

#[test]
fn database_quota_uses_the_server_delay_without_echoing_its_message() {
    let connector = Notion;
    let db = connector
        .prepare_read(
            DATABASE,
            args(json!({
                "data_source":"collection://c3667537-ef48-490f-9e0a-2765ccd6f796"
            })),
        )
        .unwrap();
    assert_eq!(
        db.input,
        args(
            json!({"mode":"rows","data_source_url":"collection://c3667537-ef48-490f-9e0a-2765ccd6f796"})
        )
    );
    let fault = json!({"isError": true, "structuredContent": {
        "error":{"code":"usage_limit_reached","retry_after_seconds":91,"message":"private provider details"}
    }});
    let guidance = connector.read_error(&fault).unwrap();
    assert_eq!(
        guidance.why.to_string(),
        "Your Notion workspace has used up its shared database searches for this hour. \
         Try again in 91 seconds."
    );
}

#[test]
fn an_async_update_exposes_only_a_status_request_and_projects_the_final_result() {
    let connector = Notion;
    let change = connector
        .prepare_change(
            UPDATE,
            args(json!({
                "page_id":BRIEF, "passages":[{"old":"Current passage.","new":"Revised passage."}]
            })),
        )
        .unwrap();
    let queued = mcp(
        json!({"object":"async_task","id":"task_123","status":"queued","poll_after_seconds":4,
        "status_url":"https://another-service.example/task_123"}),
    );
    let poll = connector.poll_change(&change, &queued).unwrap();
    assert_eq!(poll.tool, "notion-get-async-task");
    assert_eq!(poll.input, args(json!({"task_id":"task_123"})));
    assert_eq!(poll.delay, Duration::from_secs(4));
    assert!(connector.project_change(&change, &[], queued).is_err());

    let succeeded = |result: Value| {
        mcp(json!({
            "object":"async_task","id":"task_123","status":"succeeded","result":result
        }))
    };
    assert!(connector.change_status_matches(
        &change,
        &poll.input,
        &succeeded(json!({"page_id":BRIEF}))
    ));
    assert!(!connector.change_status_matches(
        &change,
        &poll.input,
        &mcp(json!({
            "object":"async_task","id":"task_other","status":"succeeded","result":{"page_id":BRIEF}
        })),
    ));
    assert!(!connector.change_status_matches(&change, &poll.input, &mcp(json!({"page_id":BRIEF}))));
    let answer = connector
        .project_change(&change, &[], succeeded(json!({"page_id":BRIEF})))
        .unwrap();
    assert_eq!(
        answer.link.as_deref(),
        Some("https://www.notion.so/c3667537ef48490f9e0a2765ccd6f796")
    );
    assert!(
        connector
            .project_change(
                &change,
                &[],
                succeeded(json!({"page_id":BRIEF,"warnings":[{"code":"no_match"}]}))
            )
            .is_err()
    );
    assert!(
        connector
            .poll_change(&change, &mcp(
                json!({"object":"async_task","id":"https://elsewhere.invalid","status":"queued"})
            ))
            .is_none()
    );
}

#[test]
fn notion_update_requires_consistent_page_ids_in_all_reply_parts() {
    let connector = Notion;
    let change = connector
        .prepare_change(
            UPDATE,
            args(json!({
                "page_id":BRIEF, "passages":[{"old":"Current passage.","new":"Revised passage."}]
            })),
        )
        .unwrap();
    let matching = json!({"page_id":BRIEF});
    let matching_task = json!({
        "async_task":{"id":"task_123","status":"succeeded","result":matching}
    });
    let different_task = json!({
        "async_task":{"id":"task_123","status":"succeeded","result":{"page_id":CHILD}}
    });
    for (structured, text) in [
        (matching.clone(), json!({"page_id":CHILD})),
        (matching_task.clone(), different_task),
        (matching_task.clone(), json!({"page_id":CHILD})),
        (
            matching.clone(),
            json!({"url":page_link(Uuid::parse_str(CHILD).unwrap())}),
        ),
    ] {
        let result = json!({"structuredContent":structured, "content":[
            {"type":"text","text":"Update finished"},
            {"type":"text","text":text.to_string()}
        ]});
        assert!(connector.project_change(&change, &[], result).is_err());
    }
    let queued = json!({"object":"async_task","id":"task_123","status":"queued"});
    let poll = connector
        .poll_change(&change, &mcp(queued.clone()))
        .unwrap();
    let wrong_running_page = json!({"structuredContent":queued,"content":[
        {"type":"text","text":json!({"page_id":CHILD}).to_string()}
    ]});
    assert!(
        connector
            .poll_change(&change, &wrong_running_page)
            .is_none()
    );
    assert!(!connector.change_status_matches(&change, &poll.input, &wrong_running_page));

    let result = json!({"structuredContent":matching_task,"content":[
        {"type":"text","text":matching.to_string()}
    ]});
    assert!(connector.project_change(&change, &[], result).is_ok());
}

#[test]
fn an_explicit_destination_and_page_comment_prepare_exact_approval_inputs() {
    let connector = Notion;
    let target = format!("https://www.notion.so/{}", BRIEF.replace('-', ""));
    let create = connector.prepare_change(CREATE, args(json!({
        "title":"Keyboard launch result","markdown":"Ship focus and escape shortcuts.", "parent_page":target
    }))).unwrap();
    assert!(create.place.contains(&target));
    assert_eq!(create.input["parent"], json!({"page_id":BRIEF}));
    assert!(!create.input.contains_key("creation_mode"));
    let comment = connector
        .prepare_change(
            COMMENT,
            args(json!({
                "page_id":target,"markdown":"The result is ready."
            })),
        )
        .unwrap();
    assert_eq!(
        comment.input,
        args(json!({"page_id":BRIEF,"markdown":"The result is ready."}))
    );
    assert_eq!(
        comment.preview,
        Some(ConnectorApprovalPreview::Comment {
            markdown: "The result is ready.".into()
        })
    );
}

#[test]
fn automation_inventory_reports_which_notion_changes_read_the_item_back() {
    use std::sync::Arc;

    use ticketd_core::{
        Workspace, WorkspaceSession,
        connector_setup::{Account, BrowserClientAuth, BrowserGrant, ToolShape},
    };

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("workspace.sqlite3");
    drop(Workspace::open(&path).unwrap());
    let session = WorkspaceSession::for_file_with_memory_keys(path).unwrap();
    let checked = session
        .read(|workspace| {
            let sign_in =
                workspace.begin_plugin_connector_browser_sign_in(PluginConnectorId::Notion)?;
            let tool = |name: &str, kind, properties| ToolShape {
                name: name.into(),
                kind,
                input: schema(properties, &[]),
                output: None,
            };
            sign_in.check_with_account(
                Notion::ADDRESS,
                BrowserGrant {
                    resource: Notion::ADDRESS.into(),
                    token_endpoint: "https://example.test/token".into(),
                    revocation_endpoint: None,
                    client_id: "fixture-client".into(),
                    client_secret: None,
                    auth_method: BrowserClientAuth::None,
                    access_token: "fixture-access-token".into(),
                    refresh_token: None,
                    expires_at: None,
                },
                Account {
                    id: "fixture-person".into(),
                    name: "Fixture Person".into(),
                    workspace_id: "fixture-workspace".into(),
                    workspace: "Fixture Workspace".into(),
                },
                vec![
                    tool(FETCH, ToolKind::Read, json!({"id": {}})),
                    tool(
                        CREATE,
                        ToolKind::Change,
                        json!({"pages": {}, "parent": {}, "creation_mode": {}}),
                    ),
                    tool(
                        UPDATE,
                        ToolKind::Change,
                        json!({
                            "page_id": {}, "command": {}, "content_updates": {},
                            "allow_deleting_content": {"type":"boolean"}
                        }),
                    ),
                    tool(
                        COMMENT,
                        ToolKind::Send,
                        json!({"page_id": {}, "markdown": {}}),
                    ),
                ],
            )
        })
        .unwrap();
    let agent = session
        .write(|workspace| {
            workspace.complete_plugin_connector_sign_in(checked)?;
            workspace.create_new_automation_agent()
        })
        .unwrap();
    let broker =
        crate::reads::ReadBroker::new(Arc::new(move || session.workspace()), Default::default());
    broker.register_remote_connector(Arc::new(Notion), true);

    let inventory = serde_json::to_value(broker.automation_connectors(&agent.id).unwrap()).unwrap();
    let notion = inventory
        .as_array()
        .unwrap()
        .iter()
        .find(|connector| connector["id"] == "notion")
        .unwrap();
    let tools = notion["tools"].as_array().unwrap();
    for (name, can_read_back) in [(UPDATE, true), (CREATE, false), (COMMENT, false)] {
        let tool = tools.iter().find(|tool| tool["tool"] == name).unwrap();
        assert_eq!(tool["can_read_back"], can_read_back, "{name}");
    }
}

#[test]
fn database_reads_accept_checked_direct_and_nested_schemas() {
    let legacy = schema(
        json!({
            "mode": {"type":"string", "enum":["rows","view"]},
            "data_source_url": {"type":"string"},
            "view_url": {"type":"string"}
        }),
        &["mode"],
    );
    let nested = schema(
        json!({
            "data": {
                "anyOf": [
                    schema(json!({"mode":{"type":"string","enum":["sql"]},"query":{"type":"string"}}), &["mode","query"]),
                    schema(json!({"mode":{"type":"string","enum":["view"]},"view_url":{"type":"string"}}), &["mode","view_url"]),
                    schema(json!({"mode":{"type":"string","enum":["rows"]},"data_source_url":{"type":"string"}}), &["mode","data_source_url"])
                ]
            },
            "workspace": {"type":"string"}
        }),
        &["data"],
    );
    for (label, shape) in [("legacy", legacy), ("nested", nested.clone())] {
        with_checked_database_schema(shape, |server, workspace| {
            assert!(
                server
                    .policy_tools(workspace)
                    .unwrap()
                    .iter()
                    .any(|tool| tool.tool == DATABASE),
                "{label}"
            );
            for (field, scheme, mode) in [
                ("data_source", "collection", "rows"),
                ("view", "view", "view"),
            ] {
                let call = server
                    .prepare(
                        DATABASE,
                        args(json!({(field):format!("{scheme}://{BRIEF}")})),
                    )
                    .unwrap();
                assert_eq!(call.target, "a database");
                assert_eq!(call.place, format!("{scheme}://{BRIEF}"));
                assert_eq!(call.input["mode"], mode);
                server
                    .validate_policy_input(workspace, &call.input, DATABASE)
                    .unwrap();
            }
            for unexpected in [
                json!({"data":{"mode":"sql","query":"SELECT 1"}}),
                json!({"data_source":format!("collection://{BRIEF}"),"workspace":"other"}),
                json!({"data_source":format!("collection://{BRIEF}"),"view":format!("view://{BRIEF}")}),
            ] {
                assert!(
                    server.prepare(DATABASE, args(unexpected)).is_err(),
                    "{label}"
                );
            }
        });
    }

    let mut workspace_required = nested.clone();
    workspace_required["required"] = json!(["data", "workspace"]);
    with_checked_database_schema(workspace_required, |server, workspace| {
        assert!(
            server
                .policy_tools(workspace)
                .unwrap()
                .iter()
                .all(|tool| tool.tool != DATABASE)
        );
        let call = server
            .prepare(DATABASE, args(json!({"view":format!("view://{BRIEF}")})))
            .unwrap();
        assert!(
            server
                .validate_policy_input(workspace, &call.input, DATABASE)
                .is_err()
        );
    });

    let mut extra_variant_field = nested.clone();
    extra_variant_field["properties"]["data"]["anyOf"][2]["required"] =
        json!(["mode", "data_source_url", "workspace"]);
    assert!(!Notion.supports(DATABASE, &extra_variant_field));

    let mut only_one_inner_field = nested.clone();
    only_one_inner_field["properties"]["data"]["anyOf"][1]["maxProperties"] = json!(1);
    assert!(!Notion.supports(DATABASE, &only_one_inner_field));

    let mut unsupported = nested;
    unsupported["properties"]["data"]["anyOf"][2]["properties"]["data_source_url"]["type"] =
        json!("number");
    with_checked_database_schema(unsupported, |server, workspace| {
        assert!(
            server
                .policy_tools(workspace)
                .unwrap()
                .iter()
                .all(|tool| tool.tool != DATABASE)
        );
    });
}

fn with_checked_database_schema(
    input: Value,
    verify: impl FnOnce(&dyn crate::reads::ReadServer, &ticketd_core::Workspace),
) {
    use std::sync::Arc;

    use crate::reads::ReadBroker;
    use ticketd_core::{
        Workspace, WorkspaceSession,
        connector_setup::{Account, BrowserClientAuth, BrowserGrant, ToolShape},
    };

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("workspace.sqlite3");
    drop(Workspace::open(&path).unwrap());
    let session = WorkspaceSession::for_file_with_memory_keys(path).unwrap();
    let checked = session
        .read(|workspace| {
            workspace
                .begin_plugin_connector_browser_sign_in(PluginConnectorId::Notion)?
                .check_with_account(
                    Notion::ADDRESS,
                    BrowserGrant {
                        resource: Notion::ADDRESS.into(),
                        token_endpoint: "https://example.test/token".into(),
                        revocation_endpoint: None,
                        client_id: "fixture-client".into(),
                        client_secret: None,
                        auth_method: BrowserClientAuth::None,
                        access_token: "fixture-access-token".into(),
                        refresh_token: None,
                        expires_at: None,
                    },
                    Account {
                        id: "fixture-person".into(),
                        name: "Fixture Person".into(),
                        workspace_id: "fixture-workspace".into(),
                        workspace: "Fixture Workspace".into(),
                    },
                    vec![ToolShape {
                        name: DATABASE.into(),
                        kind: ToolKind::Read,
                        input,
                        output: None,
                    }],
                )
        })
        .unwrap();
    session
        .write(|workspace| workspace.complete_plugin_connector_sign_in(checked))
        .unwrap();

    let workspace = session.workspace().unwrap();
    let broker = ReadBroker::new(Arc::new(move || session.workspace()), Default::default())
        .with_remote_connector(Arc::new(Notion), false);
    let server = broker.server(PluginConnectorId::Notion.as_str()).unwrap();
    verify(server.as_ref(), &workspace);
}

#[test]
fn a_new_page_is_named_by_its_title_and_an_edit_by_the_page_read_back() {
    let connector = Notion;
    let private = connector
        .prepare_change(
            CREATE,
            args(json!({"title":"Keyboard launch result","markdown":"Ship it."})),
        )
        .unwrap();
    assert_eq!(private.target, "“Keyboard launch result”");
    assert_eq!(private.place, "Private in Notion");
    assert_eq!(private.link, None);

    let parent = page_link(Uuid::parse_str(BRIEF).unwrap());
    let under = connector
        .prepare_change(
            CREATE,
            args(json!({
                "title":"Keyboard launch result","markdown":"Ship it.","parent_page":parent
            })),
        )
        .unwrap();
    assert_eq!(under.target, "“Keyboard launch result”");
    assert_eq!(under.link.as_deref(), Some(parent.as_str()));
    assert_ne!(under.link.as_deref(), Some(under.place.as_str()));

    let edit = connector
        .prepare_change(
            UPDATE,
            args(json!({
                "page_id":BRIEF,
                "passages":[{"old":"Target release: June.","new":"Target release: July."}]
            })),
        )
        .unwrap();
    assert_eq!(edit.target, "a page");
    assert_eq!(edit.link.as_deref(), Some(edit.place.as_str()));
    let page = connector
        .prepare_read(FETCH, args(json!({"id":BRIEF})))
        .unwrap();
    let now = connector
        .project_read(
            &page,
            mcp(json!({
                "metadata":{"type":"page"}, "url": page.place,
                "title":"Keyboard launch", "text":"Target release: June."
            })),
        )
        .unwrap();
    let named = connector.compared_item(&edit, &now).unwrap();
    assert_eq!(named.title, "Keyboard launch");
    assert_eq!(named.target.as_deref(), Some("“Keyboard launch”"));
}

fn comment_tool(change: impl FnOnce(&mut Value)) -> rmcp::model::Tool {
    let mut tool = json!({
        "name": COMMENT,
        "inputSchema": {
            "type": "object", "additionalProperties": false,
            "required": ["page_id", "markdown"],
            "properties": {"page_id": {"type": "string"}, "markdown": {"type": "string"}}
        }
    });
    change(&mut tool);
    serde_json::from_value(tool).unwrap()
}

fn comment_stays_on(change: impl FnOnce(&mut Value)) -> bool {
    let saved = comment_tool(|_| {});
    let shape = ticketd_core::connector_setup::ToolShape {
        name: COMMENT.into(),
        kind: Notion.kind(COMMENT),
        input: Value::Object((*saved.input_schema).clone()),
        output: None,
    };
    crate::reads::remote::verified_tool(&Notion, COMMENT, &shape, &[comment_tool(change)])
}

#[test]
fn notions_page_tools_send_only_the_inputs_their_samples_carry() {
    let union = |tool: &str| {
        let mut keys: Vec<String> = Notion
            .sent_requests(tool, &Value::Null)
            .unwrap()
            .iter()
            .flat_map(|request| request.keys().cloned())
            .collect();
        keys.sort();
        keys.dedup();
        keys
    };
    assert_eq!(union(SEARCH), ["query", "query_type"]);
    assert_eq!(union(FETCH), ["id"]);
    assert_eq!(union(COMMENTS), ["page_id"]);
    assert_eq!(union(CREATE), ["creation_mode", "pages", "parent"]);
    assert_eq!(
        union(UPDATE),
        [
            "allow_deleting_content",
            "command",
            "content_updates",
            "page_id"
        ]
    );
    assert_eq!(union(COMMENT), ["markdown", "page_id"]);
    assert!(
        Notion
            .sent_requests("notion-something-new", &Value::Null)
            .is_none()
    );
}

fn database_schemas() -> (Value, Value) {
    let legacy = schema(
        json!({
            "mode": {"type":"string", "enum":["rows","view"]},
            "data_source_url": {"type":"string"},
            "view_url": {"type":"string"}
        }),
        &["mode"],
    );
    let nested = schema(
        json!({"data": {"anyOf": [
            schema(json!({"mode":{"type":"string","enum":["view"]},"view_url":{"type":"string"}}), &["mode","view_url"]),
            schema(json!({"mode":{"type":"string","enum":["rows"]},"data_source_url":{"type":"string"}}), &["mode","data_source_url"])
        ]}}),
        &["data"],
    );
    (legacy, nested)
}

#[test]
fn a_status_check_sends_only_the_task_the_change_returned() {
    let change = Notion
        .prepare_change(
            UPDATE,
            args(json!({
                "page_id":BRIEF, "passages":[{"old":"Current passage.","new":"Revised passage."}]
            })),
        )
        .unwrap();
    let queued = mcp(json!({"object":"async_task","id":"task_9","status":"queued"}));
    let poll = Notion.poll_change(&change, &queued).unwrap();
    let samples = Notion
        .sent_requests(Notion::ASYNC_TASK_TOOL, &Value::Null)
        .unwrap();
    assert_eq!(samples.len(), 1);
    assert!(poll.input.keys().eq(samples[0].keys()));
}

#[test]
fn a_database_query_is_written_for_the_schema_it_comes_with_in_both_modes() {
    let (legacy, nested) = database_schemas();
    let flat = Notion.sent_requests(DATABASE, &legacy).unwrap();
    assert_eq!(flat.len(), 2);
    assert!(flat.iter().all(|request| request.contains_key("mode")));
    assert!(
        flat.iter()
            .any(|request| request.contains_key("data_source_url"))
    );
    assert!(flat.iter().any(|request| request.contains_key("view_url")));
    let wrapped = Notion.sent_requests(DATABASE, &nested).unwrap();
    assert_eq!(wrapped.len(), 2);
    assert!(wrapped.iter().all(|request| request.keys().eq(["data"])));
    // A schema that cannot take a query in either shape gives nothing to send.
    let unusable = schema(json!({"data": {"type": "string"}}), &["data"]);
    assert!(Notion.sent_requests(DATABASE, &unusable).is_none());
}

fn database_tool(input: &Value) -> rmcp::model::Tool {
    serde_json::from_value(json!({"name": DATABASE, "inputSchema": input})).unwrap()
}

fn database_stays_on(saved: &Value, live: &Value) -> bool {
    let shape = ticketd_core::connector_setup::ToolShape {
        name: DATABASE.into(),
        kind: ToolKind::Read,
        input: saved.clone(),
        output: None,
    };
    crate::reads::remote::verified_tool(&Notion, DATABASE, &shape, &[database_tool(live)])
}

#[test]
fn new_wording_keeps_a_database_query_on_but_another_shape_of_request_turns_it_off() {
    let (legacy, nested) = database_schemas();
    for saved in [&legacy, &nested] {
        let mut reworded = saved.clone();
        reworded["properties"]["workspace"] = json!({"type": "string"});
        reworded["description"] = json!("Query a database.");
        assert!(database_stays_on(saved, &reworded));
    }
    // The live schema now asks for the other shape of request.
    assert!(!database_stays_on(&legacy, &nested));
    assert!(!database_stays_on(&nested, &legacy));
    // A narrower field that ticketd sends.
    let mut narrower = legacy.clone();
    narrower["properties"]["mode"]["enum"] = json!(["rows"]);
    assert!(!database_stays_on(&legacy, &narrower));
}

#[test]
fn a_reworded_notion_tool_stays_on_and_a_stricter_one_goes_off() {
    assert!(comment_stays_on(|_| {}));
    assert!(comment_stays_on(|tool| {
        tool["description"] = json!("Adds a comment.");
        tool["inputSchema"]["properties"]["markdown"]["description"] = json!("The text.");
    }));
    assert!(comment_stays_on(|tool| {
        tool["inputSchema"]["properties"]["discussion_id"] = json!({"type": "string"});
    }));
    assert!(!comment_stays_on(|tool| {
        tool["inputSchema"]["properties"]["markdown"]["maxLength"] = json!(10);
    }));
    assert!(!comment_stays_on(|tool| {
        tool["inputSchema"]["properties"]["discussion_id"] = json!({"type": "string"});
        tool["inputSchema"]["required"] = json!(["page_id", "markdown", "discussion_id"]);
    }));
}
