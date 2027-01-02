use super::*;
use std::{io::Write, os::unix::fs::PermissionsExt};
use ticketd_core::{
    ChatObservation, NewChat,
    app_channel::AppReply,
    connector_calls::{CallPage, CallState, ConnectorAction, ToolChoice},
    connector_setup::ProgramAccount,
    plugins::CheckState,
};

use crate::reads::{ReadAdmission, ReadCaller};

#[tokio::test]
async fn installed_check_runs_only_safe_reads_with_the_saved_binding() {
    let fixture = tempfile::tempdir().unwrap();
    let folder = fixture.path().join("plugin");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("plugin.json"), r#"{
        "$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json","name":"check-fixture"
    }"#).unwrap();
    fs::write(folder.join("mcp.json"), r#"{
        "$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json",
        "mcpServers":{"fixture":{"type":"stdio","command":"./server","extensions":{"dev.ticketd":{
            "signIn":{"CHECK_KEY":{"title":"Key","secret":true},"CHECK_SITE":{"title":"Site","secret":false}},
            "tickets":{"place":"Project"},
            "tools":{
                "write_change":{"kind":"change","now":"read_now"},
                "write_add":{"kind":"send","now":"read_now"},
                "write_other":{"kind":"change","now":"read_check"},
                "read_check":{"kind":"read"}
            }
        }}}}
    }"#).unwrap();
    let empty = json!({"type":"object"});
    let required = |field: &str| {
        json!({
            "type":"object", "required":[field], "properties":{(field): {"type":"string"}}
        })
    };
    let inventory = [
        ("read_check", true, empty.clone()),
        ("read_with_input", true, required("id")),
        ("_internal", true, empty.clone()),
        (
            "write_change",
            false,
            json!({"type":"object","properties":{"id":{"type":"string"},"status":{"type":"string"}}}),
        ),
        (
            "write_add",
            false,
            json!({"type":"object","properties":{"id":{"type":"string"},"message":{"type":"string"}}}),
        ),
        ("read_now", true, required("id")),
        ("write_other", false, empty.clone()),
        ("tickets_me", true, empty.clone()),
        ("tickets_places", true, empty),
        ("tickets_list", true, required("place")),
        ("tickets_get", true, required("id")),
        ("tickets_comments", true, required("id")),
        (
            "tickets_create",
            false,
            json!({"type":"object",
            "required":["place","title","body","once"],
            "properties":{"place":{"type":"string"},"title":{"type":"string"},
                          "body":{"type":"string"},"once":{"type":"string"}}}),
        ),
    ]
    .map(|(name, read, input)| {
        json!({
            "name":name,"inputSchema":input,"annotations":{"readOnlyHint": read}
        })
    });
    let tools = serde_json::to_string(&inventory).unwrap();
    let server = folder.join("server");
    let mut file = fs::File::create(&server).unwrap();
    writeln!(file, "#!/bin/sh\nTOOLS='{tools}'").unwrap();
    writeln!(file, "{PROGRAM}").unwrap();
    drop(file);
    fs::set_permissions(&server, fs::Permissions::from_mode(0o755)).unwrap();

    let registry_root = fixture.path().join("extensions");
    let registry = ExtensionRegistry::new(registry_root.clone()).plugins();
    let db = fixture.path().join("workspace.sqlite3");
    let workspace = Workspace::open(&db).unwrap();
    let approved = registry
        .add(registry.prepare(&folder).unwrap(), &workspace)
        .unwrap();
    drop(workspace);
    let entry = approved.folder.servers[0].clone();
    let id = ConnectorId::from_plugin(&approved.folder, &entry.name).unwrap();
    let session = WorkspaceSession::for_file_with_memory_keys(db).unwrap();
    let broker = Arc::new(crate::reads::ReadBroker::new(
        Arc::new({
            let session = session.clone();
            move || session.workspace()
        }),
        Default::default(),
    ));
    let adapter = FolderRemote::new(
        registry.clone(),
        approved.clone(),
        entry.clone(),
        Vec::new(),
    )
    .unwrap();
    broker.register_remote_connector(Arc::new(adapter), true);
    let approval = approved.approval_id();
    let findings = broker
        .check_connection(id.as_str(), Some(&approval), None)
        .await;
    assert_eq!(findings.len(), 1);
    assert!(findings[0].message.contains("Connect this service"));
    let calls = approved
        .installed
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("plugin-data/check-fixture/calls");
    assert!(!calls.exists());

    let adapter = FolderRemote::new(
        registry.clone(),
        approved.clone(),
        entry.clone(),
        Vec::new(),
    )
    .unwrap();
    let inventory: Vec<Tool> = serde_json::from_str(&tools).unwrap();
    let tools = adapter.review_inventory(&inventory).unwrap();
    let pending = session
        .read(|workspace| {
            workspace.begin_program_connector_sign_in(
                approved.clone(),
                &entry,
                BTreeMap::from([
                    ("CHECK_KEY".into(), "private-fixture-key".into()),
                    ("CHECK_SITE".into(), "expected-fixture-site".into()),
                ]),
            )
        })
        .unwrap();
    session
        .write(|workspace| {
            workspace.complete_program_connector_sign_in(
                pending,
                &registry,
                tools.clone(),
                Some(ProgramAccount {
                    id: "fixture".into(),
                    name: "Fixture".into(),
                }),
            )
        })
        .unwrap();
    let adapter = FolderRemote::new(registry.clone(), approved, entry, tools).unwrap();
    broker.register_remote_connector(Arc::new(adapter), true);
    let creation = broker
        .tool_settings(id.as_str())
        .unwrap()
        .into_iter()
        .find(|setting| setting.key.tool == "tickets_create")
        .unwrap();
    assert_eq!(creation.key.kind, ToolKind::Change);
    assert!(creation.review.is_none());
    let agent = session
        .write(|workspace| workspace.create_new_automation_agent())
        .unwrap();
    let automation =
        serde_json::to_value(broker.automation_connectors(&agent.id).unwrap()).unwrap();
    let connector = automation
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == id.as_str())
        .unwrap();
    let tools = connector["tools"].as_array().unwrap();
    assert!(tools.iter().any(|tool| tool["tool"] == "tickets_create"));
    assert!(
        !tools
            .iter()
            .any(|tool| tool["tool"] == "read_now" || tool["tool"] == "tickets_me")
    );

    for (name, kind) in [
        ("write_change", ToolKind::Change),
        ("write_add", ToolKind::Send),
    ] {
        let setting = broker
            .tool_settings(id.as_str())
            .unwrap()
            .into_iter()
            .find(|setting| setting.key.tool == name)
            .unwrap();
        broker
            .choose_tools(id.as_str(), kind, Some(setting.key), ToolChoice::Allow)
            .unwrap();
    }

    let chat = session
        .write(|workspace| {
            let chat = workspace.create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: fixture.path().display().to_string(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )?;
            workspace.record_chat_observations(
                &chat.id,
                vec![ChatObservation::TurnStarted {
                    turn_id: "test-turn".into(),
                    native_turn_id: None,
                    origin: None,
                    harness: None,
                    native_session_id: None,
                }],
            )?;
            Ok(chat.id)
        })
        .unwrap();
    let admission = ReadAdmission {
        caller: ReadCaller {
            chat_id: chat,
            participant_id: None,
            run_id: None,
            agent_id: None,
            turn_id: Some("test-turn".into()),
            advice_lead_chat_id: None,
        },
        while_current: Arc::new(|effect| {
            effect();
            true
        }),
        change_approval: None,
        unattended_refusal: None,
    };
    let search = ConnectorAction::Tools {
        words: String::new(),
    }
    .command()
    .unwrap();
    let AppReply::Success { output } = broker.clone().answers(admission.clone(), search).await
    else {
        panic!("expected the public tool list");
    };
    let visible: Vec<_> = output
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["tool"].as_str().unwrap())
        .collect();
    assert!(visible.contains(&"write_change"));
    assert!(visible.contains(&"read_check"));
    assert!(!visible.contains(&"read_now"));
    assert!(!visible.iter().any(|name| name.starts_with("tickets_")));

    let call = |tool: &str| {
        ConnectorAction::Call {
            connector: id.as_str().into(),
            tool: tool.into(),
            input: Input::new(),
            set: Vec::new(),
            again: false,
        }
        .command()
        .unwrap()
    };
    for private in ["tickets_me", "tickets_create", "read_now"] {
        let reply = broker
            .clone()
            .answers(admission.clone(), call(private))
            .await;
        let AppReply::Success { output } = reply else {
            panic!("expected denial for {private}: {reply:?}");
        };
        let page: CallPage = serde_json::from_value(output).unwrap();
        assert!(
            page.why.unwrap().contains("no reviewed read tool"),
            "{private}"
        );
    }
    let invalid = broker
        .clone()
        .answers(admission.clone(), call("write_change"))
        .await;
    assert!(
        matches!(invalid, AppReply::Error { ref code, .. } if code == "invalid_input"),
        "{invalid:?}"
    );
    assert!(!calls.exists());

    let findings = broker
        .check_connection(id.as_str(), Some(&approval), None)
        .await;
    assert_eq!(
        fs::read_to_string(&calls).unwrap(),
        "read_check\ntickets_me\ntickets_places\ntickets_list\ntickets_get\ntickets_comments\n",
        "{findings:?}",
    );
    let failed: Vec<_> = findings
        .iter()
        .filter(|finding| finding.state == CheckState::Fix)
        .collect();
    assert_eq!(failed.len(), 1, "{findings:?}");
    assert_eq!(failed[0].tool.as_deref(), Some("read_check"));
    assert_eq!(
        failed[0].message,
        "Continue without using this connector result."
    );
    let source_samples: Vec<_> = findings
        .iter()
        .filter(|finding| finding.state == CheckState::Passed)
        .filter_map(|finding| finding.tool.as_deref())
        .filter(|tool| tool.starts_with("tickets_"))
        .collect();
    assert_eq!(
        source_samples,
        [
            "tickets_me",
            "tickets_places",
            "tickets_list",
            "tickets_get",
            "tickets_comments"
        ]
    );

    fs::write(calls.with_file_name("expanded"), "").unwrap();
    let expanded = broker
        .check_connection(id.as_str(), Some(&approval), None)
        .await;
    assert_eq!(expanded.len(), 1, "{expanded:?}");
    assert_eq!(expanded[0].state, CheckState::Fix);
    assert!(
        expanded[0].message.contains("live tools changed"),
        "{expanded:?}"
    );
    assert_eq!(
        fs::read_to_string(&calls).unwrap(),
        "read_check\ntickets_me\ntickets_places\ntickets_list\ntickets_get\ntickets_comments\n",
        "the check did not sample the newly advertised tool",
    );
    let report = serde_json::to_string(&findings).unwrap();
    assert!(!report.contains("private-fixture-key"));
    assert!(!report.contains("synthetic-private-ticket-title"));

    fs::remove_file(calls.with_file_name("expanded")).unwrap();
    let previous_calls = fs::read_to_string(&calls).unwrap();
    for (mode, why) in [
        ("changed", "item changed since the approval"),
        ("binary", "comparison"),
    ] {
        fs::write(calls.with_file_name("comparison-mode"), mode).unwrap();
        let command = ConnectorAction::Call {
            connector: id.as_str().into(),
            tool: "write_change".into(),
            input: json!({"id":mode}).as_object().unwrap().clone(),
            set: Vec::new(),
            again: false,
        }
        .command()
        .unwrap();
        let reply = broker.clone().answers(admission.clone(), command).await;
        let AppReply::Success { output } = reply else {
            panic!("expected change receipt: {reply:?}");
        };
        let page: CallPage = serde_json::from_value(output).unwrap();
        assert_eq!(page.state, CallState::NotMade, "{mode}: {:?}", page.why);
        assert!(
            page.why.as_deref().unwrap().contains(why),
            "{mode}: {:?}",
            page.why
        );
    }
    let all_calls = fs::read_to_string(&calls).unwrap();
    assert_eq!(
        &all_calls[previous_calls.len()..],
        "read_now\nread_now\nread_now\n",
        "the comparison was read again and no change was sent",
    );
    for (mode, tool, input, expected, calls_after) in [
        (
            "empty",
            "write_change",
            json!({"id":"empty","status":"Open"}),
            CallState::NotMade,
            "read_now\n",
        ),
        (
            "title-only",
            "write_change",
            json!({"id":"title-only","status":"Open"}),
            CallState::NotMade,
            "read_now\n",
        ),
        (
            "read-error",
            "write_change",
            json!({"id":"read-error","status":"Open"}),
            CallState::NotMade,
            "read_now\n",
        ),
        (
            "failed",
            "write_change",
            json!({"id":"failed","status":"Open"}),
            CallState::Made,
            "read_now\nread_now\nwrite_change\n",
        ),
        (
            "canceled",
            "write_change",
            json!({"id":"canceled","status":"Open"}),
            CallState::Made,
            "read_now\nread_now\nwrite_change\n",
        ),
        (
            "title-only",
            "write_add",
            json!({"id":"parent","message":"New comment"}),
            CallState::Made,
            "read_now\nread_now\nwrite_add\n",
        ),
    ] {
        fs::write(calls.with_file_name("comparison-mode"), mode).unwrap();
        let previous_calls = fs::read_to_string(&calls).unwrap().len();
        let command = ConnectorAction::Call {
            connector: id.as_str().into(),
            tool: tool.into(),
            input: input.as_object().unwrap().clone(),
            set: Vec::new(),
            again: false,
        }
        .command()
        .unwrap();
        let reply = broker.clone().answers(admission.clone(), command).await;
        let AppReply::Success { output } = reply else {
            panic!("expected change receipt: {reply:?}");
        };
        let page: CallPage = serde_json::from_value(output).unwrap();
        assert_eq!(page.state, expected, "{mode}: {:?}", page.why);
        assert_eq!(
            &fs::read_to_string(&calls).unwrap()[previous_calls..],
            calls_after
        );
    }
}

const PROGRAM: &str = r#"
[ "$CHECK_KEY" = "private-fixture-key" ] && [ "$CHECK_SITE" = "expected-fixture-site" ] || exit 3
ISSUE='{"id":"id-1","place":"place-1","url":"https://example.test/issue/1","name":"T-1","title":"synthetic-private-ticket-title","state":"open","created":"2025-01-01T00:00:00Z","updated":"2025-01-01T00:00:00Z"}'
while IFS= read -r request; do
    id=$(printf '%s\n' "$request" | /usr/bin/sed -E 's/.*"id":([0-9]+).*/\1/')
    method=$(printf '%s\n' "$request" | /usr/bin/sed -E 's/.*"method":"([^"]+)".*/\1/')
    case "$method" in
        initialize) result='{"protocolVersion":"2024-11-05","capabilities":{"tools":{}},"serverInfo":{"name":"fixture","version":"1"}}';;
        tools/list)
            advertised="$TOOLS"
            if [ -f "$PLUGIN_DATA/expanded" ]; then
                extra='{"name":"new_read","inputSchema":{"type":"object"},"annotations":{"readOnlyHint":true}}'
                advertised="${TOOLS%]}, $extra]"
            fi
            result="{\"tools\":$advertised}";;
        tools/call)
            name=$(printf '%s\n' "$request" | /usr/bin/sed -E 's/.*"name":"([^"]+)".*/\1/')
            printf '%s\n' "$name" >> "$PLUGIN_DATA/calls"
            case "$name" in
                read_check) reply="{\"value\":\"$CHECK_KEY\"}";;
                read_now)
                    mode=$(/bin/cat "$PLUGIN_DATA/comparison-mode")
                    status=canceled
                    if [ -f "$PLUGIN_DATA/comparison-read" ]; then status=Open; fi
                    : > "$PLUGIN_DATA/comparison-read"
                    content='{"type":"text","text":"DOC-7"}'
                    if [ "$mode" = "binary" ]; then
                        content="$content,"'{"type":"image","data":"AA==","mimeType":"image/png"}'
                    fi
                    case "$mode" in
                        empty) item='{}';;
                        title-only) item='{"title":"DOC-7"}';;
                        failed|canceled) item="{\"title\":\"DOC-7\",\"status\":\"$mode\"}";;
                        *) item="{\"title\":\"DOC-7\",\"status\":\"$status\"}";;
                    esac
                    is_error=false
                    if [ "$mode" = "read-error" ]; then is_error=true; fi
                    result="{\"content\":[$content],\"structuredContent\":$item,\"isError\":$is_error}"
                    printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$result"
                    continue;;
                write_change|write_add) reply='{"id":"DOC-7"}';;
                tickets_me) reply='{"id":"fixture","name":"Fixture"}';;
                tickets_places) reply='{"items":[{"id":"place-1","name":"Fixture Project"}]}';;
                tickets_list) reply="{\"items\":[$ISSUE]}";;
                tickets_get) reply="$ISSUE";;
                tickets_comments) reply='{"items":[]}';;
                *) exit 2;;
            esac
            result="{\"content\":[],\"structuredContent\":$reply}";;
        *) continue;;
    esac
    printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$result"
done
"#;
