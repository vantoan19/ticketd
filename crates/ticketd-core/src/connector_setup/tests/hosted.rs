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

#[test]
fn a_damaged_plugin_sign_in_keeps_its_neighbor_available_and_can_be_recovered() {
    for bundled in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let origin = root.path().join("folder");
        std::fs::create_dir(&origin).unwrap();
        std::fs::write(
            origin.join("plugin.json"),
            r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json","name":"harbor"}"#,
        )
        .unwrap();
        std::fs::write(
            origin.join("mcp.json"),
            r#"{
                "$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json",
                "mcpServers":{
                    "broken":{"type":"streamable-http","url":"https://broken.example/mcp"},
                    "healthy":{"type":"streamable-http","url":"https://healthy.example/mcp"},
                    "program":{"type":"stdio","command":"./run"}
                }
            }"#,
        )
        .unwrap();
        std::fs::write(origin.join("run"), "synthetic program").unwrap();
        let registry = ExtensionRegistry::new(root.path().join("extensions")).plugins();
        let keychain = Arc::new(MemoryKeychain::default());
        let mut workspace = open(&root.path().join("workspace.sqlite3"), &keychain);
        let prepared = if bundled {
            let bundle = root.path().join("harbor.ticketd-plugin");
            crate::plugins::bundle::pack(&origin, &bundle).unwrap();
            registry.prepare_import(&bundle).unwrap().0
        } else {
            registry.prepare(&origin).unwrap()
        };
        let plugin = registry.add(prepared, &workspace).unwrap();
        let entry = |name| {
            plugin
                .folder
                .servers
                .iter()
                .find(|entry| entry.name == name)
                .unwrap()
        };
        let id = |name| ConnectorId::from_plugin(&plugin.folder, name).unwrap();
        let read = FolderTool {
            shape: ToolShape {
                kind: ToolKind::Read,
                ..tool("find").shape
            },
            description: "Find".into(),
        };
        let checked = |workspace: &Workspace, name| {
            workspace
                .begin_folder_connector_sign_in(plugin.clone(), entry(name), BTreeMap::new())
                .unwrap()
                .check(vec![read.clone()])
                .unwrap()
        };
        let healthy = checked(&workspace, "healthy");
        workspace
            .complete_folder_connector_sign_in(healthy, &registry)
            .unwrap();

        let unverified = Uuid::new_v4();
        keychain.put(unverified, b"").unwrap();
        workspace
            .connection
            .execute(
                "INSERT INTO connector_sign_ins VALUES
             (?1, ?2, 'binding', NULL, 'broken-json'),
             (?1, ?2, 'browser_grant', ?3, NULL)",
                rusqlite::params![
                    id("broken").as_str(),
                    plugin.revision,
                    unverified.to_string()
                ],
            )
            .unwrap();
        let broken = workspace
            .folder_connector_view(&plugin, entry("broken"))
            .unwrap();
        assert_eq!(broken.status, PluginConnectorStatus::SignInAgain);
        assert!(broken.account.is_none());
        assert!(
            workspace
                .folder_connector_tools(&id("broken"), &plugin.revision)
                .unwrap()
                .is_empty()
        );
        assert!(
            workspace
                .folder_connector_refresh_revision(&plugin, entry("broken"))
                .unwrap()
                .is_none()
        );
        assert!(
            workspace
                .folder_connector_credentials(&plugin, entry("broken"))
                .is_err()
        );
        assert_eq!(
            workspace
                .folder_connector_view(&plugin, entry("healthy"))
                .unwrap()
                .status,
            PluginConnectorStatus::Connected
        );

        assert!(
            !storage::has_plugin_binding(&workspace.connection, id("broken").as_str()).unwrap()
        );
        assert!(
            storage::has_plugin_binding(&workspace.connection, id("healthy").as_str()).unwrap()
        );

        let stale = checked(&workspace, "broken");
        let disconnect = workspace
            .begin_folder_disconnect(&plugin, entry("broken"))
            .unwrap();
        let (disconnected, revocation) = workspace
            .complete_folder_disconnect(disconnect, &registry)
            .unwrap();
        assert_eq!(disconnected.status, PluginConnectorStatus::Disconnected);
        assert!(revocation.is_none());
        assert!(keychain.entries.lock().unwrap().contains_key(&unverified));
        assert!(matches!(
            workspace.complete_folder_connector_sign_in(stale, &registry),
            Err(Error::ConnectorSignIn(ConnectorFailure::Changed))
        ));

        let reviews = ["broken", "program"].map(|name| {
            ReviewedConnectorTool::new(
                id(name).as_str(),
                &read.shape.name,
                &read.description,
                ToolKind::Read,
                &json!({"input": read.shape.input, "output": read.shape.output}),
            )
        });
        // A successful empty inventory leaves no policy rows. Damage to the
        // binding must not make the replacement's first read trusted.
        let begin = |workspace: &Workspace| {
            workspace
                .begin_program_connector_sign_in(plugin.clone(), entry("program"), BTreeMap::new())
                .unwrap()
        };
        workspace
            .complete_program_connector_sign_in(begin(&workspace), &registry, vec![], None)
            .unwrap();
        workspace.connection.execute(
            "UPDATE connector_sign_ins SET plain = 'broken-json' WHERE connector = ?1 AND field = 'binding'",
            [id("program").as_str()],
        ).unwrap();
        workspace
            .complete_program_connector_sign_in(
                begin(&workspace),
                &registry,
                vec![read.clone()],
                None,
            )
            .unwrap();
        let added = workspace
            .connector_tool_setting(&reviews[1])
            .unwrap()
            .unwrap();
        assert_eq!(added.choice, ToolChoice::Block);
        assert_eq!(added.review.as_deref(), Some("new"));

        for (name, review) in ["broken", "program"].into_iter().zip(&reviews) {
            let tools = workspace
                .review_connector_tools(id(name).as_str(), std::slice::from_ref(review))
                .unwrap();
            workspace
                .choose_connector_tools(
                    std::slice::from_ref(&tools[0].key),
                    true,
                    ToolChoice::Block,
                )
                .unwrap();
            workspace
                .connection
                .execute(
                    "INSERT INTO connector_sign_ins VALUES (?1, ?2, 'binding', NULL, 'broken-json')
                 ON CONFLICT (connector, field) DO UPDATE SET plain = excluded.plain",
                    rusqlite::params![id(name).as_str(), plugin.revision],
                )
                .unwrap();
        }
        let fixed = checked(&workspace, "broken");
        assert_eq!(
            workspace
                .complete_folder_connector_sign_in(fixed, &registry)
                .unwrap()
                .status,
            PluginConnectorStatus::Connected
        );
        let program = workspace
            .begin_program_connector_sign_in(plugin.clone(), entry("program"), BTreeMap::new())
            .unwrap();
        assert_eq!(
            workspace
                .complete_program_connector_sign_in(program, &registry, vec![read], None)
                .unwrap()
                .status,
            PluginConnectorStatus::Connected
        );

        for review in reviews {
            let setting = workspace.connector_tool_setting(&review).unwrap().unwrap();
            assert_eq!(setting.choice, ToolChoice::Block);
            assert!(setting.review.is_none());
        }

        let unverified = Uuid::new_v4();
        keychain.put(unverified, b"").unwrap();
        workspace.connection.execute(
            "UPDATE connector_sign_ins SET plain = 'broken-json' WHERE connector = ?1 AND field = 'binding'",
            [id("program").as_str()],
        ).unwrap();
        workspace.connection.execute(
            "INSERT INTO connector_sign_ins VALUES (?1, ?2, 'program-key:unverified', ?3, NULL)",
            rusqlite::params![id("program").as_str(), plugin.revision, unverified.to_string()],
        ).unwrap();
        workspace
            .connection
            .execute_batch("ALTER TABLE connector_sign_ins RENAME TO sign_ins_unavailable")
            .unwrap();
        assert!(matches!(
            workspace.folder_connector_view(&plugin, entry("healthy")),
            Err(Error::Database(_)),
        ));
        workspace
            .connection
            .execute_batch("ALTER TABLE sign_ins_unavailable RENAME TO connector_sign_ins")
            .unwrap();

        // A changed installation must still be approvable when the damaged
        // program cannot contribute a rebind candidate.
        std::fs::write(origin.join("run"), "updated synthetic program").unwrap();
        let prepared = if bundled {
            let update = root.path().join("update.ticketd-plugin");
            crate::plugins::bundle::pack(&origin, &update).unwrap();
            registry.prepare_import(&update).unwrap().0
        } else {
            assert!(registry.look().unwrap()[0].changes_pending);
            registry.prepare_update("harbor").unwrap().0
        };
        let updated = registry.add(prepared, &workspace).unwrap();
        for server in &updated.folder.servers {
            let resumed = workspace
                .resume_plugin_connector(&registry, &updated, server)
                .unwrap();
            assert_eq!(
                resumed.is_some(),
                server.name != "program",
                "{}",
                server.name
            );
        }
        assert!(keychain.entries.lock().unwrap().contains_key(&unverified));

        let removal = workspace
            .preview_plugin_removal(&registry, &plugin.folder.name)
            .unwrap();
        workspace.remove_plugin(&registry, &removal).unwrap();
        assert!(registry.list().unwrap().is_empty());
        assert!(keychain.entries.lock().unwrap().contains_key(&unverified));
    }
}
