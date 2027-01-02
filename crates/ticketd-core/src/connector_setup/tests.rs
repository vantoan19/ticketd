#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use super::*;
use crate::keys::{Keychain, Keys};
use crate::source::ExtensionRegistry;
use crate::sync::remote::{FakeRemote, RemoteStorage};

const PLANTED: &str = "lin_api_p3_planted_credential";
const REPLACEMENT: &str = "lin_api_p3_replacement_credential";
const ADDRESS: &str = "https://mcp.linear.app/mcp";

#[derive(Default)]
struct MemoryKeychain {
    entries: Mutex<HashMap<Uuid, Vec<u8>>>,
    locked: Mutex<bool>,
    fail_put: Mutex<bool>,
    on_read: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Keychain for MemoryKeychain {
    fn put(&self, id: Uuid, value: &[u8]) -> Result<(), KeychainError> {
        if *self.locked.lock().unwrap() {
            return Err(KeychainError::Locked);
        }
        if *self.fail_put.lock().unwrap() {
            return Err(KeychainError::Failed);
        }
        self.entries.lock().unwrap().insert(id, value.to_vec());
        Ok(())
    }
    fn read(&self, id: Uuid) -> Result<Vec<u8>, KeychainError> {
        if *self.locked.lock().unwrap() {
            return Err(KeychainError::Locked);
        }
        let value = self.entries.lock().unwrap().get(&id).cloned();
        let on_read = self.on_read.lock().unwrap().take();
        if let Some(on_read) = on_read {
            on_read();
        }
        value.ok_or(KeychainError::Missing)
    }
    fn delete(&self, id: Uuid) -> Result<(), KeychainError> {
        if *self.locked.lock().unwrap() {
            return Err(KeychainError::Locked);
        }
        self.entries.lock().unwrap().remove(&id);
        Ok(())
    }
}

fn open(path: &Path, keychain: &Arc<MemoryKeychain>) -> Workspace {
    Workspace::open_with_keys(path, Keys::using(keychain.clone())).unwrap()
}

#[test]
fn built_in_catalog_resolves_wire_names_and_only_checks_hosted_services() {
    let root = tempfile::tempdir().unwrap();
    let workspace = open(&root.path().join("workspace.sqlite3"), &Arc::default());
    for id in PluginConnectorId::ALL {
        let name = id.as_str();
        assert_eq!(serde_json::to_value(id).unwrap(), name);
        assert_eq!(PluginConnectorId::from_name(name), Some(id));
        match id {
            PluginConnectorId::Github | PluginConnectorId::Development => {
                assert_eq!(PluginConnectorId::from_hosted_name(name), None);
            }
            PluginConnectorId::Linear
            | PluginConnectorId::Notion
            | PluginConnectorId::Atlassian => {
                assert_eq!(PluginConnectorId::from_hosted_name(name), Some(id));
                let entry = workspace.plugin_connector(id).unwrap();
                assert_eq!(entry.id, id);
                assert_eq!(entry.sign_in, id.sign_in());
                assert_eq!(entry.status, PluginConnectorStatus::Disconnected);
            }
        }
    }
    for name in [
        "",
        "Notion",
        "plugin:linear:linear",
        "notion.zip",
        "./linear",
    ] {
        assert_eq!(PluginConnectorId::from_name(name), None);
    }
}

fn begin(workspace: &Workspace, key: &str) -> PendingConnectorSignIn {
    workspace
        .begin_plugin_connector_sign_in(PluginConnectorId::Linear, key.to_owned())
        .unwrap()
}

fn sign_in(name: &str) -> SignIn {
    SignIn {
        account: Account {
            id: "verified-person".into(),
            name: name.into(),
            workspace_id: "verified-workspace".into(),
            workspace: "Sunset Studio".into(),
        },
        tools: vec![ToolShape {
            name: "list_issues".into(),
            kind: ToolKind::Read,
            input: serde_json::json!({"type": "object"}),
            output: None,
        }],
    }
}

async fn checked(pending: PendingConnectorSignIn, name: &str) -> CheckedConnectorSignIn {
    pending
        .check(ADDRESS, &sign_in(name), |result, _| {
            Box::pin(async { Ok(result.clone()) })
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn binding_checks_yield_to_a_workspace_release_request() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&path, &keychain);
    workspace
        .complete_plugin_connector_sign_in(checked(begin(&workspace, PLANTED), "Synthetic").await)
        .unwrap();
    let binding = workspace.linear_credentials(ADDRESS).unwrap();
    assert_eq!(binding.check_current(), Ok(()));

    let request = crate::session::ReleaseRequest::new(&path).unwrap();
    assert_eq!(
        binding.check_current(),
        Err(credentials::BINDING_UNAVAILABLE)
    );
    assert_eq!(
        binding.dispatch_current(|| panic!("request left while the Workspace was releasing")),
        Err::<(), _>(credentials::BINDING_UNAVAILABLE)
    );
    drop(request);
    assert_eq!(binding.dispatch_current(|| "sent"), Ok("sent"));
}

#[tokio::test]
async fn change_dispatch_distinguishes_unavailable_binding_from_revoked_tool_choice() {
    use crate::{
        ChatObservation, NewChat,
        connector_calls::{
            ChangeOwner, ChangeStart, ConnectorApproval, NewChange, ReviewedConnectorTool,
            ToolChoice,
        },
    };

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&path, &keychain);
    workspace
        .complete_plugin_connector_sign_in(checked(begin(&workspace, PLANTED), "Synthetic").await)
        .unwrap();
    let binding = workspace.linear_credentials(ADDRESS).unwrap();
    let setting = workspace
        .review_connector_tools(
            "linear",
            &[ReviewedConnectorTool::new(
                "linear",
                "save_issue",
                "Save an issue",
                ToolKind::Change,
                &serde_json::json!({"type": "object"}),
            )],
        )
        .unwrap()
        .remove(0);
    let keys = std::slice::from_ref(&setting.key);
    workspace
        .choose_connector_tools(keys, true, ToolChoice::Allow)
        .unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: root.path().display().to_string(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let turn_id = Uuid::new_v4().to_string();
    workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::TurnStarted {
                turn_id: turn_id.clone(),
                native_turn_id: None,
                origin: None,
                harness: None,
                native_session_id: None,
            }],
        )
        .unwrap();
    let call = NewChange {
        id: Uuid::new_v4(),
        owner: ChangeOwner {
            chat_id: chat.id,
            run_id: None,
            generation: workspace.chat_change_cursor().unwrap().0,
        },
        turn_id,
        participant_id: None,
        agent_id: None,
        advice_lead_chat_id: None,
        connector: "linear".into(),
        tool: setting.key.tool.clone(),
        review: setting.key.clone(),
        fingerprint: [0; 32],
        place: "Fixture project".into(),
        target: "Fixture issue".into(),
        again: false,
    };
    assert!(matches!(
        workspace
            .open_connector_change(&call, false, || true)
            .unwrap(),
        ChangeStart::Opened { .. }
    ));
    let approval = ConnectorApproval {
        call_id: call.id,
        asker: "Fixture agent".into(),
        service: "Linear".into(),
        action: "Save an issue".into(),
        tool_label: None,
        account: None,
        place_title: None,
        place: call.place.clone(),
        before: None,
        preview: None,
        exact: "{}".into(),
        prior_uncertain: false,
        prior_uncertain_call: None,
        tool_review: Some(call.review.clone()),
        always_allow: true,
    };
    assert!(
        workspace
            .claim_connector_change(&call, &approval, false, || true)
            .unwrap()
    );
    assert_eq!(
        workspace.dispatch_connected_change(&call, None, None, &binding, || "sent"),
        Ok(Some("sent"))
    );

    workspace
        .connection
        .execute_batch("ALTER TABLE connector_sign_ins RENAME TO sign_ins_unavailable")
        .unwrap();
    let unsent = || panic!("a denied change reached transport");
    assert_eq!(
        workspace.dispatch_connected_change(&call, None, None, &binding, unsent),
        Err::<Option<()>, _>(credentials::BINDING_UNAVAILABLE)
    );
    workspace
        .connection
        .execute_batch("ALTER TABLE sign_ins_unavailable RENAME TO connector_sign_ins")
        .unwrap();
    workspace
        .choose_connector_tools(keys, true, ToolChoice::Block)
        .unwrap();
    assert_eq!(
        workspace.dispatch_connected_change(&call, None, None, &binding, unsent),
        Ok(None)
    );
    workspace
        .disconnect_plugin_connector(PluginConnectorId::Linear)
        .unwrap();
    assert_eq!(
        workspace.dispatch_connected_change(&call, None, None, &binding, unsent),
        Err(ConnectorCredentialError::SignInAgain)
    );
}

#[tokio::test]
async fn binding_checks_refuse_a_newer_workspace() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&path, &keychain);
    workspace
        .complete_plugin_connector_sign_in(checked(begin(&workspace, PLANTED), "Synthetic").await)
        .unwrap();
    let binding = workspace.linear_credentials(ADDRESS).unwrap();
    assert_eq!(binding.check_current(), Ok(()));

    workspace
        .connection
        .pragma_update(None, "user_version", crate::FORMAT_VERSION + 1)
        .unwrap();
    drop(workspace);
    assert_eq!(
        binding.check_current(),
        Err(credentials::BINDING_UNAVAILABLE)
    );
    assert_eq!(
        binding.dispatch_current(|| panic!("request left against a newer Workspace")),
        Err::<(), _>(credentials::BINDING_UNAVAILABLE)
    );
}

#[tokio::test]
async fn refused_replacement_leaves_the_current_sign_in_and_key_intact() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&path, &keychain);
    assert_eq!(
        workspace.linear_connector().unwrap().status,
        PluginConnectorStatus::Disconnected
    );
    let saved = workspace
        .complete_plugin_connector_sign_in(checked(begin(&workspace, PLANTED), "Riley Hart").await)
        .unwrap();

    let failure = begin(&workspace, REPLACEMENT)
        .check(ADDRESS, &(), |_, _| {
            Box::pin(async { Err(SignInError::Refused) })
        })
        .await
        .err()
        .unwrap();
    assert_eq!(failure.bridge_code(), "sign_in_refused");
    assert_eq!(workspace.linear_connector().unwrap(), saved);
    let entries = keychain.entries.lock().unwrap();
    assert_eq!(entries.len(), 1);
    assert!(entries.values().any(|bytes| bytes == PLANTED.as_bytes()));
}

#[tokio::test]
async fn the_latest_connector_choice_wins_and_displaced_keys_are_cleaned_up() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&path, &keychain);

    let stale = checked(begin(&workspace, PLANTED), "Riley Hart").await;
    let winning = checked(begin(&workspace, REPLACEMENT), "Mika Vale").await;
    let mut second = open(&path, &keychain);
    second.complete_plugin_connector_sign_in(winning).unwrap();
    let refused = workspace
        .complete_plugin_connector_sign_in(stale)
        .unwrap_err();
    assert_eq!(refused.bridge_code(), "connector_changed");
    assert_eq!(
        workspace.linear_connector().unwrap().account.unwrap().name,
        "Mika Vale"
    );
    {
        let entries = keychain.entries.lock().unwrap();
        assert_eq!(entries.len(), 1);
        assert!(
            entries
                .values()
                .any(|bytes| bytes == REPLACEMENT.as_bytes())
        );
    }

    let stale = checked(begin(&workspace, PLANTED), "Riley Hart").await;
    let disconnected = second
        .disconnect_plugin_connector(PluginConnectorId::Linear)
        .unwrap();
    assert_eq!(disconnected.status, PluginConnectorStatus::Disconnected);
    assert_eq!(disconnected.account, None);
    assert_eq!(
        workspace
            .complete_plugin_connector_sign_in(stale)
            .unwrap_err()
            .bridge_code(),
        "connector_changed"
    );
    assert!(keychain.entries.lock().unwrap().is_empty());
}

#[test]
fn program_sign_in_distinguishes_locked_and_removed_keys() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("program");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(
        folder.join("plugin.json"),
        r#"{
        "$schema": "https://agent-plugins.org/schemas/1.1.0/plugin.schema.json",
        "name": "program"
    }"#,
    )
    .unwrap();
    std::fs::write(
        folder.join("mcp.json"),
        r#"{
        "$schema": "https://agent-plugins.org/schemas/1.1.0/mcp.schema.json",
        "mcpServers": {
            "fixture": {
                "type": "stdio",
                "command": "fixture",
                "extensions": {"dev.ticketd": {
                    "signIn": {"API_TOKEN": {"title": "API token", "secret": true}}
                }}
            }
        }
    }"#,
    )
    .unwrap();
    let registry = ExtensionRegistry::new(root.path().join("extensions")).plugins();
    let keychain = Arc::new(MemoryKeychain::default());
    let path = root.path().join("workspace.sqlite3");
    let mut workspace = open(&path, &keychain);
    let plugin = registry
        .add(registry.prepare(&folder).unwrap(), &workspace)
        .unwrap();
    let server = &plugin.folder.servers[0];
    let pending = workspace
        .begin_program_connector_sign_in(
            plugin.clone(),
            server,
            BTreeMap::from([("API_TOKEN".into(), PLANTED.into())]),
        )
        .unwrap();
    let connected = workspace
        .complete_program_connector_sign_in(pending, &registry, Vec::new(), None)
        .unwrap();
    assert_eq!(connected.status, PluginConnectorStatus::Connected);
    assert!(!connected.refresh_pending);

    std::fs::write(folder.join("README.md"), "Updated documentation").unwrap();
    let (update, _) = registry.prepare_update("program").unwrap();
    let updated = registry.add(update, &workspace).unwrap();
    let server = &updated.folder.servers[0];
    workspace
        .connection
        .execute_batch(
            "CREATE TEMP TRIGGER reject_rebind BEFORE INSERT ON connector_sign_ins
             BEGIN SELECT RAISE(FAIL, 'test rebind failure'); END;",
        )
        .unwrap();
    assert!(
        workspace
            .resume_plugin_connector(&registry, &updated, server)
            .is_err()
    );
    drop(workspace);
    let mut workspace = open(&path, &keychain);
    let updated = registry.list().unwrap().pop().unwrap();
    let server = &updated.folder.servers[0];
    let pending = workspace.folder_connector_view(&updated, server).unwrap();
    assert!(pending.refresh_pending);
    assert_eq!(pending.status, PluginConnectorStatus::Unavailable);
    assert_eq!(pending.binding_revision, connected.binding_revision);
    assert!(
        workspace
            .folder_connector_credentials(&updated, server)
            .is_err()
    );
    assert!(
        workspace
            .resume_plugin_connector(&registry, &updated, server)
            .unwrap()
            .is_some()
    );
    let pending = workspace.folder_connector_view(&updated, server).unwrap();
    assert!(pending.refresh_pending);
    assert_eq!(pending.status, PluginConnectorStatus::Unavailable);
    let sign_in = workspace
        .program_connector_sign_in(&updated, server)
        .unwrap();
    // Even a connection that initially listed no tools has a reviewed inventory.
    let first_read = FolderTool {
        shape: ToolShape {
            name: "first_read".into(),
            kind: ToolKind::Read,
            input: serde_json::json!({"type":"object"}),
            output: None,
        },
        description: "Read a record".into(),
    };
    let connector = ConnectorId::from_plugin(&updated.folder, &server.name).unwrap();
    let reviewed = crate::connector_calls::ReviewedConnectorTool::new(
        connector.as_str(),
        &first_read.shape.name,
        &first_read.description,
        ToolKind::Read,
        &serde_json::json!({"input": first_read.shape.input, "output": first_read.shape.output}),
    );
    workspace
        .refresh_resumed_program_tools(
            &registry,
            &updated,
            server,
            &sign_in,
            vec![first_read],
            None,
        )
        .unwrap();
    drop(workspace);
    let mut workspace = open(&path, &keychain);
    let added = workspace
        .connector_tool_setting(&reviewed)
        .unwrap()
        .unwrap();
    assert_eq!(added.choice, crate::connector_calls::ToolChoice::Block);
    assert_eq!(added.review.as_deref(), Some("new"));
    let refreshed = workspace.folder_connector_view(&updated, server).unwrap();
    assert!(!refreshed.refresh_pending);
    assert_eq!(refreshed.status, PluginConnectorStatus::Connected);
    // An old Settings view may outlive both the update and the rebind.
    assert!(matches!(
        workspace.begin_folder_disconnect(&plugin, &plugin.folder.servers[0]),
        Err(Error::ConnectorSignIn(ConnectorFailure::Changed))
    ));
    let plugin = updated;
    let server = &plugin.folder.servers[0];

    *keychain.locked.lock().unwrap() = true;
    assert!(matches!(
        workspace.program_connector_sign_in(&plugin, server),
        Err(Error::ConnectorSignIn(ConnectorFailure::KeychainLocked(_)))
    ));
    assert_eq!(
        workspace
            .folder_connector_view(&plugin, server)
            .unwrap()
            .status,
        PluginConnectorStatus::KeychainLocked
    );

    *keychain.locked.lock().unwrap() = false;
    let restored = workspace
        .program_connector_sign_in(&plugin, server)
        .unwrap();
    assert_eq!(restored.given().secrets["API_TOKEN"], PLANTED);

    let credentials = workspace
        .folder_connector_credentials(&plugin, server)
        .unwrap();
    assert!(credentials.record_folder_sign_in_refusal(None).unwrap());
    let refused = workspace.folder_connector_view(&plugin, server).unwrap();
    assert_eq!(refused.status, PluginConnectorStatus::SignInAgain);
    assert_eq!(keychain.entries.lock().unwrap().len(), 1);
    assert!(matches!(
        workspace.folder_connector_credentials(&plugin, server),
        Err(ConnectorCredentialError::SignInAgain)
    ));
    let pending = workspace
        .begin_program_connector_sign_in(
            plugin.clone(),
            server,
            BTreeMap::from([("API_TOKEN".into(), REPLACEMENT.into())]),
        )
        .unwrap();
    workspace
        .complete_program_connector_sign_in(pending, &registry, Vec::new(), None)
        .unwrap();
    assert!(!credentials.record_folder_sign_in_refusal(None).unwrap());
    assert_eq!(
        workspace
            .folder_connector_view(&plugin, server)
            .unwrap()
            .status,
        PluginConnectorStatus::Connected
    );

    let replacement = workspace
        .begin_program_connector_sign_in(
            plugin.clone(),
            server,
            BTreeMap::from([("API_TOKEN".into(), PLANTED.into())]),
        )
        .unwrap();
    let disconnect = workspace.begin_folder_disconnect(&plugin, server).unwrap();
    let old_view = workspace.folder_connector_view(&plugin, server).unwrap();
    let path_for_replacement = path.clone();
    let keys_for_replacement = keychain.clone();
    let registry_for_replacement = registry.clone();
    let old_reference = *keychain.entries.lock().unwrap().keys().next().unwrap();
    keychain.entries.lock().unwrap().remove(&old_reference);
    *keychain.on_read.lock().unwrap() = Some(Box::new(move || {
        open(&path_for_replacement, &keys_for_replacement)
            .complete_program_connector_sign_in(
                replacement,
                &registry_for_replacement,
                Vec::new(),
                None,
            )
            .unwrap();
    }));
    let replaced = workspace.folder_connector_view(&plugin, server).unwrap();
    assert_eq!(replaced.status, PluginConnectorStatus::Connected);
    assert_ne!(replaced.binding_revision, old_view.binding_revision);
    assert!(matches!(
        workspace.complete_folder_disconnect(disconnect, &registry),
        Err(Error::ConnectorSignIn(ConnectorFailure::Changed))
    ));
    assert_eq!(
        workspace
            .program_connector_sign_in(&plugin, server)
            .unwrap()
            .given()
            .secrets["API_TOKEN"],
        PLANTED
    );

    keychain.entries.lock().unwrap().clear();
    assert!(matches!(
        workspace.program_connector_sign_in(&plugin, server),
        Err(Error::ConnectorSignIn(ConnectorFailure::ProgramKeyMissing))
    ));
    assert_eq!(
        workspace
            .folder_connector_view(&plugin, server)
            .unwrap()
            .status,
        PluginConnectorStatus::SignInAgain
    );

    let pending = workspace
        .begin_program_connector_sign_in(
            plugin.clone(),
            server,
            BTreeMap::from([("API_TOKEN".into(), PLANTED.into())]),
        )
        .unwrap();
    workspace
        .complete_program_connector_sign_in(pending, &registry, Vec::new(), None)
        .unwrap();
    std::fs::write(folder.join("README.md"), "Another compatible version").unwrap();
    let (update, _) = registry.prepare_update("program").unwrap();
    let updated = registry.add(update, &workspace).unwrap();
    let server = &updated.folder.servers[0];
    let disconnect = workspace.begin_folder_disconnect(&updated, server).unwrap();
    workspace
        .complete_folder_disconnect(disconnect, &registry)
        .unwrap();
    drop(workspace);
    let mut workspace = open(&path, &keychain);
    let updated = registry.list().unwrap().pop().unwrap();
    let server = &updated.folder.servers[0];
    assert!(
        workspace
            .resume_plugin_connector(&registry, &updated, server)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        workspace
            .folder_connector_view(&updated, server)
            .unwrap()
            .status,
        PluginConnectorStatus::Disconnected,
    );
}

#[tokio::test]
async fn locked_keychain_does_not_end_the_sign_in_and_retries_deletion_on_reopen() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&path, &keychain);
    workspace
        .complete_plugin_connector_sign_in(checked(begin(&workspace, PLANTED), "Riley Hart").await)
        .unwrap();

    *keychain.locked.lock().unwrap() = true;
    let locked = workspace.linear_connector().unwrap();
    assert_eq!(locked.status, PluginConnectorStatus::KeychainLocked);
    assert_eq!(locked.account.as_ref().unwrap().name, "Riley Hart");
    *keychain.locked.lock().unwrap() = false;
    let available = workspace.linear_connector().unwrap();
    assert_eq!(available.status, PluginConnectorStatus::Connected);
    assert_eq!(available.account, locked.account);
    *keychain.locked.lock().unwrap() = true;
    let refused = workspace
        .complete_plugin_connector_sign_in(
            checked(begin(&workspace, REPLACEMENT), "Mika Vale").await,
        )
        .unwrap_err();
    assert_eq!(refused.bridge_code(), "keychain_locked");

    workspace
        .disconnect_plugin_connector(PluginConnectorId::Linear)
        .unwrap();
    assert_eq!(
        workspace.linear_connector().unwrap().status,
        PluginConnectorStatus::Disconnected
    );
    assert_eq!(keychain.entries.lock().unwrap().len(), 1);
    drop(workspace);
    *keychain.locked.lock().unwrap() = false;
    let workspace = open(&path, &keychain);
    assert_eq!(
        workspace.linear_connector().unwrap().status,
        PluginConnectorStatus::Disconnected
    );
    assert!(keychain.entries.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_session_only_key_is_reported_and_removed_on_disconnect() {
    let root = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(root.path().join("workspace.sqlite3")).unwrap();
    let saved = workspace
        .complete_plugin_connector_sign_in(checked(begin(&workspace, PLANTED), "Riley Hart").await)
        .unwrap();
    assert_eq!(saved.status, PluginConnectorStatus::SessionOnly);
    assert!(!serde_json::to_string(&saved).unwrap().contains(PLANTED));
    let removed = workspace
        .disconnect_plugin_connector(PluginConnectorId::Linear)
        .unwrap();
    assert_eq!(removed.status, PluginConnectorStatus::Disconnected);
}

#[tokio::test]
async fn a_tool_schema_echoing_the_key_refuses_the_entire_setup() {
    let root = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(root.path().join("workspace.sqlite3")).unwrap();
    let mut reply = sign_in("Riley Hart");
    reply.tools[0].input["properties"] = serde_json::json!({"field": {"description": PLANTED}});
    let refused = begin(&workspace, PLANTED)
        .check(ADDRESS, &reply, |reply, _| {
            Box::pin(async { Ok(reply.clone()) })
        })
        .await
        .err()
        .unwrap();
    assert_eq!(refused.bridge_code(), "sign_in_unexpected_reply");
    assert!(!format!("{refused:?} {refused}").contains(PLANTED));
    assert_eq!(
        workspace.linear_connector().unwrap().status,
        PluginConnectorStatus::Disconnected
    );
}

#[tokio::test]
async fn a_portable_backup_and_its_restore_keep_sign_ins_local() {
    let root = tempfile::tempdir().unwrap();
    let source_path = root.path().join("source.sqlite3");
    let target_path = root.path().join("target.sqlite3");
    let backup_path = root.path().join("portable.sqlite3");
    let keychain = Arc::new(MemoryKeychain::default());
    let mut source = open(&source_path, &keychain);
    let mut target = open(&target_path, &keychain);
    let source_account = source
        .complete_plugin_connector_sign_in(checked(begin(&source, PLANTED), "Riley Hart").await)
        .unwrap();
    let target_account = target
        .complete_plugin_connector_sign_in(checked(begin(&target, REPLACEMENT), "Mika Vale").await)
        .unwrap();

    source.backup(&backup_path).unwrap();
    let backup = std::fs::read(&backup_path).unwrap();
    for omitted in [PLANTED, "Riley Hart", "verified-person"] {
        assert!(
            !backup
                .windows(omitted.len())
                .any(|part| part == omitted.as_bytes())
        );
    }
    drop(target);
    let safety = Workspace::restore(&target_path, &backup_path)
        .unwrap()
        .unwrap();
    let mut target = open(&target_path, &keychain);
    assert_eq!(target.linear_connector().unwrap(), target_account);
    target
        .disconnect_plugin_connector(PluginConnectorId::Linear)
        .unwrap();
    drop(target);

    Workspace::restore(&target_path, &safety).unwrap();
    let target = open(&target_path, &keychain);
    assert_eq!(
        target.linear_connector().unwrap().status,
        PluginConnectorStatus::Disconnected
    );
    assert_eq!(source.linear_connector().unwrap(), source_account);
}

#[tokio::test]
async fn the_connector_key_stays_out_of_exports_and_sync_files() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&path, &keychain);
    let ticket = workspace.create_ticket("Plan the workshop").unwrap();
    let connected = workspace
        .complete_plugin_connector_sign_in(checked(begin(&workspace, PLANTED), "Riley Hart").await)
        .unwrap();

    let agent = workspace
        .create_automation_agent(crate::AutomationAgentSettings::default())
        .unwrap();
    workspace
        .set_automation_connector(&agent.id, "linear", true)
        .unwrap();
    assert_eq!(connected.status, PluginConnectorStatus::Connected);
    assert!(
        keychain
            .entries
            .lock()
            .unwrap()
            .values()
            .any(|value| value == PLANTED.as_bytes())
    );
    let export_path = root.path().join("workspace.json");
    workspace.export_file(&export_path).unwrap();
    let export = std::fs::read_to_string(export_path).unwrap();
    assert!(!export.contains(PLANTED));
    assert!(!export.contains("Riley Hart"));
    let export: serde_json::Value = serde_json::from_str(&export).unwrap();
    assert_eq!(export["tickets"][0]["title"], "Plan the workshop");
    assert_eq!(
        export["automation_agents"][0]["connector_requests"],
        r#"["linear"]"#
    );
    assert!(export.get("automation_connector_choices").is_none());

    let printout = workspace.ticket_export_markdown(&ticket.reference).unwrap();
    assert!(printout.contains("Plan the workshop"));
    assert!(!printout.contains(PLANTED));
    let remote = FakeRemote::new();
    workspace
        .sync_connect("fixture-connection", "fixture@example.invalid")
        .unwrap();
    let folder = workspace
        .sync_upload_workspace(&remote, "Fixture workspace")
        .unwrap()
        .folder
        .unwrap()
        .id;
    assert_eq!(workspace.sync_now(&remote).unwrap().recovery, None);
    let sync_files: Vec<_> = remote
        .list(&folder)
        .unwrap()
        .into_iter()
        .map(|file| {
            let mut bytes = Vec::new();
            remote
                .download(&folder, &file.key, &file.version, &mut bytes)
                .unwrap();
            String::from_utf8(bytes).unwrap()
        })
        .collect();
    assert!(
        sync_files
            .iter()
            .any(|file| file.contains("Plan the workshop"))
    );
    assert!(
        sync_files
            .iter()
            .all(|file| !file.contains(PLANTED) && !file.contains("Riley Hart"))
    );
    assert!(
        sync_files
            .iter()
            .any(|file| file.contains("connector_requests:\n"))
    );
    drop(workspace);
    for entry in std::fs::read_dir(root.path()).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            let bytes = std::fs::read(entry.path()).unwrap();
            assert!(
                !bytes
                    .windows(PLANTED.len())
                    .any(|part| part == PLANTED.as_bytes())
            );
        }
    }
}

#[tokio::test]
async fn browser_and_pasted_key_replace_each_other_without_sharing_the_grant() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.ticketd");
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&path, &keychain);
    let browser = workspace
        .begin_plugin_connector_browser_sign_in(PluginConnectorId::Linear)
        .unwrap();
    let checked_browser = browser
        .check(ADDRESS, browser_grant(), sign_in("Synthetic").tools)
        .unwrap();
    let connected = workspace
        .complete_plugin_connector_sign_in(checked_browser)
        .unwrap();
    assert_eq!(connected.status, PluginConnectorStatus::Connected);
    assert!(connected.account.is_none());
    assert!(
        !serde_json::to_string(&connected)
            .unwrap()
            .contains("synthetic-")
    );
    assert!(
        keychain
            .entries
            .lock()
            .unwrap()
            .values()
            .any(|data| data.len() > 2560)
    );
    let connected = workspace
        .complete_plugin_connector_sign_in(checked(begin(&workspace, PLANTED), "Casey").await)
        .unwrap();
    assert_eq!(connected.account.unwrap().name, "Casey");
    let entries = keychain.entries.lock().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries.values().next().unwrap(), PLANTED.as_bytes());
}

#[tokio::test]
async fn cancelling_before_the_binding_switch_preserves_the_saved_sign_in() {
    let directory = tempfile::tempdir().unwrap();
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&directory.path().join("workspace.ticketd"), &keychain);
    workspace
        .complete_plugin_connector_sign_in(checked(begin(&workspace, PLANTED), "Casey").await)
        .unwrap();
    let browser = workspace
        .begin_plugin_connector_browser_sign_in(PluginConnectorId::Linear)
        .unwrap()
        .check(ADDRESS, browser_grant(), sign_in("Synthetic").tools)
        .unwrap();
    let failure = workspace
        .complete_plugin_connector_sign_in_if(browser, || false)
        .unwrap_err();
    assert_eq!(failure.bridge_code(), "browser_sign_in_cancelled");
    let current = workspace.linear_connector().unwrap();
    assert_eq!(current.account.unwrap().name, "Casey");
    assert!(!current.uses_browser);
    let entries = keychain.entries.lock().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries.values().next().unwrap(), PLANTED.as_bytes());
}

fn instant(text: &str) -> chrono::DateTime<chrono::FixedOffset> {
    chrono::DateTime::parse_from_rfc3339(text).unwrap()
}

#[tokio::test]
async fn a_sign_in_dates_connecting_and_the_service_ending_it_until_the_person_signs_in_again() {
    let directory = tempfile::tempdir().unwrap();
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&directory.path().join("workspace.ticketd"), &keychain);
    let disconnected = workspace.linear_connector().unwrap();
    assert!(disconnected.signed_in_at.is_none() && disconnected.sign_in_ended_at.is_none());

    workspace
        .complete_plugin_connector_sign_in(checked(begin(&workspace, PLANTED), "Casey").await)
        .unwrap();
    let connected = workspace.linear_connector().unwrap();
    let connected_at = instant(connected.signed_in_at.as_deref().unwrap());
    assert!(connected.sign_in_ended_at.is_none());

    let saved = workspace.linear_credentials(ADDRESS).unwrap();
    let key = saved.read().unwrap();
    assert!(matches!(
        saved.refused(&key),
        Err(ConnectorCredentialError::SignInAgain)
    ));
    let ended = workspace.linear_connector().unwrap();
    assert_eq!(ended.status, PluginConnectorStatus::SignInAgain);
    assert_eq!(ended.signed_in_at, connected.signed_in_at);
    assert!(instant(ended.sign_in_ended_at.as_deref().unwrap()) >= connected_at);

    workspace
        .complete_plugin_connector_sign_in(checked(begin(&workspace, REPLACEMENT), "Casey").await)
        .unwrap();
    let again = workspace.linear_connector().unwrap();
    assert_eq!(again.status, PluginConnectorStatus::Connected);
    assert!(instant(again.signed_in_at.as_deref().unwrap()) >= connected_at);
    assert!(again.sign_in_ended_at.is_none());
}

#[tokio::test]
async fn a_call_shows_the_account_of_the_saved_sign_in() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = open(&directory.path().join("workspace.ticketd"), &Arc::default());
    assert_eq!(workspace.connector_account("linear"), None);
    workspace
        .complete_plugin_connector_sign_in(checked(begin(&workspace, PLANTED), "Casey").await)
        .unwrap();
    assert_eq!(
        workspace.connector_account("linear").as_deref(),
        Some("Casey")
    );
    assert_eq!(workspace.connector_account("notion"), None);
}

#[tokio::test]
async fn replacing_or_disconnecting_notion_preserves_the_linear_sign_in() {
    use crate::connector_calls::{ReviewedConnectorTool, ToolChoice};

    const NOTION: &str = "https://mcp.notion.com/mcp";
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.ticketd");
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&path, &keychain);
    let linear = workspace
        .complete_plugin_connector_sign_in(checked(begin(&workspace, PLANTED), "Casey").await)
        .unwrap();
    let mut policy_workspace = open(&path, &keychain);
    let tools = ["list_issues", "get_issue"].map(|tool| {
        ReviewedConnectorTool::new(
            "linear",
            tool,
            tool,
            ToolKind::Read,
            &serde_json::json!({"type": "object"}),
        )
    });
    let choices = policy_workspace
        .review_connector_tools("linear", &tools)
        .unwrap();
    for (tool, choice) in choices.iter().zip([ToolChoice::Block, ToolChoice::Allow]) {
        policy_workspace
            .choose_connector_tools(std::slice::from_ref(&tool.key), true, choice)
            .unwrap();
    }
    drop(policy_workspace);

    let connect_notion = |workspace: &Workspace, name: &str| {
        let mut grant = browser_grant();
        grant.resource = NOTION.into();
        let mut identity = sign_in(name);
        identity.tools[0].name = "notion-fetch".into();
        workspace
            .begin_plugin_connector_browser_sign_in(PluginConnectorId::Notion)
            .unwrap()
            .check_with_account(NOTION, grant, identity.account, identity.tools)
            .unwrap()
    };
    let notion = workspace
        .complete_plugin_connector_sign_in(connect_notion(&workspace, "Riley"))
        .unwrap();
    assert_eq!(notion.id, PluginConnectorId::Notion);
    assert_eq!(notion.account.as_ref().unwrap().name, "Riley");
    assert_eq!(notion.sign_in, PluginConnectorSignIn::Browser);

    let credentials = workspace
        .connector_credentials(PluginConnectorId::Notion, NOTION)
        .unwrap();
    assert_eq!(credentials.tools()[0].name, "notion-fetch");
    assert!(matches!(
        workspace.connector_credentials(PluginConnectorId::Notion, ADDRESS),
        Err(ConnectorCredentialError::SignInAgain)
    ));
    assert!(credentials.read().unwrap().browser());
    workspace
        .complete_plugin_connector_sign_in(connect_notion(&workspace, "Morgan"))
        .unwrap();
    assert_eq!(
        credentials.check_current(),
        Err(ConnectorCredentialError::SignInAgain)
    );

    let mut reopened = open(&path, &keychain);
    let notion = reopened
        .plugin_connector(PluginConnectorId::Notion)
        .unwrap();
    assert_eq!(notion.account.unwrap().name, "Morgan");
    assert_eq!(notion.status, PluginConnectorStatus::Connected);
    reopened
        .disconnect_plugin_connector(PluginConnectorId::Notion)
        .unwrap();
    assert_eq!(
        reopened
            .plugin_connector(PluginConnectorId::Notion)
            .unwrap()
            .status,
        PluginConnectorStatus::Disconnected
    );
    assert_eq!(reopened.linear_connector().unwrap(), linear);
    for (tool, choice) in tools.iter().zip([ToolChoice::Block, ToolChoice::Allow]) {
        assert_eq!(
            reopened
                .connector_tool_setting(tool)
                .unwrap()
                .unwrap()
                .choice,
            choice
        );
    }
    assert_eq!(
        reopened
            .linear_credentials(ADDRESS)
            .unwrap()
            .read()
            .unwrap()
            .access_token(),
        PLANTED
    );
}

#[test]
fn atlassian_accepts_only_its_oauth_resource_with_the_reviewed_transport_address() {
    const RESOURCE: &str = "https://mcp.atlassian.com/v2/mcp";
    const TRANSPORT: &str = "https://mcp.atlassian.com/v2/mcp?tools=all";
    let directory = tempfile::tempdir().unwrap();
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&directory.path().join("workspace.ticketd"), &keychain);
    let check = |workspace: &Workspace, address: &str, resource: &str| {
        let mut grant = browser_grant();
        grant.resource = resource.into();
        grant.token_endpoint = "https://auth.atlassian.com/token".into();
        let mut verified = sign_in("Riley");
        verified.tools[0].name = "getAccessibleAtlassianResources".into();
        workspace
            .begin_plugin_connector_browser_sign_in(PluginConnectorId::Atlassian)
            .unwrap()
            .check_with_account(address, grant, verified.account, verified.tools)
    };

    let checked = check(&workspace, TRANSPORT, RESOURCE).unwrap();
    let connected = workspace
        .complete_plugin_connector_sign_in(checked)
        .unwrap();
    assert_eq!(connected.account.unwrap().name, "Riley");
    assert!(
        workspace
            .connector_credentials(PluginConnectorId::Atlassian, TRANSPORT)
            .is_ok()
    );
    assert!(matches!(
        workspace.connector_credentials(PluginConnectorId::Atlassian, RESOURCE),
        Err(ConnectorCredentialError::SignInAgain)
    ));

    for (address, resource) in [
        (RESOURCE, RESOURCE),
        (TRANSPORT, TRANSPORT),
        (TRANSPORT, "https://mcp.atlassian.com/mcp"),
        (TRANSPORT, "https://other.example/v2/mcp"),
    ] {
        let Err(error) = check(&workspace, address, resource) else {
            panic!("accepted Atlassian grant for {resource} at {address}");
        };
        assert_eq!(error.bridge_code(), "browser_unexpected_reply");
    }
}

fn browser_grant() -> BrowserGrant {
    BrowserGrant {
        resource: ADDRESS.into(),
        token_endpoint: "https://example.com/token".into(),
        revocation_endpoint: None,
        client_id: "synthetic-client".into(),
        client_secret: None,
        auth_method: BrowserClientAuth::None,
        access_token: "synthetic-access".repeat(400),
        refresh_token: Some("synthetic-refresh".into()),
        expires_at: Some(1_900_000_000),
    }
}

mod hosted;
mod renewal;

#[tokio::test]
async fn a_replaced_sign_in_keeps_choices_and_fences_stale_reviews() {
    use crate::connector_calls::{ReviewedConnectorTool, ToolChoice};

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&path, &keychain);
    workspace
        .complete_plugin_connector_sign_in(checked(begin(&workspace, PLANTED), "Riley Hart").await)
        .unwrap();

    let shape = ReviewedConnectorTool::new(
        "linear",
        "list_issues",
        "List issues",
        ToolKind::Read,
        &serde_json::json!({"type": "object"}),
    );
    let old = workspace
        .review_connector_tools("linear", std::slice::from_ref(&shape))
        .unwrap()
        .remove(0);
    workspace
        .choose_connector_tools(std::slice::from_ref(&old.key), true, ToolChoice::Ask)
        .unwrap();
    workspace
        .complete_plugin_connector_sign_in(
            checked(begin(&workspace, REPLACEMENT), "Riley Hart").await,
        )
        .unwrap();

    let current = workspace
        .review_connector_tools("linear", std::slice::from_ref(&shape))
        .unwrap()
        .remove(0);
    assert_eq!(current.choice, ToolChoice::Ask);
    assert_ne!(current.key, old.key);
    let error = workspace
        .choose_connector_tools(std::slice::from_ref(&old.key), true, ToolChoice::Block)
        .unwrap_err();
    assert!(error.to_string().contains("Reopen its settings"));
    assert_eq!(
        workspace.connector_tool_choice(&current.key).unwrap(),
        ToolChoice::Ask
    );
    assert_eq!(
        workspace.connector_tool_choice(&old.key).unwrap(),
        ToolChoice::Block
    );

    let new = ReviewedConnectorTool::new(
        "linear",
        "get_issue",
        "Get an issue",
        ToolKind::Read,
        &serde_json::json!({}),
    );
    let changed = ReviewedConnectorTool::new(
        "linear",
        "list_issues",
        "List issues",
        ToolKind::Read,
        &serde_json::json!({"type":"object","required":["limit"]}),
    );
    let tools = [changed, new];
    let pending = workspace.review_connector_tools("linear", &tools).unwrap();
    assert_eq!(
        pending
            .iter()
            .map(|row| row.review.as_deref())
            .collect::<Vec<_>>(),
        [Some("changed"), Some("new")]
    );
    let keys = pending.into_iter().map(|row| row.key).collect::<Vec<_>>();
    workspace
        .choose_connector_tools(&keys, false, ToolChoice::Allow)
        .unwrap();
    assert!(
        workspace
            .review_connector_tools("linear", &tools)
            .unwrap()
            .iter()
            .all(|row| row.choice == ToolChoice::Block)
    );
    workspace
        .choose_connector_tools(&keys[..1], true, ToolChoice::Ask)
        .unwrap();
    assert_eq!(
        workspace.connector_tool_choice(&keys[0]).unwrap(),
        ToolChoice::Ask
    );

    workspace
        .disconnect_plugin_connector(PluginConnectorId::Linear)
        .unwrap();
    workspace
        .complete_plugin_connector_sign_in(checked(begin(&workspace, PLANTED), "Riley Hart").await)
        .unwrap();
    let reconnected = workspace
        .review_connector_tools("linear", &[shape])
        .unwrap()
        .remove(0);
    assert_eq!(reconnected.choice, ToolChoice::Allow);
    assert!(reconnected.review.is_none());
}

#[test]
fn a_fresh_device_has_no_linear_source_sign_ins_to_offer() {
    let root = tempfile::tempdir().unwrap();
    let workspace = open(&root.path().join("workspace.db"), &Arc::default());
    let folder = root.path().join("extensions");
    let registry = ExtensionRegistry::new(folder.clone());

    assert!(
        workspace
            .linear_source_sign_in_choices(&registry)
            .unwrap()
            .is_empty()
    );
    assert!(
        !folder.exists(),
        "listing connectors should leave a fresh device untouched"
    );

    std::fs::write(&folder, "not a directory").unwrap();
    assert!(workspace.linear_source_sign_in_choices(&registry).is_err());
}

fn bundled_linear(root: &Path) -> crate::source::ExtensionRegistry {
    let registry = crate::source::ExtensionRegistry::new(root.join("extensions"));
    let program = root.join(format!("linear-fixture{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&program, "synthetic executable, never run").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let description = serde_json::from_str(include_str!(
        "../../../ticketd-source-linear/description.json"
    ))
    .unwrap();
    registry
        .install_bundled(&program, "1.0.0", description)
        .unwrap();
    registry
}

fn seed_linear_source(workspace: &Workspace, id: &str, account: &str, saved_key: &str) {
    workspace
        .keys
        .save(
            &workspace.connection,
            id,
            BTreeMap::from([(API_KEY.into(), Key::new(saved_key.into()))]),
            |_, error| panic!("could not seed fake key: {error:?}"),
            |db| {
                db.execute(
                "INSERT INTO source_connections (id, name, provider, site, configuration, account,
                     account_key, contract_version, saved_at, revision) VALUES
                     (?1, ?1, 'linear', 'verified-workspace', '{}', ?2, ?2, 2, 'saved', ?1)",
                rusqlite::params![id, account],
            )?;
                Ok(())
            },
        )
        .unwrap();
}

async fn check_shared(pending: PendingLinearSourceSignIn) -> CheckedLinearSourceSignIn {
    let mut info = sign_in("Riley Hart");
    info.tools.push(ToolShape {
        name: "save_issue".into(),
        kind: ToolKind::Change,
        input: serde_json::json!({"type":"object", "properties":{
            "team":{"type":"string"}, "title":{"type":"string"}, "description":{"type":"string"}
        }}),
        output: None,
    });
    pending
        .check(&info, |info, key| {
            Box::pin(async move {
                assert_eq!(key, PLANTED);
                Ok(info.clone())
            })
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn a_shared_linear_key_lives_until_both_connections_have_released_it() {
    let root = tempfile::tempdir().unwrap();
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&root.path().join("workspace.sqlite3"), &keychain);
    let registry = bundled_linear(root.path());
    seed_linear_source(&workspace, "linear-1", "verified-person", PLANTED);
    seed_linear_source(&workspace, "linear-2", "second-person", REPLACEMENT);
    let choices = workspace.linear_source_sign_in_choices(&registry).unwrap();
    assert_eq!(choices.len(), 2);
    let choice = choices
        .iter()
        .find(|choice| choice.id == "linear-1")
        .unwrap();
    let source = workspace.saved_source(&choice.id).unwrap().unwrap();
    let original_keys = keychain.entries.lock().unwrap().clone();
    assert_eq!(original_keys.len(), 2);
    assert_eq!(
        workspace.linear_connector().unwrap().status,
        PluginConnectorStatus::Disconnected
    );
    for remove_source_first in [false, true] {
        let pending = workspace
            .begin_linear_source_sign_in(&registry, &choice.id, &choice.revision)
            .unwrap();
        let saved = workspace
            .complete_linear_source_sign_in(&registry, check_shared(pending).await)
            .unwrap();
        assert_eq!(saved.status, PluginConnectorStatus::Connected);
        assert_eq!(*keychain.entries.lock().unwrap(), original_keys);
        assert_eq!(workspace.saved_source(&choice.id).unwrap().unwrap(), source);
        let publish = workspace
            .linear_publication_tool(&registry, &choice.id)
            .unwrap();
        assert_eq!(publish.setting.key.tool, LINEAR_CREATE_ISSUE);
        assert_eq!(
            publish.setting.choice,
            crate::connector_calls::ToolChoice::Ask
        );
        assert!(
            workspace
                .linear_publication_tool(&registry, "linear-2")
                .is_err()
        );
        if remove_source_first {
            workspace.remove_source_connection(&choice.id).unwrap();
            assert_eq!(
                workspace.linear_connector().unwrap().status,
                PluginConnectorStatus::Connected
            );
            assert_eq!(*keychain.entries.lock().unwrap(), original_keys);
        }
        workspace
            .disconnect_plugin_connector(PluginConnectorId::Linear)
            .unwrap();
        if !remove_source_first {
            assert_eq!(*keychain.entries.lock().unwrap(), original_keys);
        }
    }
    let independent_key = original_keys
        .into_iter()
        .filter(|(_, value)| value == REPLACEMENT.as_bytes())
        .collect::<HashMap<_, _>>();
    assert_eq!(*keychain.entries.lock().unwrap(), independent_key);
    workspace.remove_source_connection("linear-2").unwrap();
    assert!(keychain.entries.lock().unwrap().is_empty());
}

#[tokio::test]
async fn publication_follows_linears_renamed_create_tool() {
    let root = tempfile::tempdir().unwrap();
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&root.path().join("workspace.sqlite3"), &keychain);
    let registry = bundled_linear(root.path());
    seed_linear_source(&workspace, "linear-1", "verified-person", PLANTED);
    let mut info = sign_in("Riley Hart");
    info.tools.push(ToolShape {
        name: "CreateIssue".into(),
        kind: ToolKind::Change,
        input: serde_json::json!({"type":"object", "required":["title"], "properties":{
            "title":{"type":"string"}, "description":{"type":["string", "null"]},
            "team":{"anyOf":[
                {"type":"object", "required":["id"], "properties":{"id":{"type":"string"}}},
                {"type":"object", "required":["key"], "properties":{"key":{"type":"string"}}}
            ]}
        }}),
        output: None,
    });
    let checked = workspace
        .begin_linear_source_sign_in(&registry, "linear-1", "linear-1")
        .unwrap()
        .check(&info, |info, _| Box::pin(async { Ok(info.clone()) }))
        .await
        .unwrap();
    workspace
        .complete_linear_source_sign_in(&registry, checked)
        .unwrap();

    let publish = workspace
        .linear_publication_tool(&registry, "linear-1")
        .unwrap();
    assert_eq!(publish.setting.key.tool, "CreateIssue");
    assert_eq!(
        publish.setting.choice,
        crate::connector_calls::ToolChoice::Ask
    );
}

#[tokio::test]
async fn a_source_change_during_verification_cannot_grant_linear_access() {
    let root = tempfile::tempdir().unwrap();
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&root.path().join("workspace.sqlite3"), &keychain);
    let registry = bundled_linear(root.path());
    seed_linear_source(&workspace, "linear-1", "verified-person", PLANTED);
    let pending = workspace
        .begin_linear_source_sign_in(&registry, "linear-1", "linear-1")
        .unwrap();
    let checked = check_shared(pending).await;
    workspace
        .rename_source("linear-1", "Renamed source")
        .unwrap();
    let error = workspace
        .complete_linear_source_sign_in(&registry, checked)
        .err()
        .unwrap();
    assert_eq!(error.bridge_code(), "linear_source_changed");
    assert_eq!(
        workspace.linear_connector().unwrap().status,
        PluginConnectorStatus::Disconnected
    );
    assert_eq!(keychain.entries.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn linear_publication_needs_the_app_and_the_exact_create_issue_approval() {
    use crate::{
        ChatInteractionKind, ChatInteractionState, ChatObservation, ChatOwner, NewChat,
        connector_calls::{ChangeEnd, ChangeOwner, ChangeStart, NewChange, ToolChoice},
        source::{
            DerivedConfiguration, DestinationRules, PublicationCaller, PublicationCommand,
            PublishOptions,
        },
    };

    const TEAM: &str = "417376d7-e48f-40af-b88c-c3eedb5b8571";
    let root = tempfile::tempdir().unwrap();
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&root.path().join("workspace.sqlite3"), &keychain);
    let registry = bundled_linear(root.path());
    seed_linear_source(&workspace, "linear-1", "verified-person", PLANTED);
    let derived = DerivedConfiguration {
        partitions: vec![TEAM.into()],
        publication: DestinationRules {
            destinations: vec![TEAM.into()],
            destination_labels: BTreeMap::from([(TEAM.into(), "Core Engineering".into())]),
            ..Default::default()
        },
        ..Default::default()
    };
    workspace.connection.execute(
        "UPDATE source_connections SET configuration = ?1, derived_configuration = ?2 WHERE id = 'linear-1'",
        rusqlite::params![serde_json::json!({"team": [TEAM]}).to_string(), serde_json::to_string(&derived).unwrap()],
    ).unwrap();
    let engine = registry.engine().unwrap();
    assert!(
        !workspace
            .command_publication_requires_app(&engine, "linear-1")
            .unwrap()
    );
    let pending = workspace
        .begin_linear_source_sign_in(&registry, "linear-1", "linear-1")
        .unwrap();
    workspace
        .complete_linear_source_sign_in(&registry, check_shared(pending).await)
        .unwrap();
    assert!(
        workspace
            .command_publication_requires_app(&engine, "linear-1")
            .unwrap()
    );

    let ticket = workspace.create_ticket("Check team routing").unwrap();
    let options = PublishOptions {
        connection: Some("linear-1".into()),
        destination: Some(TEAM.into()),
        ..Default::default()
    };
    assert!(
        workspace
            .publish_ticket_from_shell(&engine, &ticket.reference, &options)
            .unwrap_err()
            .to_string()
            .contains("Publish from ticketd’s window")
    );
    assert!(
        workspace
            .publication_attempts(&ticket.reference)
            .unwrap()
            .is_empty()
    );

    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: root.path().display().to_string(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::TurnStarted {
                turn_id: Uuid::new_v4().to_string(),
                native_turn_id: None,
                origin: None,
                harness: None,
                native_session_id: None,
            }],
        )
        .unwrap();
    let command = || PublicationCommand {
        reference: ticket.reference.clone(),
        connection: "linear-1".into(),
        destination: Some(TEAM.into()),
        expected_fingerprint: None,
    };
    let store = || Ok(open(&root.path().join("workspace.sqlite3"), &keychain));
    let turn_id = workspace.chat(&chat.id).unwrap().active_turn.unwrap().id;
    let caller = || PublicationCaller {
        turn_id: Some(turn_id.clone()),
        participant_id: None,
        advice_lead_chat_id: None,
        chat_id: chat.id.clone(),
        run_id: None,
        agent_id: None,
    };
    let start = workspace
        .prepare_command_publication(&engine, &registry, command(), caller())
        .unwrap();
    let approval = start.approval.unwrap();
    assert_eq!(
        approval.action,
        format!("publish {} as an issue", ticket.reference)
    );
    assert!(approval.place.contains("Core Engineering"));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&approval.exact).unwrap(),
        serde_json::json!({
            "teamId": TEAM, "title": "Check team routing", "description": "",
        })
    );
    assert!(!approval.always_allow);

    // A fabricated answer at the command seam cannot replace a saved person’s approval.
    assert!(
        start
            .publication
            .publish(store, &engine, || false, |_| true)
            .is_err()
    );
    let start = workspace
        .prepare_command_publication(&engine, &registry, command(), caller())
        .unwrap();
    let approval = start.approval.unwrap();
    let interaction_id = approval.interaction_id();
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                ChatObservation::InteractionRequested {
                    interaction_id: interaction_id.clone(),
                    turn_id: None,
                    owner: ChatOwner::Main,
                    kind: ChatInteractionKind::ConnectorApproval,
                    native_request_id: None,
                    prompt: "Publish this issue".into(),
                    reason: Some(serde_json::to_string(&approval).unwrap()),
                    tool_id: None,
                },
                ChatObservation::InteractionResolved {
                    interaction_id,
                    state: ChatInteractionState::Answered,
                    response: Some("allow".into()),
                },
            ],
        )
        .unwrap();

    workspace
        .choose_connector_tools(
            std::slice::from_ref(approval.tool_review.as_ref().unwrap()),
            true,
            ToolChoice::Block,
        )
        .unwrap();
    assert!(
        start
            .publication
            .publish(store, &engine, || false, |_| true)
            .is_err()
    );
    assert!(
        workspace
            .publication_attempts(&ticket.reference)
            .unwrap()
            .is_empty()
    );
    // Even Allow cannot authorize a create after a different caller lost its
    // answer for this team. A change arriving during review invalidates it.
    let review = approval.tool_review.clone().unwrap();
    workspace
        .choose_connector_tools(std::slice::from_ref(&review), true, ToolChoice::Allow)
        .unwrap();
    let turn_id = workspace.chat(&chat.id).unwrap().active_turn.unwrap().id;
    let ordinary_create = |workspace: &mut Workspace, place: &str| {
        let id = Uuid::new_v4();
        let call = NewChange {
            id,
            owner: ChangeOwner {
                chat_id: chat.id.clone(),
                run_id: None,
                generation: workspace.chat_change_cursor().unwrap().0,
            },
            turn_id: turn_id.clone(),
            participant_id: None,
            agent_id: None,
            advice_lead_chat_id: None,
            connector: review.connector.clone(),
            tool: review.tool.clone(),
            review: review.clone(),
            fingerprint: [1; 32],
            place: place.to_owned(),
            target: place.to_owned(),
            again: true,
        };
        assert!(matches!(
            workspace
                .open_connector_change(&call, false, || true)
                .unwrap(),
            ChangeStart::Opened { .. }
        ));
        call
    };
    let other_team = "1f4ceaf6-1c23-4dff-9220-ad12da74f863";
    let sending = ordinary_create(&mut workspace, other_team);
    let other_approval = crate::connector_calls::ConnectorApproval {
        call_id: sending.id,
        tool_review: Some(review.clone()),
        ..approval
    };
    assert!(
        workspace
            .claim_connector_change(&sending, &other_approval, false, || true)
            .unwrap()
    );
    let pending = workspace
        .prepare_command_publication(&engine, &registry, command(), caller())
        .unwrap();
    assert!(
        pending
            .publication
            .publish(store, &engine, || false, |_| panic!("concurrent create"))
            .is_err()
    );
    assert!(
        workspace
            .publication_attempts(&ticket.reference)
            .unwrap()
            .is_empty()
    );
    let uncertain = |workspace: &mut Workspace, call: &NewChange| {
        workspace
            .finish_connector_change(
                call.id,
                &call.owner,
                ChangeEnd::NotConfirmed {
                    why: "Lost answer".into(),
                },
            )
            .unwrap();
    };
    uncertain(&mut workspace, &sending);
    // Another UUID is distinct. A team name could refer to either ID.
    let by_name = ordinary_create(&mut workspace, "Core Engineering");
    let pending = workspace
        .prepare_command_publication(&engine, &registry, command(), caller())
        .unwrap();
    assert!(pending.approval.is_none());
    uncertain(&mut workspace, &by_name);
    let prior = by_name.id;
    assert!(
        pending
            .publication
            .publish(store, &engine, || false, |_| panic!("stale authorization"))
            .is_err()
    );
    assert!(
        workspace
            .publication_attempts(&ticket.reference)
            .unwrap()
            .is_empty()
    );
    let pending = workspace
        .prepare_command_publication(&engine, &registry, command(), caller())
        .unwrap();
    let prompt = pending.approval.unwrap();
    assert!(prompt.prior_uncertain);
    assert_eq!(prompt.prior_uncertain_call, Some(prior));
    pending
        .publication
        .finish_without_approval(
            store,
            || false,
            crate::source::PublicationApprovalFailure::DeclinedOrExpired,
        )
        .unwrap();
    let receipt = workspace
        .connector_change_receipt(&chat.id, &turn_id, prompt.call_id)
        .unwrap()
        .unwrap();
    assert_eq!(
        receipt.summary.outcome,
        crate::connector_calls::ConnectorOutcome::NotMade
    );
}

#[test]
fn reconnect_retires_changed_tools_even_if_approval_was_interrupted() {
    use crate::connector_calls::{ReviewedConnectorTool, ToolChoice};
    use crate::source::ExtensionRegistry;

    let root = tempfile::tempdir().unwrap();
    let origin = root.path().join("folder");
    std::fs::create_dir(&origin).unwrap();
    std::fs::write(
        origin.join("plugin.json"),
        r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json","name":"harbor"}"#,
    ).unwrap();
    let manifest = origin.join("mcp.json");
    let original = r#"{
        "$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json",
        "mcpServers":{"crm":{
          "type":"streamable-http","url":"https://harbor.test/mcp",
          "extensions":{"dev.ticketd":{"tools":{"find":{"kind":"read"},"read_again":{"kind":"read"},"formerly_declared":{"kind":"read"}}}}
        }}
    }"#;
    std::fs::write(&manifest, original).unwrap();
    let plugins = ExtensionRegistry::new(root.path().join("extensions")).plugins();
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&root.path().join("workspace.sqlite3"), &keychain);
    let approved = plugins
        .add(plugins.prepare(&origin).unwrap(), &workspace)
        .unwrap();
    let tool = |name: &str| FolderTool {
        shape: ToolShape {
            name: name.into(),
            kind: ToolKind::Read,
            input: serde_json::json!({"type":"object"}),
            output: None,
        },
        description: name.into(),
    };
    let pending = workspace
        .begin_folder_connector_sign_in(
            approved.clone(),
            &approved.folder.servers[0],
            BTreeMap::new(),
        )
        .unwrap();
    workspace
        .complete_folder_connector_sign_in(
            pending
                .check(vec![
                    tool("find"),
                    tool("read_again"),
                    tool("formerly_declared"),
                ])
                .unwrap(),
            &plugins,
        )
        .unwrap();
    let connector = "plugin:harbor:crm";
    let review = |tool: FolderTool| {
        ReviewedConnectorTool::new(
            connector,
            &tool.shape.name,
            &tool.description,
            ToolKind::Read,
            &serde_json::json!({"input": tool.shape.input, "output": tool.shape.output}),
        )
    };
    let old_find = workspace
        .connector_tool_setting(&review(tool("find")))
        .unwrap()
        .unwrap();
    let old_declared = workspace
        .connector_tool_setting(&review(tool("formerly_declared")))
        .unwrap()
        .unwrap();
    workspace
        .choose_connector_tools(&[old_find.key], true, ToolChoice::Ask)
        .unwrap();
    workspace
        .choose_connector_tools(&[old_declared.key], true, ToolChoice::Allow)
        .unwrap();
    std::fs::write(
        &manifest,
        original.replace(
            r#""read_again":{"kind":"read"},"formerly_declared":{"kind":"read"}"#,
            r#""read_again":{"kind":"read","now":"find"},"list":{"kind":"read"}"#,
        ),
    )
    .unwrap();
    let (staged, _) = plugins.prepare_update("harbor").unwrap();
    plugins.add(staged, &workspace).unwrap();
    // Approval reached disk, but the app stopped before it could resume the
    // saved binding. Reconnecting must still apply the approved changes.
    drop(workspace);
    let mut workspace = open(&root.path().join("workspace.sqlite3"), &keychain);
    let updated = plugins.list().unwrap().pop().unwrap();
    let entry = &updated.folder.servers[0];
    let checked = workspace
        .begin_folder_connector_sign_in(updated.clone(), entry, BTreeMap::new())
        .unwrap()
        .check(vec![
            tool("find"),
            tool("read_again"),
            tool("list"),
            tool("formerly_declared"),
        ])
        .unwrap();
    workspace
        .complete_folder_connector_sign_in(checked, &plugins)
        .unwrap();
    let choices = workspace
        .review_connector_tools(
            connector,
            &[
                review(tool("find")),
                review(tool("read_again")),
                review(tool("list")),
                review(tool("formerly_declared")),
            ],
        )
        .unwrap();
    assert_eq!(
        choices
            .iter()
            .map(|choice| choice.choice)
            .collect::<Vec<_>>(),
        [
            ToolChoice::Ask,
            ToolChoice::Block,
            ToolChoice::Block,
            ToolChoice::Block
        ]
    );
    assert_eq!(choices[1].review.as_deref(), Some("changed"));
    assert_eq!(choices[2].review.as_deref(), Some("new"));
    assert_eq!(choices[3].review.as_deref(), Some("changed"));

    // Hold an allow while the whole server is removed and restored without
    // ever reconnecting to the intermediate approved folder.
    workspace
        .choose_connector_tools(&[choices[0].key.clone()], true, ToolChoice::Allow)
        .unwrap();
    let mut manifest_without_crm: serde_json::Value = serde_json::from_str(original).unwrap();
    manifest_without_crm["mcpServers"] = serde_json::json!({
        "other": {"type": "streamable-http", "url": "https://harbor.test/other"}
    });
    std::fs::write(&manifest, manifest_without_crm.to_string()).unwrap();
    let (removed, _) = plugins.prepare_update("harbor").unwrap();
    plugins.add(removed, &workspace).unwrap();
    std::fs::write(&manifest, original).unwrap();
    let (restored, _) = plugins.prepare_update("harbor").unwrap();
    plugins.add(restored, &workspace).unwrap();
    let updated = plugins.list().unwrap().pop().unwrap();
    assert_eq!(updated.revision, approved.revision);
    let entry = &updated.folder.servers[0];
    let checked = workspace
        .begin_folder_connector_sign_in(updated.clone(), entry, BTreeMap::new())
        .unwrap()
        .check(vec![tool("find")])
        .unwrap();
    workspace
        .complete_folder_connector_sign_in(checked, &plugins)
        .unwrap();
    let setting = workspace
        .connector_tool_setting(&review(tool("find")))
        .unwrap()
        .unwrap();
    assert_eq!(setting.choice, ToolChoice::Block);
    assert_eq!(setting.review.as_deref(), Some("changed"));

    let stale = workspace
        .resumed_folder_sign_in(updated.clone(), entry)
        .unwrap();
    let disconnect = workspace.begin_folder_disconnect(&updated, entry).unwrap();
    workspace
        .complete_folder_disconnect(disconnect, &plugins)
        .unwrap();
    assert!(
        workspace
            .resumed_folder_sign_in(updated.clone(), entry)
            .is_err()
    );
    assert!(
        workspace
            .refresh_resumed_folder_tools(&plugins, stale.check(vec![tool("find")]).unwrap())
            .is_err()
    );
    assert_eq!(
        workspace
            .folder_connector_view(&updated, entry)
            .unwrap()
            .status,
        PluginConnectorStatus::Disconnected
    );
}

#[tokio::test]
async fn disconnect_revokes_only_local_grants_for_the_disconnected_connector() {
    let root = tempfile::tempdir().unwrap();
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&root.path().join("workspace.sqlite3"), &keychain);
    workspace
        .complete_plugin_connector_sign_in(checked(begin(&workspace, PLANTED), "Riley Hart").await)
        .unwrap();
    let agent = workspace
        .create_automation_agent(crate::AutomationAgentSettings::default())
        .unwrap();
    workspace
        .set_automation_connector(&agent.id, "linear", true)
        .unwrap();
    workspace
        .set_automation_connector(&agent.id, "notion", true)
        .unwrap();

    workspace
        .complete_plugin_connector_sign_in(checked(begin(&workspace, PLANTED), "Riley Hart").await)
        .unwrap();
    assert!(
        workspace
            .automation_connector_choices(&agent.id)
            .unwrap()
            .iter()
            .any(|choice| choice.connector == "linear")
    );

    workspace
        .disconnect_plugin_connector(PluginConnectorId::Linear)
        .unwrap();
    workspace
        .complete_plugin_connector_sign_in(
            checked(begin(&workspace, REPLACEMENT), "Mika Vale").await,
        )
        .unwrap();
    let choices = workspace.automation_connector_choices(&agent.id).unwrap();
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0].connector, "notion");
    assert!(
        workspace
            .automation_connector_requests(&agent.id)
            .unwrap()
            .iter()
            .any(|request| request.connector == "linear")
    );
}

#[tokio::test]
async fn a_damaged_connector_can_be_disconnected_without_using_its_saved_reference() {
    let root = tempfile::tempdir().unwrap();
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&root.path().join("workspace.sqlite3"), &keychain);
    let linear = workspace
        .complete_plugin_connector_sign_in(checked(begin(&workspace, PLANTED), "Riley").await)
        .unwrap();
    let unverified = Uuid::new_v4();
    keychain.put(unverified, b"").unwrap();
    workspace
        .connection
        .execute(
            "INSERT INTO connector_sign_ins VALUES
             ('notion', 'https://mcp.notion.com/mcp', 'binding', NULL, 'broken-json'),
             ('notion', 'https://mcp.notion.com/mcp', 'browser_grant', ?1, NULL)",
            [unverified.to_string()],
        )
        .unwrap();

    *keychain.on_read.lock().unwrap() = Some(Box::new(|| panic!("used a damaged sign-in")));
    let notion = workspace
        .plugin_connector(PluginConnectorId::Notion)
        .unwrap();
    assert_eq!(notion.status, PluginConnectorStatus::SignInAgain);
    assert!(notion.account.is_none());
    assert!(keychain.on_read.lock().unwrap().take().is_some());

    let listings = PluginConnectorId::hosted()
        .map(|id| workspace.plugin_connector(id))
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert!(listings.contains(&linear));
    assert!(listings.contains(&notion));

    *keychain.on_read.lock().unwrap() = Some(Box::new(|| panic!("used a damaged sign-in")));
    let (notion, revocation) = workspace
        .disconnect_plugin_connector_with_grant(PluginConnectorId::Notion)
        .unwrap();
    assert_eq!(notion.status, PluginConnectorStatus::Disconnected);
    assert!(revocation.is_none());
    assert!(keychain.on_read.lock().unwrap().take().is_some());
    assert!(keychain.entries.lock().unwrap().contains_key(&unverified));
    assert_eq!(workspace.linear_connector().unwrap(), linear);
}

#[tokio::test]
async fn a_damaged_sign_in_can_be_replaced_only_if_its_rows_have_not_changed() {
    let root = tempfile::tempdir().unwrap();
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&root.path().join("workspace.sqlite3"), &keychain);
    workspace
        .connection
        .execute(
            "INSERT INTO connector_sign_ins VALUES
             ('linear', 'https://mcp.linear.app/mcp', 'binding', NULL, 'broken-json')",
            [],
        )
        .unwrap();

    let stale = checked(begin(&workspace, PLANTED), "Riley").await;
    workspace
        .connection
        .execute(
            "UPDATE connector_sign_ins SET plain = 'different-broken-json' WHERE connector = 'linear'",
            [],
        )
        .unwrap();
    assert!(matches!(
        workspace.complete_plugin_connector_sign_in(stale),
        Err(Error::ConnectorSignIn(ConnectorFailure::Changed))
    ));
    assert!(keychain.entries.lock().unwrap().is_empty());

    use crate::connector_calls::{ReviewedConnectorTool, ToolChoice};

    let mut sign_in = sign_in("Riley");
    sign_in.tools = ["list_issues", "get_issue", "list_teams", "list_projects"]
        .map(|name| ToolShape {
            name: name.into(),
            kind: ToolKind::Read,
            input: serde_json::json!({"type": "object"}),
            output: None,
        })
        .to_vec();
    let reviews: Vec<_> = sign_in
        .tools
        .iter()
        .map(|tool| ReviewedConnectorTool::new("linear", &tool.name, "", tool.kind, &tool.input))
        .collect();
    let settings = workspace
        .review_connector_tools("linear", &reviews)
        .unwrap();
    for (setting, choice) in
        settings
            .iter()
            .zip([ToolChoice::Block, ToolChoice::Ask, ToolChoice::Allow])
    {
        workspace
            .choose_connector_tools(std::slice::from_ref(&setting.key), true, choice)
            .unwrap();
    }
    assert_eq!(settings[3].choice, ToolChoice::Allow);
    let agent = workspace
        .create_automation_agent(crate::AutomationAgentSettings::default())
        .unwrap();
    workspace
        .set_automation_connector(&agent.id, "linear", true)
        .unwrap();

    let checked = begin(&workspace, PLANTED)
        .check(ADDRESS, &sign_in, |result, _| {
            Box::pin(async { Ok(result.clone()) })
        })
        .await
        .unwrap();
    let linear = workspace
        .complete_plugin_connector_sign_in(checked)
        .unwrap();
    assert_eq!(linear.status, PluginConnectorStatus::Connected);
    assert_eq!(linear.account.unwrap().name, "Riley");
    let recovered: Vec<_> = reviews
        .iter()
        .map(|review| workspace.connector_tool_setting(review).unwrap().unwrap())
        .collect();
    assert_eq!(recovered[0].choice, ToolChoice::Block);
    assert_eq!(recovered[1].choice, ToolChoice::Ask);
    assert!(
        recovered[..2]
            .iter()
            .all(|setting| setting.review.is_none())
    );
    assert!(
        recovered[2..]
            .iter()
            .all(|setting| setting.choice == ToolChoice::Block && setting.review.is_some())
    );
    assert!(
        workspace
            .automation_connector_choices(&agent.id)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn connector_storage_failure_is_not_reported_as_a_damaged_sign_in() {
    let root = tempfile::tempdir().unwrap();
    let mut workspace = open(&root.path().join("workspace.sqlite3"), &Arc::default());
    workspace
        .connection
        .execute_batch("ALTER TABLE connector_sign_ins RENAME TO sign_ins_unavailable")
        .unwrap();

    assert!(matches!(
        workspace.plugin_connector(PluginConnectorId::Linear),
        Err(Error::Database(_))
    ));
    assert!(matches!(
        workspace.disconnect_plugin_connector(PluginConnectorId::Linear),
        Err(Error::Database(_))
    ));
}

#[tokio::test]
async fn restore_keeps_the_current_workspace_when_a_saved_sign_in_is_unreadable() {
    let root = tempfile::tempdir().unwrap();
    let source_path = root.path().join("source.sqlite3");
    let backup_path = root.path().join("portable.sqlite3");
    let keychain = Arc::new(MemoryKeychain::default());
    let mut source = open(&source_path, &keychain);
    source.backup(&backup_path).unwrap();

    for (name, damage) in [
        (
            "invalid-binding",
            "UPDATE connector_sign_ins SET plain = 'broken-json' WHERE field = 'binding'",
        ),
        (
            "missing-binding",
            "DELETE FROM connector_sign_ins WHERE field = 'binding'",
        ),
    ] {
        let target_path = root.path().join(format!("{name}.sqlite3"));
        let mut target = open(&target_path, &keychain);
        target
            .complete_plugin_connector_sign_in(checked(begin(&target, PLANTED), "Riley Hart").await)
            .unwrap();
        target.connection.execute(damage, []).unwrap();
        drop(target);

        let error = Workspace::restore(&target_path, &backup_path).unwrap_err();
        assert!(error.to_string().contains("Could not read the saved keys"));
        let target = open(&target_path, &keychain);
        assert!(storage::read(&target.connection, &PluginConnectorId::Linear.into()).is_err());
        assert_eq!(
            target.linear_connector().unwrap().status,
            PluginConnectorStatus::SignInAgain
        );
    }
}

#[test]
fn hosted_resume_cannot_pair_an_old_key_with_a_replacement_binding() {
    use crate::{connector_calls::ToolChoice, source::ExtensionRegistry};
    use std::sync::mpsc::channel;

    let root = tempfile::tempdir().unwrap();
    let origin = root.path().join("harbor");
    std::fs::create_dir(&origin).unwrap();
    std::fs::write(
        origin.join("plugin.json"),
        r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json","name":"harbor"}"#,
    ).unwrap();
    std::fs::write(
        origin.join("mcp.json"),
        r#"{
            "$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json",
            "mcpServers":{"crm":{
                "type":"streamable-http","url":"https://harbor.test/mcp",
                "extensions":{"dev.ticketd":{
                    "signIn":{"TOKEN":{"title":"Token","header":"Authorization: Bearer {value}"}}
                }}
            }}
        }"#,
    )
    .unwrap();
    let path = root.path().join("workspace.sqlite3");
    let keys = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&path, &keys);
    let registry = ExtensionRegistry::new(root.path().join("extensions")).plugins();
    let plugin = registry
        .add(registry.prepare(&origin).unwrap(), &workspace)
        .unwrap();
    let server = &plugin.folder.servers[0];
    let id = ConnectorId::from_plugin(&plugin.folder, &server.name).unwrap();

    let connect = |workspace: &mut Workspace, secret: &str, name: &str| {
        let tool = FolderTool {
            shape: ToolShape {
                name: name.into(),
                kind: ToolKind::Read,
                input: serde_json::json!({"type":"object"}),
                output: None,
            },
            description: name.into(),
        };
        let values = BTreeMap::from([("TOKEN".into(), secret.into())]);
        let pending = workspace
            .begin_folder_connector_sign_in(plugin.clone(), server, values)
            .unwrap();
        workspace
            .complete_folder_connector_sign_in(pending.check(vec![tool]).unwrap(), &registry)
            .unwrap();
    };
    connect(&mut workspace, PLANTED, "old_account");
    let (entered, received) = channel();
    let (released, proceed) = channel();
    *keys.on_read.lock().unwrap() = Some(Box::new(move || {
        entered.send(()).unwrap();
        proceed.recv_timeout(Duration::from_secs(5)).unwrap();
    }));
    std::thread::scope(|scope| {
        let resume = scope.spawn(|| {
            let workspace = open(&path, &keys);
            workspace.resumed_folder_sign_in(plugin.clone(), server)
        });
        received.recv_timeout(Duration::from_secs(5)).unwrap();
        connect(&mut workspace, REPLACEMENT, "new_account");
        let tool = crate::connector_calls::ReviewedConnectorTool::new(
            id.as_str(),
            "new_account",
            "",
            ToolKind::Read,
            &serde_json::json!({"input":{"type":"object"},"output":null}),
        );
        let setting = workspace.connector_tool_setting(&tool).unwrap().unwrap();
        workspace
            .choose_connector_tools(std::slice::from_ref(&setting.key), true, ToolChoice::Ask)
            .unwrap();
        released.send(()).unwrap();
        assert!(resume.join().unwrap().is_err());
        let tools = workspace
            .folder_connector_tools(&id, &plugin.revision)
            .unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].shape.name, "new_account");
        assert_eq!(
            workspace.connector_tool_choice(&setting.key).unwrap(),
            ToolChoice::Ask
        );
    });
}
