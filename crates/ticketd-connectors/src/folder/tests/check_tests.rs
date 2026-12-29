use super::*;
use std::{io::Write, os::unix::fs::PermissionsExt};
use ticketd_core::{connector_setup::ProgramAccount, plugins::CheckState};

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
            "tickets":{"place":"Project"}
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
        ("write_change", false, empty.clone()),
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
    let broker = crate::reads::ReadBroker::new(
        Arc::new({
            let session = session.clone();
            move || session.workspace()
        }),
        Default::default(),
    );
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

    let findings = broker
        .check_connection(id.as_str(), Some(&approval), None)
        .await;
    assert_eq!(
        fs::read_to_string(&calls).unwrap(),
        "read_check\ntickets_me\ntickets_places\ntickets_list\ntickets_get\ntickets_comments\n",
        "{findings:?}",
    );
    assert_eq!(
        findings
            .iter()
            .filter(|finding| finding.state == CheckState::Fix)
            .count(),
        1
    );
    let report = serde_json::to_string(&findings).unwrap();
    assert!(!report.contains("private-fixture-key"));
    assert!(!report.contains("synthetic-private-ticket-title"));
}

const PROGRAM: &str = r#"
[ "$CHECK_KEY" = "private-fixture-key" ] && [ "$CHECK_SITE" = "expected-fixture-site" ] || exit 3
ISSUE='{"id":"id-1","place":"place-1","url":"https://example.test/issue/1","name":"T-1","title":"synthetic-private-ticket-title","state":"open","created":"2025-01-01T00:00:00Z","updated":"2025-01-01T00:00:00Z"}'
while IFS= read -r request; do
    id=$(printf '%s\n' "$request" | /usr/bin/sed -E 's/.*"id":([0-9]+).*/\1/')
    method=$(printf '%s\n' "$request" | /usr/bin/sed -E 's/.*"method":"([^"]+)".*/\1/')
    case "$method" in
        initialize) result='{"protocolVersion":"2024-11-05","capabilities":{"tools":{}},"serverInfo":{"name":"fixture","version":"1"}}';;
        tools/list) result="{\"tools\":$TOOLS}";;
        tools/call)
            name=$(printf '%s\n' "$request" | /usr/bin/sed -E 's/.*"name":"([^"]+)".*/\1/')
            printf '%s\n' "$name" >> "$PLUGIN_DATA/calls"
            case "$name" in
                read_check) reply="{\"value\":\"$CHECK_KEY\"}";;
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
