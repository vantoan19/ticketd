use super::*;
use std::{fs, os::unix::fs::PermissionsExt, time::Duration};
use ticketd_connectors::{FolderRemote, reads::ReadCaller};
use ticketd_core::{
    ChatObservation, NewChat, Workspace, WorkspaceSession,
    app_channel::AppReply,
    connector_calls::{CallState, ChangeOwner, ConnectorAction, ToolChoice},
    connector_setup::{ConnectorId, ToolKind},
    source::ExtensionRegistry,
};

const TOOL: &str = r#"{"name":"post_update","inputSchema":{"type":"object"},"annotations":{"readOnlyHint":false}}"#;
const PROGRAM: &str = r#"
while IFS= read -r request; do
    id=$(printf '%s\n' "$request" | /usr/bin/sed -E 's/.*"id":([0-9]+).*/\1/')
    method=$(printf '%s\n' "$request" | /usr/bin/sed -E 's/.*"method":"([^"]+)".*/\1/')
    case "$method" in
        initialize) result='{"protocolVersion":"2024-11-05","capabilities":{"tools":{}},"serverInfo":{"name":"fixture","version":"1"}}';;
        tools/list) result="{\"tools\":[$TOOL]}";;
        tools/call)
            printf 'sent\n' >> "$PLUGIN_DATA/calls"
            while [ ! -f "$PLUGIN_DATA/release" ]; do /bin/sleep 0.05; done
            result='{"content":[{"type":"text","text":"Posted"}]}';;
        *) continue;;
    esac
    printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$result"
done
"#;

#[tokio::test]
async fn desktop_shutdown_gives_a_dispatched_program_change_time_to_reply() {
    for (release, expected, note) in [
        (true, CallState::Made, "made."),
        (false, CallState::NotConfirmed, "not confirmed."),
    ] {
        let fixture = tempfile::tempdir().unwrap();
        let folder = fixture.path().join("plugin");
        fs::create_dir(&folder).unwrap();
        fs::write(
            folder.join("plugin.json"),
            r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json","name":"shutdown-fixture"}"#,
        )
        .unwrap();
        fs::write(
            folder.join("mcp.json"),
            r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json","mcpServers":{"fixture":{"type":"stdio","command":"./server","extensions":{"dev.ticketd":{"tools":{"post_update":{"kind":"send"}}}}}}}"#,
        )
        .unwrap();
        let program = folder.join("server");
        fs::write(&program, format!("#!/bin/sh\nTOOL='{TOOL}'\n{PROGRAM}")).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();

        let sources = Arc::new(ExtensionRegistry::new(fixture.path().join("extensions")));
        let registry = sources.plugins();
        let path = fixture.path().join("workspace.sqlite3");
        drop(Workspace::open(&path).unwrap());
        let session = WorkspaceSession::for_file_with_memory_keys(path.clone()).unwrap();
        let prepared = registry.prepare(&folder).unwrap();
        let plugin = registry
            .add(prepared, &session.workspace().unwrap())
            .unwrap();
        let entry = plugin.folder.servers[0].clone();
        let connector = ConnectorId::from_plugin(&plugin.folder, &entry.name).unwrap();
        let calls = plugin
            .installed
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("plugin-data/shutdown-fixture/calls");
        let remote =
            FolderRemote::new(registry.clone(), plugin.clone(), entry.clone(), Vec::new()).unwrap();
        let inventory = serde_json::from_str::<Vec<_>>(&format!("[{TOOL}]")).unwrap();
        let tools = remote.review_inventory(&inventory).unwrap();
        let pending = session
            .read(|workspace| {
                workspace.begin_program_connector_sign_in(
                    plugin.clone(),
                    &entry,
                    Default::default(),
                )
            })
            .unwrap();
        session
            .write(|workspace| {
                workspace.complete_program_connector_sign_in(
                    pending,
                    &registry,
                    tools.clone(),
                    None,
                )
            })
            .unwrap();
        let owner = session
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
                Ok(ChangeOwner {
                    chat_id: chat.id,
                    run_id: None,
                    generation: workspace.chat_change_cursor()?.0,
                })
            })
            .unwrap();
        let broker = broker(Arc::new(move || session.workspace()), true).unwrap();
        let remote = FolderRemote::new(registry.clone(), plugin, entry, tools).unwrap();
        broker.register_remote_connector(Arc::new(remote), true);
        let key = broker
            .tool_settings(connector.as_str())
            .unwrap()
            .into_iter()
            .next()
            .unwrap()
            .key;
        broker
            .choose_tools(
                connector.as_str(),
                ToolKind::Send,
                Some(key),
                ToolChoice::Allow,
            )
            .unwrap();
        let command = ConnectorAction::Call {
            connector: connector.as_str().into(),
            tool: "post_update".into(),
            input: serde_json::Map::new(),
            set: Vec::new(),
            again: false,
        }
        .command()
        .unwrap();
        let id = command.id;
        let admission = ReadAdmission {
            caller: ReadCaller {
                chat_id: owner.chat_id.clone(),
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
            unattended_refusal: None,
            change_approval: None,
        };
        let waiting = tokio::spawn(broker.clone().answers(admission, command));
        tokio::time::timeout(Duration::from_secs(5), async {
            while !calls.exists() {
                assert!(
                    !waiting.is_finished(),
                    "the program did not receive the change"
                );
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        let quitting =
            tokio::task::spawn_blocking(move || shutdown(None, Some(&broker), Some(&sources)));
        assert!(matches!(
            waiting.await.unwrap(),
            AppReply::Error { code, .. } if code == "inactive_session"
        ));
        if release {
            fs::write(calls.with_file_name("release"), "").unwrap();
        }
        quitting.await.unwrap().unwrap();

        let workspace = Workspace::open(&path).unwrap();
        let outcome = workspace
            .connector_change_result(&owner, id)
            .unwrap()
            .unwrap();
        assert_eq!(outcome.state, expected);
        let notes = workspace
            .pending_connector_change_notes(&owner.chat_id)
            .unwrap();
        assert_eq!(notes.len(), 1);
        assert!(notes[0].1.contains(note));
        assert_eq!(fs::read_to_string(calls).unwrap(), "sent\n");
    }
}
