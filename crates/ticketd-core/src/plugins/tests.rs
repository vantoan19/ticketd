use super::read;
use crate::source::ExtensionRegistry;
use std::fs;

fn folder(name: &str, servers: &str) -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    fs::write(
        folder.path().join("plugin.json"),
        format!(
            r#"{{
        "$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json",
        "name":"{name}"
    }}"#
        ),
    )
    .unwrap();
    fs::write(
        folder.path().join("mcp.json"),
        format!(
            r#"{{
        "$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json",
        "mcpServers":{{{servers}}}
    }}"#
        ),
    )
    .unwrap();
    folder
}

#[test]
fn reads_a_standard_folder_without_ticketd_fields_or_a_program_start() {
    let folder = folder(
        "example",
        r#"
        "docs":{"type":"streamable-http","url":"https://docs.example/mcp",
                "extensions":{"org.example":{"color":"blue"}}},
        "local":{"type":"stdio","command":"sh","args":["-c","touch started"]}
    "#,
    );
    let registry = ExtensionRegistry::new(folder.path().join("extensions"));
    let report = read(folder.path(), &registry).unwrap();
    assert_eq!(report.display_name, "example");
    assert_eq!(report.servers.len(), 2);
    assert_eq!(report.servers[0].hosts, ["docs.example"]);
    assert_eq!(report.servers[1].name, "local");
    let servers = serde_json::to_value(&report.servers).unwrap();
    assert_eq!(servers[0]["type"], "streamable-http");
    assert_eq!(servers[1]["type"], "stdio");
    assert!(report.warnings.is_empty());
    assert!(!folder.path().join("started").exists());
}

#[test]
fn refuses_a_bad_manifest_but_names_and_ignores_unknown_properties() {
    let folder = folder("sample", r#""ok":{"type":"stdio","command":"node"}"#);
    let registry = ExtensionRegistry::new(folder.path().join("extensions"));
    let file = folder.path().join("plugin.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    manifest["extraInfo"] = true.into();
    fs::write(&file, manifest.to_string()).unwrap();
    assert!(
        read(folder.path(), &registry)
            .unwrap()
            .warnings
            .join(" ")
            .contains("extraInfo")
    );
    for (field, bad) in [
        ("name", "bad..name"),
        ("name", "bad--name"),
        ("name", "Bad"),
        ("name", "-bad"),
        ("name", "bad."),
        ("name", "bad/name"),
        ("author", "invalid"),
        ("keywords", "bad"),
        ("extensions", "bad"),
        ("$schema", "1.0"),
    ] {
        let mut invalid = manifest.clone();
        invalid[field] = bad.into();
        fs::write(&file, invalid.to_string()).unwrap();
        let error = read(folder.path(), &registry).unwrap_err();
        assert!(
            matches!(error, super::FolderError::Refused(_)) && error.to_string().contains(field),
            "{error}"
        );
    }
}

#[test]
fn keeps_usable_servers_and_explains_each_invalid_entry_without_echoing_values() {
    let folder = folder(
        "sample",
        r#"
        "old":{"type":"sse","url":"https://old.example/mcp"},
        "missing":{"type":"stdio"},
        "extra":{"type":"stdio","command":"x","arg":[]},
        "args":{"type":"stdio","command":"x","args":[1]},
        "environment":{"type":"stdio","command":"x","env":{"plugin_root":"PRIVATE"}},
        "insecure":{"type":"streamable-http","url":"http://wrong.example/PRIVATE"},
        "credentials":{"type":"streamable-http","url":"https://me:PRIVATE@host.com/"},
        "headers":{"type":"streamable-http","url":"https://host.test/","headers":{"Authorization":["PRIVATE"]}},
        "bad-name":{"type":"streamable-http","url":"https://host.test/","headers":{"X API Key":"PRIVATE"}},
        "bad-value":{"type":"streamable-http","url":"https://host.test/","headers":{"X-Key":"PRIVATE\u0001"}},
        "bad-template":{"type":"streamable-http","url":"https://host.test/","extensions":{"dev.ticketd":{
            "signIn":{"ACME_KEY":{"title":"Key","header":"X API Key: PRIVATE {value}"}}}}},
        "typo":{"type":"stdio","command":"x","extensions":{"dev.ticketd":{"ticket":{}}}},
        "good":{"type":"stdio","command":"node"}
    "#,
    );
    let registry = ExtensionRegistry::new(folder.path().join("extensions"));
    let report = read(folder.path(), &registry).unwrap();
    assert_eq!(report.servers.len(), 1);
    assert_eq!(report.servers[0].name, "good");
    let warnings = report.warnings.join(" ");
    for hint in [
        "old",
        "sse",
        "missing",
        "command",
        "extra",
        "arg",
        "args",
        "environment",
        "plugin_root",
        "insecure",
        "https",
        "credentials",
        "headers",
        "bad-name",
        "bad-value",
        "bad-template",
        "typo",
        "ticket",
    ] {
        assert!(warnings.contains(hint), "{hint}: {warnings}");
    }
    assert!(!warnings.contains("PRIVATE"));
}

#[test]
fn distinguishes_a_broken_or_empty_mcp_file_from_a_refused_manifest() {
    let folder = folder("plain", "");
    let registry = ExtensionRegistry::new(folder.path().join("extensions"));
    let file = folder.path().join("mcp.json");
    for (raw, hint) in [
        ("{", "line"),
        (
            r#"["https://agent-plugins.org/schemas/1.1.0/mcp.schema.json",{"ok":{"type":"stdio","command":"node"}}]"#,
            "object",
        ),
        (r#""PRIVATE""#, "object"),
        (
            r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json","mcpServers":{"twice":{},"twice":{}}}"#,
            "twice",
        ),
        (
            r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json","mcpServers":"PRIVATE"}"#,
            "mcpServers",
        ),
        (
            r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json","mcpServers":"PRIVATE","mcpServers":{}}"#,
            "mcpServers",
        ),
        (r#"{"$schema":"1.0","mcpServers":{}}"#, "$schema"),
        (
            r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json","mcpServers":{},"oops":true}"#,
            "oops",
        ),
        (
            r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json","mcpServers":{}}"#,
            "mcpServers",
        ),
        (
            r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json","mcpServers":{"old":{"type":"sse"}}}"#,
            "old",
        ),
    ] {
        fs::write(&file, raw).unwrap();
        let err = read(folder.path(), &registry).unwrap_err();
        assert!(!err.to_string().contains("PRIVATE"));
        assert!(
            matches!(err, super::FolderError::NothingToUse(_)) && err.to_string().contains(hint),
            "{err}"
        );
    }
}

#[test]
fn reports_declared_actions_and_the_first_usable_ticket_source_in_file_order() {
    let folder = folder(
        "sample.example",
        r#"
        "web":{"type":"streamable-http","url":"https://docs.example/mcp","extensions":{"dev.ticketd":{
            "signIn":{"DOCS_TOKEN":{"title":"Token","header":"Authorization: Bearer {value}"}},
            "tickets":{"place":"Site"}}}},
        "zulu":{"type":"stdio","command":"node","extensions":{"dev.ticketd":{
            "signIn":{"ACME_KEY":{"title":"Key","help":"Open Profile"},"ACME_URL":{"title":"Address","secret":false}},
            "hosts":["tracker.example"],"tickets":{"place":"Project"},
            "tools":{"set_status":{"kind":"change","now":"issue_now"},"find_builds":{"kind":"read"}}
        }}},
        "alpha":{"type":"stdio","command":"python3","extensions":{"dev.ticketd":{"tickets":{"place":"Board"}}}}
    "#,
    );
    let registry = ExtensionRegistry::new(folder.path().join("extensions"));
    let report = read(folder.path(), &registry).unwrap();
    let servers = &report.servers;
    assert_eq!(servers.len(), 3);
    assert!(servers[0].tickets.is_none());
    assert_eq!(servers[1].name, "zulu");
    assert_eq!(servers[1].hosts, ["tracker.example"]);
    assert!(servers[1].sign_in.contains(&"ACME_KEY".into()));
    assert_eq!(
        servers[1].tools["set_status"].now.as_deref(),
        Some("issue_now")
    );
    let tickets = servers[1].tickets.as_ref().unwrap();
    assert_eq!(tickets.id, "sample-example");
    assert_eq!(tickets.place, "Project");
    assert!(servers[2].tickets.is_none());
    let warnings = report.warnings.join(" ");
    assert!(warnings.contains("web") && warnings.contains("alpha"));
}

#[test]
fn rejects_invalid_ticketd_settings_including_reserved_sign_in_names() {
    let mut settings = Vec::new();
    for key in [
        "PATH",
        "Home",
        "XDG_CONFIG_HOME",
        "LC_TIME",
        "HTTP_PROXY",
        "SSL_CERT_FILE",
        "PROGRAMFILES(X86)",
        "TICKETD_ACCESS",
        "PLUGIN_ROOT",
        "PLUGIN_DATA",
        "1BAD",
        "bad-name",
    ] {
        settings.push(serde_json::json!({"signIn":{(key):{"title":"Key"}}}));
    }
    settings.extend([
        serde_json::json!({"signIn":{"ACME_KEY":{"secret":true}}}),
        serde_json::json!({"signIn":{"ACME_KEY":{"title":"Key","secret":"yes"}}}),
        serde_json::json!({"signIn":{"ACME_KEY":{"title":"Key","header":"Authorization: {value}"}}}),
        serde_json::json!({"hosts":["https://example.com/path"]}),
        serde_json::json!({"tools":{"example":{"kind":"erase"}}}),
        serde_json::json!({"tools":{"example":{"now":false}}}),
        serde_json::json!({"tickets":{"place":""}}),
    ]);
    for own in settings {
        let folder = folder(
            "sample",
            &format!(
                r#""bad":{{"type":"stdio","command":"node","extensions":{{"dev.ticketd":{own}}}}}"#
            ),
        );
        let registry = ExtensionRegistry::new(folder.path().join("extensions"));
        let error = read(folder.path(), &registry).unwrap_err().to_string();
        assert!(error.contains("bad"), "{own}: {error}");
    }
}

#[test]
fn reports_ignored_content_and_rejects_commands_or_working_directories_outside_the_folder() {
    let folder = folder(
        "sample",
        r#"
        "up":{"type":"stdio","command":"./../outside"},
        "escape":{"type":"stdio","command":"node","cwd":"${PLUGIN_ROOT}/../outside"},
        "data":{"type":"stdio","command":"node","cwd":"${PLUGIN_DATA}/cache"},
        "absolute":{"type":"stdio","command":"/bin/sh"},
        "local":{"type":"stdio","command":"./serve","cwd":"./"}
    "#,
    );
    let path = folder.path();
    fs::create_dir(path.join("skills")).unwrap();
    fs::write(path.join("hooks.json"), "{}").unwrap();
    fs::write(path.join("serve"), "").unwrap();
    let registry = ExtensionRegistry::new(path.join("extensions"));
    let report = read(path, &registry).unwrap();
    assert_eq!(
        report
            .servers
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        ["data", "local"]
    );
    for key in ["skills", "hooks.json", "up", "escape", "absolute"] {
        assert!(report.warnings.iter().any(|w| w.contains(key)), "{key}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let outside = tempfile::tempdir().unwrap();
        fs::create_dir(path.join("bin")).unwrap();
        symlink(outside.path(), path.join("bin/out")).unwrap();
        symlink(outside.path(), path.join("skills/ignored")).unwrap();
        symlink("serve", path.join("inside")).unwrap();
        let report = read(path, &registry).unwrap();
        assert!(report.warnings.iter().any(|w| w.contains("bin/out")));
        assert!(!report.warnings.iter().any(|w| w.contains("skills/ignored")));
        assert!(!report.warnings.iter().any(|w| w.contains("\"inside\"")));
        fs::rename(path.join("mcp.json"), outside.path().join("mcp.json")).unwrap();
        symlink(outside.path().join("mcp.json"), path.join("mcp.json")).unwrap();
        assert!(
            read(path, &registry)
                .unwrap_err()
                .to_string()
                .contains("mcp.json")
        );
    }
}

#[test]
fn protects_builtin_and_registered_names_and_only_offers_valid_ticket_ids() {
    let dir = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(dir.path().to_path_buf());
    for record in ["company-docs", "tracker"] {
        fs::write(dir.path().join(format!("{record}.json")), "{}").unwrap();
    }
    let entry = r#""ok":{"type":"stdio","command":"node","extensions":{"dev.ticketd":{"tickets":{"place":"Board"}}}}"#;
    for name in [
        "github",
        "linear",
        "local",
        "take.ownership",
        "atlassian",
        "notion",
        "jira",
        "confluence",
        "company.docs",
        "tracker",
    ] {
        let folder = folder(name, entry);
        let err = read(folder.path(), &registry).unwrap_err();
        assert!(err.to_string().contains(name), "{err}");
    }
    let folder = folder("3rd", entry);
    let file = folder.path().join("plugin.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    manifest["displayName"] = "Linear".into();
    fs::write(&file, manifest.to_string()).unwrap();
    let report = read(folder.path(), &registry).unwrap();
    assert_eq!(report.display_name, "3rd");
    assert!(report.servers[0].tickets.is_none());
    assert!(report.warnings.join(" ").contains("tickets"));
}

#[test]
fn only_an_approved_copy_can_supply_an_online_connector() {
    let folder = folder(
        "acme.docs",
        r#""docs":{"type":"streamable-http","url":"https://docs.example/mcp?token=PRIVATE",
                   "headers":{"Authorization":"Bearer PRIVATE"}}"#,
    );
    let device = tempfile::tempdir().unwrap();
    let extensions = ExtensionRegistry::new(device.path().join("extensions"));
    let plugins = extensions.plugins();

    let prepared = plugins.prepare(folder.path()).unwrap();
    assert!(plugins.list().unwrap().is_empty());
    let inspection = serde_json::to_string(prepared.folder()).unwrap();
    assert!(inspection.contains("https://docs.example/mcp"));
    assert!(!inspection.contains("PRIVATE"));

    fs::write(folder.path().join("mcp.json"), "{}").unwrap();
    let approved = plugins.add(prepared).unwrap();
    assert_eq!(approved.folder.name, "acme.docs");

    let reopened = ExtensionRegistry::new(device.path().join("extensions")).plugins();
    let mut installed = reopened.list().unwrap();
    let registration = installed.pop().unwrap();
    let remote = registration.folder.servers[0].remote().unwrap();
    assert_eq!(
        remote.endpoint().as_str(),
        "https://docs.example/mcp?token=PRIVATE"
    );
    assert_eq!(remote.headers()["authorization"], "Bearer PRIVATE");
    assert!(
        read(folder.path(), &extensions)
            .unwrap_err()
            .to_string()
            .contains("already uses")
    );
}
