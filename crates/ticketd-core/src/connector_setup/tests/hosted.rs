use super::*;
use crate::connector_calls::{ReviewedConnectorTool, ToolChoice};
use serde_json::json;

const RESOURCE: &str = "https://hosted.example/mcp";

fn tool(name: &str) -> FolderTool {
    FolderTool {
        shape: ToolShape {
            name: name.into(),
            kind: ToolKind::Change,
            input: json!({"type": "object"}),
            output: None,
        },
        description: name.into(),
    }
}

#[test]
fn hosted_browser_sign_in_fences_replacements_and_preserves_compatible_updates() {
    let folder = tempfile::tempdir().unwrap();
    let origin = folder.path().join("folder");
    std::fs::create_dir(&origin).unwrap();
    let manifest = origin.join("plugin.json");
    std::fs::write(
        &manifest,
        json!({
            "$schema": "https://agent-plugins.org/schemas/1.1.0/plugin.schema.json",
            "name": "harbor",
            "displayName": "Harbor",
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        origin.join("mcp.json"),
        json!({
            "$schema": "https://agent-plugins.org/schemas/1.1.0/mcp.schema.json",
            "mcpServers": {"crm":{"type":"streamable-http", "url": RESOURCE}},
        })
        .to_string(),
    )
    .unwrap();
    let registry = ExtensionRegistry::new(folder.path().join("extensions")).plugins();
    let keychain = Arc::new(MemoryKeychain::default());
    let path = folder.path().join("workspace.sqlite3");
    let mut workspace = open(&path, &keychain);
    let approved = registry
        .add(registry.prepare(&origin).unwrap(), &workspace)
        .unwrap();
    let entry = &approved.folder.servers[0];
    let id = ConnectorId::from_plugin(&approved.folder, &entry.name).unwrap();
    let pending = |workspace: &Workspace| {
        workspace
            .begin_folder_connector_sign_in(approved.clone(), entry, BTreeMap::new())
            .unwrap()
    };
    let grant = |access_token: &str| BrowserGrant {
        resource: RESOURCE.into(),
        token_endpoint: "https://authorization.example/token".into(),
        revocation_endpoint: Some("https://authorization.example/revoke".into()),
        client_id: "synthetic-client".into(),
        client_secret: Some("planted-hosted-client-secret".into()),
        auth_method: BrowserClientAuth::ClientSecretBasic,
        access_token: access_token.into(),
        refresh_token: Some("planted-hosted-refresh-token".into()),
        expires_at: None,
    };
    let tools = || vec![tool("edit"), tool("remove")];

    let mut invalid = grant(PLANTED);
    invalid.resource = "https://hosted.example/other".into();
    assert!(pending(&workspace).check_browser(invalid, tools()).is_err());
    assert!(
        pending(&workspace)
            .check_browser(grant(PLANTED), vec![tool("planted-hosted-refresh-token")])
            .is_err()
    );
    assert!(keychain.entries.lock().unwrap().is_empty());

    let checked = pending(&workspace)
        .check_browser(grant(PLANTED), tools())
        .unwrap();
    let view = workspace
        .complete_folder_connector_sign_in(checked, &registry)
        .unwrap();
    assert!(view.uses_browser);
    assert_eq!(view.status, PluginConnectorStatus::Connected);
    assert!(view.account.is_none());
    let original_binding = view.binding_revision.unwrap();
    assert_eq!(
        workspace
            .folder_connector_binding_revision(&approved, entry)
            .unwrap(),
        Some(original_binding)
    );
    assert!(
        serde_json::to_value(&view)
            .unwrap()
            .get("binding_revision")
            .is_none()
    );
    assert!(!serde_json::to_string(&view).unwrap().contains("planted-"));

    let reviewed = |name| {
        let tool = tool(name);
        ReviewedConnectorTool::new(
            id.as_str(),
            name,
            &tool.description,
            tool.shape.kind,
            &json!({"input": tool.shape.input, "output": tool.shape.output}),
        )
    };
    let setting = |workspace: &Workspace, name| {
        workspace
            .connector_tool_setting(&reviewed(name))
            .unwrap()
            .unwrap()
    };
    for (name, choice) in [("edit", ToolChoice::Allow), ("remove", ToolChoice::Block)] {
        workspace
            .choose_connector_tools(&[setting(&workspace, name).key], true, choice)
            .unwrap();
    }
    let agent = workspace.create_new_automation_agent().unwrap();
    workspace
        .set_automation_connector(&agent.id, id.as_str(), true)
        .unwrap();

    let original_credentials = workspace
        .folder_connector_credentials(&approved, entry)
        .unwrap();
    let original_token = original_credentials.read_for_check().unwrap();
    let replacement = |workspace: &Workspace| {
        pending(workspace)
            .check_browser(grant(REPLACEMENT), tools())
            .unwrap()
    };
    let before = replacement(&workspace);
    assert!(matches!(
        workspace.complete_folder_connector_sign_in_if(before, &registry, || false),
        Err(Error::ConnectorSignIn(ConnectorFailure::Browser(
            BrowserSignInError::Cancelled
        )))
    ));
    assert_eq!(setting(&workspace, "edit").choice, ToolChoice::Allow);
    assert_eq!(keychain.entries.lock().unwrap().len(), 1);

    let checked = replacement(&workspace);
    let view = workspace
        .complete_folder_connector_sign_in(checked, &registry)
        .unwrap();
    assert_ne!(view.binding_revision.unwrap(), original_binding);
    assert!(
        !original_credentials
            .record_folder_sign_in_refusal(Some(&original_token))
            .unwrap()
    );
    assert_eq!(setting(&workspace, "edit").choice, ToolChoice::Ask);
    assert_eq!(setting(&workspace, "remove").choice, ToolChoice::Block);
    assert!(
        workspace
            .automation_connector_choices(&agent.id)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        workspace
            .automation_connector_requests(&agent.id)
            .unwrap()
            .len(),
        1
    );
    let selected = storage::read(&workspace.connection, &id).unwrap();
    assert!(selected.browser);
    let reference = selected.reference.unwrap();

    let stale = replacement(&workspace);
    std::fs::write(
        &manifest,
        std::fs::read_to_string(&manifest)
            .unwrap()
            .replace("Harbor", "Harbor CRM"),
    )
    .unwrap();
    let (update, _) = registry.prepare_update(&approved.folder.name).unwrap();
    let updated = registry.add(update, &workspace).unwrap();
    let entry = &updated.folder.servers[0];
    assert!(
        workspace
            .complete_folder_connector_sign_in(stale, &registry)
            .is_err()
    );
    assert!(
        workspace
            .resume_plugin_connector(&registry, &updated, entry)
            .unwrap()
            .is_some()
    );
    drop(workspace);

    let mut workspace = open(&path, &keychain);
    let resumed = workspace
        .resumed_folder_sign_in(updated.clone(), entry)
        .unwrap();
    let credentials = resumed.resumed_browser().unwrap();
    let key = credentials.read_for_check().unwrap();
    assert_eq!(key.folder_browser_token(RESOURCE), Some(REPLACEMENT));
    assert!(
        key.folder_browser_token("https://hosted.example/elsewhere")
            .is_none()
    );
    workspace
        .refresh_resumed_folder_tools(&registry, resumed.check(tools()).unwrap())
        .unwrap();
    assert_eq!(
        storage::read(&workspace.connection, &id)
            .unwrap()
            .credential_reference(),
        Some((BROWSER_GRANT, reference))
    );
    assert_eq!(setting(&workspace, "remove").choice, ToolChoice::Block);

    let refused = workspace
        .folder_connector_credentials(&updated, entry)
        .unwrap();
    let rejected_token = refused.read_for_check().unwrap();
    assert!(
        refused
            .record_folder_sign_in_refusal(Some(&rejected_token))
            .unwrap()
    );
    assert_eq!(
        workspace
            .folder_connector_view(&updated, entry)
            .unwrap()
            .status,
        PluginConnectorStatus::SignInAgain
    );
    assert_eq!(setting(&workspace, "remove").choice, ToolChoice::Block);
    assert_eq!(keychain.entries.lock().unwrap().len(), 1);

    let checked = workspace
        .begin_folder_connector_sign_in(updated.clone(), entry, BTreeMap::new())
        .unwrap()
        .check_browser(grant(PLANTED), tools())
        .unwrap();
    let disconnect = workspace.begin_folder_disconnect(&updated, entry).unwrap();
    let (view, revocation) = workspace
        .complete_folder_disconnect(disconnect, &registry)
        .unwrap();
    assert!(!view.uses_browser);
    assert_eq!(view.binding_revision, None);
    assert_eq!(view.status, PluginConnectorStatus::Disconnected);
    assert!(revocation.is_some());
    assert!(
        workspace
            .complete_folder_connector_sign_in(checked, &registry)
            .is_err()
    );
    assert!(keychain.entries.lock().unwrap().is_empty());
}
