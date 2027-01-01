use super::{FolderError, read};
use crate::source::ExtensionRegistry;
use std::{fs, path::Path};

fn approval_workspace(root: &std::path::Path) -> crate::Workspace {
    crate::Workspace::open_with_keys(&root.join("approval.sqlite3"), crate::keys::Keys::memory())
        .unwrap()
}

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

fn set_manifest_field(folder: &Path, field: &str, value: serde_json::Value) {
    let file = folder.join("plugin.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    manifest[field] = value;
    fs::write(&file, manifest.to_string()).unwrap();
}

#[test]
fn the_description_comes_from_the_manifest_and_a_blank_one_is_none() {
    let folder = folder("sample", r#""ok":{"type":"stdio","command":"node"}"#);
    let registry = ExtensionRegistry::new(folder.path().join("extensions"));
    assert_eq!(read(folder.path(), &registry).unwrap().description, None);
    for (written, expected) in [
        ("  Keeps issues in step.  ", Some("Keeps issues in step.")),
        ("   ", None),
        ("", None),
    ] {
        set_manifest_field(folder.path(), "description", written.into());
        assert_eq!(
            read(folder.path(), &registry)
                .unwrap()
                .description
                .as_deref(),
            expected,
            "{written:?}"
        );
    }
}

#[test]
fn a_description_stands_for_a_service_that_comes_alone_and_not_for_one_of_several() {
    let alone = folder("sample", r#""ok":{"type":"stdio","command":"node"}"#);
    let registry = ExtensionRegistry::new(alone.path().join("extensions"));
    assert_eq!(
        read(alone.path(), &registry).unwrap().service_description(),
        "From sample"
    );
    set_manifest_field(alone.path(), "description", "Keeps issues in step.".into());
    assert_eq!(
        read(alone.path(), &registry).unwrap().service_description(),
        "Keeps issues in step."
    );

    let several = folder(
        "sample",
        r#""first":{"type":"stdio","command":"node"},"second":{"type":"stdio","command":"node"}"#,
    );
    set_manifest_field(
        several.path(),
        "description",
        "Keeps issues in step.".into(),
    );
    let registry = ExtensionRegistry::new(several.path().join("extensions"));
    let report = read(several.path(), &registry).unwrap();
    assert_eq!(report.servers.len(), 2);
    assert_eq!(report.service_description(), "From sample");
}

#[test]
fn each_skipped_skill_is_named_and_an_empty_skills_folder_is_skipped_as_a_whole() {
    let folder = folder("sample", r#""ok":{"type":"stdio","command":"node"}"#);
    let path = folder.path();
    let registry = ExtensionRegistry::new(path.join("extensions"));
    fs::create_dir_all(path.join("skills/review")).unwrap();
    fs::write(path.join("skills/review/SKILL.md"), "review").unwrap();
    fs::create_dir(path.join("skills/triage")).unwrap();
    fs::write(path.join("skills/README.md"), "not a skill").unwrap();
    let mut warnings = read(path, &registry).unwrap().warnings;
    warnings.sort();
    assert_eq!(
        warnings,
        [
            r#"Skipped skill "review". ticketd does not use it."#,
            r#"Skipped skill "triage". ticketd does not use it."#,
        ]
    );

    fs::remove_dir_all(path.join("skills")).unwrap();
    fs::create_dir(path.join("skills")).unwrap();
    assert_eq!(
        read(path, &registry).unwrap().warnings,
        [r#"Skipped "skills". ticketd does not use it."#]
    );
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
fn bundle_check_reads_only_the_download_even_when_the_name_is_installed() {
    let device = tempfile::tempdir().unwrap();
    let extensions = ExtensionRegistry::new(device.path().join("extensions"));
    let plugins = extensions.plugins();
    let source = folder("acme.docs", r#""local":{"type":"stdio","command":"node"}"#);
    plugins
        .add(
            plugins.prepare(source.path()).unwrap(),
            &approval_workspace(device.path()),
        )
        .unwrap();
    let candidate = folder(
        "acme.docs",
        r#""remote":{"type":"streamable-http","url":"https://new.example/mcp"}"#,
    );
    let download = device.path().join("docs.zip");
    super::bundle::pack(candidate.path(), &download).unwrap();

    let report = read(&download, &extensions).unwrap();
    assert_eq!(report.servers[0].hosts, ["new.example"]);
    assert_eq!(plugins.list().unwrap()[0].folder.servers[0].name, "local");
}

#[test]
fn bundle_approval_uses_the_reviewed_files_and_never_watches_the_download() {
    let device = tempfile::tempdir().unwrap();
    let extensions = device.path().join("extensions");
    let plugins = ExtensionRegistry::new(extensions.clone()).plugins();
    let source = folder("acme.docs", r#""local":{"type":"stdio","command":"./run"}"#);
    fs::write(source.path().join("run"), "reviewed").unwrap();
    let download = device.path().join("docs.ticketd-plugin");
    super::bundle::pack(source.path(), &download).unwrap();
    let origin = download.canonicalize().unwrap();

    let (prepared, review) = plugins.prepare_import(&download).unwrap();
    assert!(prepared.is_bundle());
    assert_eq!(prepared.origin(), origin);
    assert!(review.is_none());
    fs::write(&download, "changed before approval").unwrap();
    let approved = plugins
        .add(prepared, &approval_workspace(device.path()))
        .unwrap();
    assert!(approved.bundle);
    assert!(!approved.changes_pending);
    assert_eq!(
        fs::read_to_string(approved.installed.join("run")).unwrap(),
        "reviewed"
    );
    assert!(!plugins.has_approved_folder(&download).unwrap());
    assert!(plugins.develop("acme.docs", true).is_err());
    assert!(plugins.prepare_update("acme.docs").is_err());

    fs::remove_file(download).unwrap();
    let reopened = ExtensionRegistry::new(extensions).plugins();
    let installed = reopened.look().unwrap().pop().unwrap();
    assert!(installed.bundle);
    assert_eq!(installed.origin, origin);
    assert!(!installed.changes_pending);
    assert!(reopened.with_current(&installed, || ()).unwrap().is_some());
}

#[test]
fn replacing_a_bundle_reviews_changes_and_invalidates_old_approvals() {
    let device = tempfile::tempdir().unwrap();
    let workspace = approval_workspace(device.path());
    let plugins = ExtensionRegistry::new(device.path().join("extensions")).plugins();
    let original = folder(
        "acme.docs",
        r#""docs":{"type":"streamable-http","url":"https://docs.example/mcp",
        "extensions":{"dev.ticketd":{"tools":{"get":{"kind":"read"}}}}}"#,
    );
    let manifest = original.path().join("plugin.json");
    let mut metadata: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    metadata["displayName"] = "Original docs".into();
    fs::write(manifest, metadata.to_string()).unwrap();
    let first = device.path().join("first.zip");
    super::bundle::pack(original.path(), &first).unwrap();
    let (prepared, _) = plugins.prepare_import(&first).unwrap();
    let approval_id = prepared.approval_id().unwrap();
    let approved = plugins.add(prepared, &workspace).unwrap();
    assert_eq!(approved.approval_id(), approval_id);

    let (identical, _) = plugins.prepare_import(&first).unwrap();
    assert_eq!(identical.revision(), approved.revision);
    assert_ne!(identical.approval_id().unwrap(), approval_id);
    drop(identical);

    let replacement = folder(
        "acme.docs",
        r#""docs":{"type":"streamable-http","url":"https://docs.example/mcp",
        "extensions":{"dev.ticketd":{"tools":{"get":{"kind":"change"},"search":{"kind":"read"}}}}}"#,
    );
    let second = device.path().join("second.ticketd-plugin");
    super::bundle::pack(replacement.path(), &second).unwrap();
    let (cancelled, review) = plugins.prepare_import(&second).unwrap();
    let review = review.unwrap();
    assert_eq!(review.changed_files, 2);
    assert_eq!(review.previous.unwrap().display_name, "Original docs");
    assert_eq!(review.servers[0].new_tools, ["search"]);
    assert_eq!(review.servers[0].changed_tools, ["get"]);
    drop(cancelled);
    assert!(plugins.approval_lease(&approved).unwrap().is_some());

    let (stale, _) = plugins.prepare_import(&second).unwrap();
    let (selected, _) = plugins.prepare_import(&second).unwrap();
    fs::remove_file(second).unwrap();
    let updated = plugins.add(selected, &workspace).unwrap();
    assert!(plugins.add(stale, &workspace).is_err());
    assert!(plugins.approval_lease(&approved).unwrap().is_none());
    assert!(plugins.approval_lease(&updated).unwrap().is_some());
    assert_eq!(updated.added_tools("docs"), ["search"]);
    assert_eq!(
        updated.permission_changes_since("docs", approved.permission_generation()),
        (false, vec!["get".to_owned(), "search".to_owned()])
    );
}

#[test]
fn bundle_review_counts_shipped_files_even_in_unwatched_directories() {
    let device = tempfile::tempdir().unwrap();
    let plugins = ExtensionRegistry::new(device.path().join("extensions")).plugins();
    let source = folder("acme.docs", r#""local":{"type":"stdio","command":"node"}"#);
    fs::create_dir(source.path().join("empty")).unwrap();
    let first = device.path().join("first.zip");
    super::bundle::pack(source.path(), &first).unwrap();
    let (prepared, _) = plugins.prepare_import(&first).unwrap();
    plugins
        .add(prepared, &approval_workspace(device.path()))
        .unwrap();

    fs::remove_dir(source.path().join("empty")).unwrap();
    let additions = [
        "node_modules/pkg/index.js",
        "lib/__pycache__/script.pyc",
        ".config",
        "empty",
    ];
    for name in additions {
        let file = source.path().join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "shipped").unwrap();
    }
    let second = device.path().join("second.zip");
    super::bundle::pack(source.path(), &second).unwrap();
    let (_, review) = plugins.prepare_import(&second).unwrap();
    assert_eq!(review.unwrap().changed_files, additions.len());
}

#[test]
fn bundles_cannot_take_over_linked_folders_or_normalized_name_collisions() {
    let device = tempfile::tempdir().unwrap();
    let workspace = approval_workspace(device.path());
    let extensions = device.path().join("extensions");
    let plugins = ExtensionRegistry::new(extensions.clone()).plugins();
    let entry = r#""local":{"type":"stdio","command":"node"}"#;
    let linked = folder("acme.linked", entry);
    let (prepared, review) = plugins.prepare_import(linked.path()).unwrap();
    assert!(!prepared.is_bundle());
    assert!(review.is_none());
    let approved = plugins.add(prepared, &workspace).unwrap();
    let download = device.path().join("linked.zip");
    super::bundle::pack(linked.path(), &download).unwrap();
    assert!(plugins.prepare_import(&download).is_err());
    assert!(plugins.approval_lease(&approved).unwrap().is_some());

    let original = folder("acme.docs", entry);
    let first = device.path().join("docs.zip");
    super::bundle::pack(original.path(), &first).unwrap();
    let (prepared, _) = plugins.prepare_import(&first).unwrap();
    let (late, _) = plugins.prepare_import(&first).unwrap();
    plugins.add(prepared, &workspace).unwrap();
    assert!(plugins.add(late, &workspace).is_err());
    let alias = folder("acme-docs", entry);
    let collision = device.path().join("alias.zip");
    super::bundle::pack(alias.path(), &collision).unwrap();
    assert!(plugins.prepare_import(&collision).is_err());

    let source = folder("acme.source", entry);
    let reserved = device.path().join("reserved.zip");
    super::bundle::pack(source.path(), &reserved).unwrap();
    fs::write(extensions.join("acme-source.json"), "{}").unwrap();
    assert!(plugins.prepare_import(&reserved).is_err());
}

#[test]
fn approvals_that_predate_a_reserved_name_stay_visible_and_removable_but_cannot_run() {
    use crate::connector_setup::{ConnectorId, PluginConnectorId};
    use sha2::{Digest, Sha256};
    use zip::{ZipWriter, write::SimpleFileOptions};

    let servers = r#""local":{"type":"stdio","command":"node",
        "extensions":{"dev.ticketd":{"tickets":{"place":"Board"}}}},
        "remote":{"type":"streamable-http","url":"https://plugin.example/mcp"}"#;
    for bundle in [false, true] {
        let device = tempfile::tempdir().unwrap();
        let mut workspace = approval_workspace(device.path());
        let extensions_path = device.path().join("extensions");
        let extensions = ExtensionRegistry::new(extensions_path.clone());
        let registry = extensions.plugins();
        let fixture = folder("linear", servers);
        let download = device.path().join("linear.zip");
        let mut zip = ZipWriter::new(fs::File::create(&download).unwrap());
        for name in ["plugin.json", "mcp.json"] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            std::io::copy(
                &mut fs::File::open(fixture.path().join(name)).unwrap(),
                &mut zip,
            )
            .unwrap();
        }
        zip.finish().unwrap();

        // Recreate the records written before the name was reserved. Older
        // linked approvals can predate the introduction of review snapshots.
        let origin = if bundle {
            download.canonicalize().unwrap()
        } else {
            fixture.path().canonicalize().unwrap()
        };
        let generation = uuid::Uuid::new_v4();
        let package = registry
            .approved
            .registry_dir()
            .unwrap()
            .join(generation.to_string());
        let installed = package.join(super::store::PACKAGE_DIR);
        fs::create_dir_all(&package).unwrap();
        fs::File::create(package.join(super::store::PLUGIN_COPY_MARKER)).unwrap();
        super::paths::copy_plugin(fixture.path(), &installed, &mut Vec::new()).unwrap();
        let revision = super::store::folder_digest(&installed).unwrap();
        let mut record = serde_json::json!({
            "package": generation,
            "origin": origin,
            "bundle": bundle,
            "development": !bundle,
            "revision": revision,
            "warnings": [],
        });
        if bundle {
            let original_name = folder("custom-linear", servers);
            let mut approved_folder = read(original_name.path(), &extensions).unwrap();
            approved_folder.name = "linear".into();
            approved_folder.display_name = "Custom Linear".into();
            approved_folder.servers[0].tickets.as_mut().unwrap().id = "linear".into();
            let snapshot = serde_json::to_vec(&approved_folder).unwrap();
            fs::write(package.join("review.json"), &snapshot).unwrap();
            let review: [u8; 32] = Sha256::digest(&snapshot).into();
            record["review"] = serde_json::to_value(review).unwrap();
            let files = super::approved_files::write(&package, &installed, None).unwrap();
            record["files"] = serde_json::to_value(files).unwrap();
        }
        registry
            .approved
            .stage_record("linear", &serde_json::to_vec(&record).unwrap())
            .unwrap()
            .commit()
            .unwrap();
        drop(registry);

        let extensions = ExtensionRegistry::new(extensions_path);
        let reopened = extensions.plugins();
        let listed = reopened.look().unwrap();
        assert_eq!(listed.len(), 1, "bundle: {bundle}");
        let plugin = &listed[0];
        assert_eq!(plugin.folder.name, "linear");
        assert_eq!(plugin.origin, origin);
        assert_eq!(plugin.bundle, bundle);
        assert!(plugin.name_reserved);
        assert!(plugin.changes_pending);
        assert!(!plugin.removal_pending);
        assert!(plugin.folder.servers[0].tickets.is_some());
        assert!(
            extensions
                .engine()
                .unwrap()
                .plugin_source_revision("linear")
                .is_none()
        );
        let remote = &plugin.folder.servers[1];
        assert_eq!(remote.name, "remote");
        assert!(remote.remote().is_none());
        assert_ne!(
            ConnectorId::from_plugin(&plugin.folder, &remote.name).unwrap(),
            ConnectorId::from(PluginConnectorId::Linear)
        );
        assert!(reopened.approval_lease(plugin).unwrap().is_none());
        assert!(!reopened.program_approval_current("linear", &revision, generation));
        assert!(!reopened.watch_program("linear", &revision, generation, !bundle, false));
        assert!(matches!(
            reopened.program_entry("linear", "local", &revision),
            Err(super::StartError::NotApproved)
        ));
        assert!(matches!(
            reopened.cached_program_tools("linear", "local", &revision),
            Err(super::StartError::NotApproved)
        ));
        assert!(
            reopened
                .for_check(&super::CheckTarget::Name("linear".into()))
                .is_err()
        );
        assert!(reopened.prepare(fixture.path()).is_err());
        assert!(reopened.prepare_import(&download).is_err());
        assert!(reopened.prepare_update("linear").is_err());
        assert!(reopened.develop("linear", true).is_err());

        let saved_sources = if bundle {
            Vec::new()
        } else {
            // An older approval without a saved review still provides its name
            // for removal after its MCP declaration stops being readable.
            fs::remove_file(installed.join("mcp.json")).unwrap();
            let listed = reopened.list().unwrap();
            assert_eq!(listed[0].folder.name, "linear");
            assert!(listed[0].folder.servers.is_empty());
            [
                ("owned-source", Some("linear")),
                ("foreign-source", Some("other-plugin")),
                ("builtin-source", None),
            ]
            .into_iter()
            .map(|(id, owner)| {
                (
                    id,
                    seed_linear_source_with_ticket(&mut workspace, id, owner),
                )
            })
            .collect()
        };
        let removal = workspace
            .preview_plugin_removal(&reopened, "linear")
            .unwrap();
        assert_eq!(removal.approval, plugin.approval_id());
        assert_eq!(removal.tickets, if bundle { 0 } else { 1 });
        workspace.remove_plugin(&reopened, &removal).unwrap();
        for (id, key) in saved_sources {
            if id == "owned-source" {
                assert!(workspace.saved_source(id).unwrap().is_none());
                assert!(matches!(
                    workspace.keys.read(key),
                    Err(crate::keys::KeychainError::Missing)
                ));
            } else {
                assert!(workspace.saved_source(id).unwrap().is_some());
                assert_eq!(workspace.keys.read(key).unwrap(), "fixture key");
            }
        }
        assert_eq!(
            workspace.list_tickets().unwrap().len(),
            if bundle { 0 } else { 3 }
        );
        assert!(reopened.list().unwrap().is_empty());
        assert!(!installed.exists());
        assert!(origin.exists());
    }
}

fn seed_linear_source_with_ticket(
    workspace: &mut crate::Workspace,
    id: &str,
    owner: Option<&str>,
) -> uuid::Uuid {
    use crate::keys::{Key, Keys};
    use rusqlite::params;

    let ticket = workspace.create_ticket(id).unwrap();
    let db = &workspace.connection;
    let mut derived = serde_json::to_value(crate::source::DerivedConfiguration::default()).unwrap();
    if let Some(owner) = owner {
        derived["ticketd_plugin_owner"] = owner.into();
    }
    workspace
        .keys
        .save(
            db,
            id,
            [("API_KEY".into(), Key::new("fixture key".into()))].into(),
            |_, error| crate::Error::Chat(format!("could not save fixture key: {error:?}")),
            |db| {
                db.execute(
                "INSERT INTO source_connections (id, name, provider, site, configuration, account,
                    account_key, contract_version, saved_at, revision, derived_configuration)
                 VALUES (?1, ?1, 'linear', 'fixture-site', '{}', ?1, ?1, 2, 'saved', ?1, ?2)",
                params![id, derived.to_string()],
            )?;
                db.execute(
                    "INSERT INTO external_identities
                    (ticket_id, provider, external_id, locator, display, url, origin)
                 VALUES (?1, 'linear', ?2, ?2, ?2, '', 'imported')",
                    params![ticket.id, id],
                )?;
                db.execute(
                    "INSERT INTO external_ownership (ticket_id, authority) VALUES (?1, 'external')",
                    [&ticket.id],
                )?;
                db.execute(
                "INSERT INTO source_connection_tickets (ticket_id, connection_id) VALUES (?1, ?2)",
                params![ticket.id, id],
            )?;
                Ok(())
            },
        )
        .unwrap();
    Keys::source_references(db, id).unwrap()["API_KEY"]
}

#[test]
fn editing_an_installed_bundle_pauses_its_program_until_a_new_review() {
    let device = tempfile::tempdir().unwrap();
    let workspace = approval_workspace(device.path());
    let plugins = ExtensionRegistry::new(device.path().join("extensions")).plugins();
    let source = folder("acme.docs", r#""local":{"type":"stdio","command":"./run"}"#);
    fs::write(source.path().join("run"), "approved").unwrap();
    let download = device.path().join("docs.zip");
    super::bundle::pack(source.path(), &download).unwrap();
    let (prepared, _) = plugins.prepare_import(&download).unwrap();
    let approved = plugins.add(prepared, &workspace).unwrap();
    let tools = || plugins.cached_program_tools("acme.docs", "local", &approved.revision);
    assert!(tools().is_ok());
    fs::write(approved.installed.join("run"), "tampered").unwrap();
    assert!(matches!(tools(), Err(super::StartError::NotApproved)));
    assert!(plugins.look().unwrap()[0].changes_pending);

    let (replacement, review) = plugins.prepare_import(&download).unwrap();
    assert_eq!(review.unwrap().changed_files, 1);
    let restored = plugins.add(replacement, &workspace).unwrap();
    assert!(!restored.changes_pending);
    assert_eq!(
        fs::read_to_string(restored.installed.join("run")).unwrap(),
        "approved"
    );
}

#[test]
fn a_plugin_stopped_for_changed_files_says_when_the_change_was_first_seen() {
    let device = tempfile::tempdir().unwrap();
    let workspace = approval_workspace(device.path());
    let plugins = ExtensionRegistry::new(device.path().join("extensions")).plugins();
    let source = folder("acme.docs", r#""local":{"type":"stdio","command":"./run"}"#);
    fs::write(source.path().join("run"), "approved").unwrap();
    let download = device.path().join("docs.zip");
    super::bundle::pack(source.path(), &download).unwrap();
    let (prepared, _) = plugins.prepare_import(&download).unwrap();
    let approved = plugins.add(prepared, &workspace).unwrap();
    assert!(approved.changed_at.is_none());
    assert!(plugins.look().unwrap()[0].changed_at.is_none());

    let before = chrono::Utc::now() - chrono::TimeDelta::seconds(5);
    fs::write(approved.installed.join("run"), "tampered").unwrap();
    let stopped = plugins.look().unwrap().pop().unwrap();
    assert!(stopped.changes_pending);
    let seen = stopped.changed_at.unwrap();
    let seen_at = chrono::DateTime::parse_from_rfc3339(&seen).unwrap();
    assert!(seen_at >= before && seen_at <= chrono::Utc::now() + chrono::TimeDelta::seconds(5));

    // Looking again, or putting the files back, does not move the first sighting.
    fs::write(approved.installed.join("run"), "approved").unwrap();
    let restored = plugins.look().unwrap().pop().unwrap();
    assert!(restored.changes_pending);
    assert_eq!(restored.changed_at.as_deref(), Some(seen.as_str()));

    fs::write(approved.installed.join("run"), "tampered again").unwrap();
    let (replacement, _) = plugins.prepare_import(&download).unwrap();
    let reviewed = plugins.add(replacement, &workspace).unwrap();
    assert!(!reviewed.changes_pending);
    assert!(reviewed.changed_at.is_none());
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

    let approved = plugins
        .add(prepared, &approval_workspace(device.path()))
        .unwrap();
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

#[test]
fn choosing_an_added_folder_again_is_told_apart_from_a_folder_that_cannot_be_read() {
    const SERVER: &str = r#""docs":{"type":"streamable-http","url":"https://docs.example/mcp"}"#;
    let origin = folder("acme.again", SERVER);
    let storage = tempfile::tempdir().unwrap();
    let plugins = ExtensionRegistry::new(storage.path().join("extensions")).plugins();
    let added = plugins
        .add(
            plugins.prepare(origin.path()).unwrap(),
            &approval_workspace(storage.path()),
        )
        .unwrap();
    let choose = |folder: &Path| plugins.prepare_import(folder).map(drop).unwrap_err();

    assert!(matches!(
        choose(origin.path()),
        FolderError::AlreadyAdded(name) if name == added.folder.display_name
    ));
    let other = folder("acme.again", SERVER);
    assert!(matches!(choose(other.path()), FolderError::NameTaken(name) if name == "acme.again"));
    let manifest = origin.path().join("plugin.json");
    let valid = fs::read(&manifest).unwrap();
    fs::write(&manifest, "{").unwrap();
    assert!(matches!(choose(origin.path()), FolderError::Refused(_)));
    fs::write(&manifest, valid).unwrap();

    let installed = plugins.list().unwrap();
    assert_eq!(installed.len(), 1);
    assert_eq!(installed[0].approval_id(), added.approval_id());
}

#[test]
fn folder_edits_pause_everything_until_the_reviewed_copy_is_approved() {
    let origin = folder(
        "acme.changes",
        r#""docs":{"type":"streamable-http",
        "url":"https://docs.example/mcp","extensions":{"dev.ticketd":{"tools":{"get":{"kind":"read"}}}}}"#,
    );
    let storage = tempfile::tempdir().unwrap();
    let plugins = ExtensionRegistry::new(storage.path().join("extensions")).plugins();
    let approved = plugins
        .add(
            plugins.prepare(origin.path()).unwrap(),
            &approval_workspace(storage.path()),
        )
        .unwrap();
    fs::create_dir(origin.path().join("__pycache__")).unwrap();
    fs::write(origin.path().join("__pycache__/generated.pyc"), "cache").unwrap();
    fs::write(approved.installed.join("generated"), "cache").unwrap();
    assert!(plugins.with_current(&approved, || ()).unwrap().is_some());

    let file = origin.path().join("mcp.json");
    let original = fs::read_to_string(&file).unwrap();
    let changed = original.replace("docs.example", "other.example").replace(
        r#""get":{"kind":"read"}"#,
        r#""get":{"kind":"read"},"search":{"kind":"read"}"#,
    );
    fs::write(&file, &changed).unwrap();
    assert!(plugins.with_current(&approved, || ()).unwrap().is_none());
    fs::write(&file, &original).unwrap();
    assert!(plugins.look().unwrap()[0].changes_pending);
    fs::write(&file, &changed).unwrap();
    let (staged, review) = plugins.prepare_update("acme.changes").unwrap();
    let review = serde_json::to_value(review).unwrap();
    assert_eq!(review["changed_files"], 1);
    assert_eq!(
        review["servers"][0]["new_tools"],
        serde_json::json!(["search"])
    );
    assert_eq!(
        review["servers"][0]["added_hosts"],
        serde_json::json!(["other.example"])
    );
    assert_eq!(review["servers"][0]["changed_tools"], serde_json::json!([]));
    drop(staged);
    assert!(plugins.look().unwrap()[0].changes_pending);

    let (staged, _) = plugins.prepare_update("acme.changes").unwrap();
    let updated = plugins
        .add(staged, &approval_workspace(storage.path()))
        .unwrap();
    assert!(plugins.with_current(&approved, || ()).unwrap().is_none());
    assert!(plugins.with_current(&updated, || ()).unwrap().is_some());

    // A broken installed manifest must remain visible with its approved name.
    fs::write(updated.installed.join("mcp.json"), "{}").unwrap();
    let stopped = plugins.look().unwrap().pop().unwrap();
    assert!(stopped.changes_pending);
    assert_eq!(stopped.folder.servers[0].hosts, ["other.example"]);
    assert!(plugins.with_current(&updated, || ()).unwrap().is_none());
}

#[test]
fn development_uses_the_original_folder_and_turning_it_off_requires_changed_files_to_be_reviewed() {
    let origin = folder(
        "acme.develop",
        r#""local":{"type":"stdio","command":"node"}"#,
    );
    let storage = tempfile::tempdir().unwrap();
    let plugins = ExtensionRegistry::new(storage.path().join("extensions")).plugins();
    let approved = plugins
        .add(
            plugins.prepare(origin.path()).unwrap(),
            &approval_workspace(storage.path()),
        )
        .unwrap();
    let development = plugins.develop("acme.develop", true).unwrap();
    assert!(development.development);
    assert_eq!(development.installed, origin.path().canonicalize().unwrap());
    fs::write(origin.path().join("new-source.js"), "code").unwrap();
    assert!(plugins.with_current(&approved, || ()).unwrap().is_some());
    let stopped = plugins.develop("acme.develop", false).unwrap();
    assert!(stopped.changes_pending);
    assert!(!stopped.development);
}

#[test]
fn a_program_preview_recognizes_launcher_options_before_the_subcommand() {
    let storage = tempfile::tempdir().unwrap();
    let plugins = ExtensionRegistry::new(storage.path().join("extensions")).plugins();
    for (command, args, expected) in [
        ("npm", vec!["--yes", "exec", "server"], true),
        ("npm", vec!["x", "--yes", "--", "server"], true),
        ("npm", vec!["run", "x"], false),
        ("pnpm", vec!["--silent", "dlx", "server"], true),
        (
            "npm",
            vec!["--loglevel", "warn", "exec", "--yes", "server"],
            true,
        ),
        ("pnpm", vec!["--dir", "./client", "dlx", "server"], true),
        ("npm", vec!["run", "exec"], false),
        ("npm", vec!["--silent", "run", "exec"], false),
        ("npx", vec!["server"], true),
    ] {
        let server = serde_json::json!({"type":"stdio","command":command,"args":args});
        let origin = folder("acme.launch", &format!(r#""local":{server}"#));
        let prepared = plugins.prepare(origin.path()).unwrap();
        let preview = prepared.folder().servers[0].program.as_ref().unwrap();
        assert_eq!(preview.downloads_code, expected, "{server}");
    }
}

#[test]
fn a_program_preview_shows_the_managed_and_development_working_folders() {
    let origin = folder(
        "acme.launch",
        r#""local":{"type":"stdio","command":"./serve","args":["file name","${PLUGIN_ROOT}/serve"],"cwd":"./a"}"#,
    );
    fs::write(origin.path().join("serve"), "").unwrap();
    fs::create_dir(origin.path().join("a")).unwrap();
    fs::create_dir(origin.path().join("b")).unwrap();
    let storage = tempfile::tempdir().unwrap();
    let workspace = approval_workspace(storage.path());
    let plugins = ExtensionRegistry::new(storage.path().join("extensions")).plugins();

    let prepared = plugins.prepare(origin.path()).unwrap();
    let preview = prepared.folder().servers[0].program.as_ref().unwrap();
    assert_eq!(preview.command, "./serve");
    assert_eq!(preview.cwd.as_deref(), Some("./a"));

    let installed = plugins.add(prepared, &workspace).unwrap();
    let listed = plugins.list().unwrap().pop().unwrap();
    for plugin in [&installed, &listed] {
        let preview = plugin.folder.servers[0].program.as_ref().unwrap();
        assert_eq!(
            Path::new(&preview.command),
            installed.installed.join("serve")
        );
        assert_eq!(
            preview.cwd.as_deref().map(Path::new),
            Some(installed.installed.join("a").as_path())
        );
        assert_eq!(&preview.args[0], "file name");
    }
    let manifest = origin.path().join("mcp.json");
    let changed = fs::read_to_string(&manifest).unwrap().replace("./a", "./b");
    fs::write(&manifest, changed).unwrap();
    assert!(plugins.look().unwrap()[0].changes_pending);
    let (prepared, review) = plugins.prepare_update("acme.launch").unwrap();
    let change = review.servers[0].command.as_ref().unwrap();
    let before = change.before.as_ref().unwrap();
    let after = change.after.as_ref().unwrap();
    assert_eq!(before.command, after.command);
    assert_eq!(before.cwd.as_deref(), Some("./a"));
    assert_eq!(after.cwd.as_deref(), Some("./b"));
    let updated = plugins.add(prepared, &workspace).unwrap();
    assert_eq!(
        updated.folder.servers[0]
            .program
            .as_ref()
            .unwrap()
            .cwd
            .as_deref()
            .map(Path::new),
        Some(updated.installed.join("b").as_path())
    );

    let development = plugins.develop("acme.launch", true).unwrap();
    let preview = development.folder.servers[0].program.as_ref().unwrap();
    let origin = origin.path().canonicalize().unwrap();
    assert_eq!(Path::new(&preview.command), origin.join("serve"));
    assert_eq!(
        preview.cwd.as_deref().map(Path::new),
        Some(origin.join("b").as_path())
    );
}

#[cfg(unix)]
mod programs {
    use std::{
        collections::BTreeMap,
        fs,
        os::unix::fs::PermissionsExt,
        path::PathBuf,
        time::{Duration, Instant},
    };

    use serde_json::Map;

    use super::{ExtensionRegistry, approval_workspace, folder};
    use crate::plugins::{
        Answer, ApprovedPlugin, Fault, Given, PluginRegistry, Purpose, StartError,
    };

    const FIXTURE: &str = r#"#!/bin/sh
printf '%s\n' "$$" >> "$PLUGIN_DATA/starts"
while IFS= read -r request; do
    id=$(printf '%s\n' "$request" | /usr/bin/sed -E 's/.*"id":([0-9]+).*/\1/')
    method=$(printf '%s\n' "$request" | /usr/bin/sed -E 's/.*"method":"([^"]+)".*/\1/')
    printf '%s\n' "$method" >> "$PLUGIN_DATA/methods"
    case "$method" in
        initialize)
            case "$MODE" in
                modern) printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32601,"message":"Use discovery"}}\n' "$id";;
                auth) printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32000,"message":"Sign in required"}}\n' "$id";;
                *) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2024-11-05","capabilities":{"tools":{"listChanged":true}},"serverInfo":{"name":"fixture","version":"1"}}}\n' "$id";;
            esac;;
        server/discover)
            printf '{"jsonrpc":"2.0","id":%s,"result":{"resultType":"complete","supportedVersions":["2026-07-28"],"capabilities":{"tools":{}},"ttlMs":0,"cacheScope":"private"}}\n' "$id";;
        tools/list)
            if [ "$MODE" = "crash-inventory" ]; then exit 1; fi
            case "$request" in
                *'"cursor":"next"'*)
                    if [ "$MODE" = "stall-inventory" ]; then
                        : > "$PLUGIN_DATA/inventory-stalled"
                        continue
                    fi
                    printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"second","inputSchema":{"type":"object"}}]}}\n' "$id";;
                *)
                    printf '{"jsonrpc":"2.0","id":%s,"result":{"nextCursor":"next","tools":[{"name":"first","inputSchema":{"type":"object"}}]}}\n' "$id";;
            esac;;
        tools/call)
            case "$MODE" in
                crash) exit 1;;
                crash-loud)
                    printf 'starting up\n' >&2
                    printf 'Cannot open %s\n' "$TEST_KEY" >&2
                    exit 1;;
                hang) continue;;
                hold)
                    while [ ! -f "$PLUGIN_DATA/release-call" ]; do /bin/sleep 0.02; done
                    printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[],"isError":false}}\n' "$id";;
                partial)
                    printf '{"jsonrpc":"2.0","id":%s,"result":{"structuredContent":{"key":"%s","partial":true},"isError":false}}\n' "$id" "$TEST_KEY";;

                *)
                    printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"safe"}],"structuredContent":{"key":"%s"},"isError":false}}\n' "$id" "$TEST_KEY";;
            esac;;
    esac
done
if [ "$MODE" = "resistant" ]; then
    trap '' TERM
    while :; do /bin/sleep 1; done
fi
"#;

    struct Fixture {
        _origin: tempfile::TempDir,
        _registry_root: tempfile::TempDir,
        registry: PluginRegistry,
        approved: ApprovedPlugin,
        data: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let origin = folder(
                "local.program",
                r#""server":{"type":"stdio","command":"./server","extensions":{"dev.ticketd":{"signIn":{"MODE":{"title":"Mode"},"TEST_KEY":{"title":"Key","secret":true}}}}}"#,
            );
            let file = origin.path().join("server");
            fs::write(&file, FIXTURE).unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
            fs::create_dir(origin.path().join("lib")).unwrap();
            fs::write(origin.path().join("lib/version"), "original").unwrap();
            let root = tempfile::tempdir().unwrap();
            let registry = ExtensionRegistry::new(root.path().join("extensions")).plugins();
            let approved = registry
                .add(
                    registry.prepare(origin.path()).unwrap(),
                    &approval_workspace(root.path()),
                )
                .unwrap();
            let data = approved
                .installed
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .join("plugin-data/local-program");
            assert!(!data.exists(), "approval does not start the program");
            Self {
                _origin: origin,
                _registry_root: root,
                registry,
                approved,
                data,
            }
        }

        async fn start(
            &self,
            purpose: Purpose,
            mode: &str,
            key: &str,
        ) -> Result<crate::plugins::Program, StartError> {
            let settings = BTreeMap::from([("MODE".into(), mode.into())]);
            let secrets = BTreeMap::from([("TEST_KEY".into(), key.into())]);
            self.registry
                .program(
                    "local.program",
                    "server",
                    &self.approved.revision,
                    purpose,
                    Given {
                        settings: &settings,
                        secrets: &secrets,
                    },
                )
                .await
        }

        fn save_sign_in(
            &self,
            workspace: &mut crate::Workspace,
            mode: &str,
        ) -> crate::connector_setup::ProgramConnectorSignIn {
            let server = &self.approved.folder.servers[0];
            let pending = workspace
                .begin_program_connector_sign_in(
                    self.approved.clone(),
                    server,
                    BTreeMap::from([
                        ("MODE".into(), mode.into()),
                        ("TEST_KEY".into(), "fixture-key".into()),
                    ]),
                )
                .unwrap();
            workspace
                .complete_program_connector_sign_in(pending, &self.registry, Vec::new(), None)
                .unwrap();
            workspace
                .program_connector_sign_in(&self.approved, server)
                .unwrap()
        }

        fn observed(&self, file: &str) -> Vec<String> {
            fs::read_to_string(self.data.join(file))
                .unwrap()
                .lines()
                .map(str::to_owned)
                .collect()
        }
    }

    #[tokio::test]
    async fn removal_stops_resistant_programs_before_deleting_data() {
        let fixture = Fixture::new();
        fixture
            .start(Purpose::Tools, "resistant", "fixture")
            .await
            .unwrap();
        fixture
            .start(Purpose::Tickets, "resistant", "fixture")
            .await
            .unwrap();
        let pids = fixture.observed("starts");
        assert_eq!(pids.len(), 2);
        let workspace_path = fixture._registry_root.path().join("removal.sqlite3");
        let registry = fixture.registry.clone();
        tokio::task::spawn_blocking(move || {
            let workspace =
                crate::Workspace::open_with_keys(&workspace_path, crate::keys::Keys::memory())
                    .unwrap();
            let preview = workspace
                .preview_plugin_removal(&registry, "local.program")
                .unwrap();
            workspace.remove_plugin(&registry, &preview).unwrap();
        })
        .await
        .unwrap();
        for pid in pids {
            let status = std::process::Command::new("/bin/kill")
                .args(["-0", &pid])
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(
                !status.success(),
                "removed plugin process {pid} is still running"
            );
        }
        assert!(!fixture.data.exists());
        assert!(fixture.approved.origin.join("server").is_file());
    }

    #[test]
    fn removal_can_resume_after_plugin_data_could_not_be_deleted() {
        let fixture = Fixture::new();
        let store = &fixture.registry.approved;
        let id = "local-program";
        let mut record: serde_json::Value =
            serde_json::from_slice(&store.read_record(id).unwrap()).unwrap();
        record["warnings"] = serde_json::json!([""]);
        let size = serde_json::to_vec(&record).unwrap().len();
        let limit = super::super::store::RECORD_LIMIT as usize;
        record["warnings"] = serde_json::json!(["x".repeat(limit - size)]);
        let bytes = serde_json::to_vec(&record).unwrap();
        assert_eq!(bytes.len(), limit);
        store.stage_record(id, &bytes).unwrap().commit().unwrap();
        let mut oversized = bytes.clone();
        oversized.push(b' ');
        assert!(store.stage_record(id, &oversized).is_err());
        assert_eq!(store.read_record(id).unwrap(), bytes);

        let workspace_path = fixture._registry_root.path().join("removal.sqlite3");
        let workspace =
            crate::Workspace::open_with_keys(&workspace_path, crate::keys::Keys::memory()).unwrap();
        fs::create_dir_all(fixture.data.parent().unwrap()).unwrap();
        fs::write(&fixture.data, "this is not a directory").unwrap();

        let preview = workspace
            .preview_plugin_removal(&fixture.registry, "local.program")
            .unwrap();
        assert!(
            workspace
                .remove_plugin(&fixture.registry, &preview)
                .is_err()
        );
        let reopened =
            ExtensionRegistry::new(fixture._registry_root.path().join("extensions")).plugins();
        assert!(reopened.list().unwrap()[0].removal_pending);
        assert_eq!(
            fixture
                .registry
                .with_current(&fixture.approved, || ())
                .unwrap(),
            None
        );
        assert!(fixture.registry.prepare(&fixture.approved.origin).is_err());

        fs::remove_file(&fixture.data).unwrap();
        workspace.remove_plugin(&reopened, &preview).unwrap();
        assert!(reopened.list().unwrap().is_empty());
    }

    #[tokio::test]
    async fn an_approval_writer_does_not_end_an_in_flight_call() {
        let fixture = Fixture::new();
        let program = fixture.start(Purpose::Tools, "hold", "").await.unwrap();
        let call = tokio::spawn(async move {
            program
                .call("first", Map::new(), Duration::from_secs(12))
                .await
        });
        wait_for_method(&fixture, "tools/call").await;

        // Hold the cross-process publication lock past its reader timeout.
        let writer = fixture.registry.approved.lock_approvals(true).unwrap();
        tokio::time::sleep(Duration::from_secs(6)).await;
        fs::write(fixture.data.join("release-call"), "").unwrap();
        let result = call.await.unwrap();
        drop(writer);
        fixture.registry.end_all().await;

        assert!(matches!(result, Ok(Answer::Result(_))));
        assert_eq!(fixture.observed("starts").len(), 1);
    }

    #[test]
    fn removing_after_reopen_reclaims_a_replacement_kept_for_a_running_program() {
        let fixture = Fixture::new();
        let workspace = approval_workspace(fixture._registry_root.path());
        let old_package = fixture.approved.installed.parent().unwrap();
        let lease = fixture
            .registry
            .approved
            .lock_programs("local-program", false)
            .unwrap();
        let (update, _) = fixture.registry.prepare_update("local.program").unwrap();
        let current = fixture.registry.add(update, &workspace).unwrap();
        assert!(
            old_package.exists(),
            "the old process still leases its copy"
        );
        drop(lease);

        let reopened =
            ExtensionRegistry::new(fixture._registry_root.path().join("extensions")).plugins();
        let preview = workspace
            .preview_plugin_removal(&reopened, "local.program")
            .unwrap();
        workspace.remove_plugin(&reopened, &preview).unwrap();
        assert!(!current.installed.exists());
        assert!(
            !old_package.exists(),
            "removal should finish retired-package cleanup"
        );
        assert!(fixture.approved.origin.exists());
    }

    #[tokio::test]
    async fn one_approved_process_lists_all_pages_and_withholds_echoed_keys() {
        let fixture = Fixture::new();
        let (first, second) = tokio::join!(
            fixture.start(Purpose::Tools, "", "planted-key-384"),
            fixture.start(Purpose::Tools, "", "planted-key-384"),
        );
        let first = first.unwrap();
        let second = second.unwrap();
        assert_eq!(fixture.observed("starts").len(), 1);
        assert_eq!(
            first
                .tools()
                .iter()
                .map(|tool| tool.name.as_ref())
                .collect::<Vec<_>>(),
            ["first", "second"]
        );
        assert_eq!(
            fixture
                .registry
                .cached_program_tools("local.program", "server", &fixture.approved.revision)
                .unwrap()
                .len(),
            2
        );
        assert!(matches!(
            second
                .call("second", Map::new(), Duration::from_secs(2))
                .await
                .unwrap(),
            Answer::Withheld {
                succeeded: true,
                ..
            }
        ));
        assert!(
            !fixture
                .observed("methods")
                .join("\n")
                .contains("planted-key-384")
        );
        fixture.registry.end_all().await;
    }

    #[tokio::test]
    async fn warm_program_refuses_nested_edits_before_sending_another_request() {
        for edit_origin in [true, false] {
            let fixture = Fixture::new();
            let start = || {
                fixture.registry.program_at_approval(
                    &fixture.approved,
                    "server",
                    Purpose::Tools,
                    Given::default(),
                )
            };
            start().await.unwrap();
            let program = start().await.unwrap();
            program
                .call("first", Map::new(), Duration::from_secs(2))
                .await
                .unwrap();
            assert_eq!(fixture.observed("starts").len(), 1);
            let verified = fixture.registry.file_verifications();
            for _ in 0..4 {
                let reused = start().await.unwrap();
                reused
                    .call("first", Map::new(), Duration::from_secs(2))
                    .await
                    .unwrap();
            }
            assert_eq!(
                fixture.registry.file_verifications(),
                verified,
                "warm calls should keep using the verified index",
            );

            let folder = if edit_origin {
                &fixture.approved.origin
            } else {
                &fixture.approved.installed
            };
            fs::write(folder.join("lib/version"), "changed").unwrap();
            assert!(matches!(
                program
                    .call("first", Map::new(), Duration::from_secs(2))
                    .await,
                Err(Fault::NotSent(_))
            ));
            assert!(matches!(start().await, Err(StartError::NotApproved)));
            assert_eq!(
                fixture
                    .observed("methods")
                    .iter()
                    .filter(|method| *method == "tools/call")
                    .count(),
                5
            );
            fixture.registry.end_all().await;
        }
    }

    #[tokio::test]
    async fn a_withheld_program_reply_can_still_report_an_unconfirmed_change() {
        let fixture = Fixture::new();
        let program = fixture
            .start(Purpose::Tools, "partial", "planted-key-384")
            .await
            .unwrap();
        assert!(matches!(
            program
                .call("second", Map::new(), Duration::from_secs(2))
                .await
                .unwrap(),
            Answer::Withheld {
                succeeded: false,
                ..
            }
        ));
        fixture.registry.end_all().await;
    }

    #[tokio::test]
    async fn protocol_refusal_uses_fresh_discovery_and_remembers_it_but_sign_in_refusal_does_not() {
        let denied = Fixture::new();
        assert!(matches!(
            denied.start(Purpose::Tools, "auth", "").await,
            Err(StartError::NotStarted(_))
        ));
        assert_eq!(denied.observed("starts").len(), 1);

        let fixture = Fixture::new();
        fixture.start(Purpose::Tools, "modern", "").await.unwrap();
        fixture
            .registry
            .end("local.program", "server", Purpose::Tools)
            .await;
        fixture.start(Purpose::Tools, "modern", "").await.unwrap();
        fixture.registry.end_all().await;
        let methods = fixture.observed("methods");
        assert_eq!(
            methods
                .iter()
                .filter(|method| *method == "initialize")
                .count(),
            1
        );
        assert_eq!(
            methods
                .iter()
                .filter(|method| *method == "server/discover")
                .count(),
            2
        );
        assert_eq!(fixture.observed("starts").len(), 3);
    }

    #[tokio::test]
    async fn a_denied_transport_check_writes_nothing_and_an_abandoned_call_notifies_the_program() {
        let fixture = Fixture::new();
        let program = fixture.start(Purpose::Tools, "hang", "").await.unwrap();
        let refused = program
            .call_checked(
                "first",
                Map::new(),
                Instant::now() + Duration::from_secs(2),
                |tool| {
                    assert_eq!(tool.name, "first");
                    Err("The standing permission was revoked.".into())
                },
            )
            .await;
        assert!(matches!(refused, Err(Fault::NotSent(_))));
        assert!(
            !fixture
                .observed("methods")
                .iter()
                .any(|method| method == "tools/call")
        );

        let task = tokio::spawn(async move {
            program
                .call("first", Map::new(), Duration::from_secs(10))
                .await
        });
        wait_for_method(&fixture, "tools/call").await;
        task.abort();
        wait_for_method(&fixture, "notifications/cancelled").await;
        fixture.registry.end_all().await;
    }

    #[tokio::test]
    async fn five_crashes_quarantine_only_their_purpose_and_try_again_resets_it() {
        let fixture = Fixture::new();
        let source = Purpose::TicketSource("fixture-source".into());
        let tickets = fixture.start(source.clone(), "", "").await.unwrap();
        for _ in 0..5 {
            let tools = fixture.start(Purpose::Tools, "crash", "").await.unwrap();
            assert!(matches!(
                tools
                    .call("first", Map::new(), Duration::from_secs(2))
                    .await,
                Err(Fault::NoAnswer)
            ));
        }
        assert!(matches!(
            fixture.start(Purpose::Tools, "crash", "").await,
            Err(StartError::Crashed)
        ));
        let mut workspace = approval_workspace(fixture._registry_root.path());
        let sign_in = fixture.save_sign_in(&mut workspace, "healthy");
        assert!(matches!(
            fixture
                .registry
                .try_signed_in_program_at_approval(
                    &fixture.approved,
                    "server",
                    Purpose::Tools,
                    &sign_in,
                )
                .await,
            Err(StartError::Crashed)
        ));
        assert_eq!(fixture.observed("starts").len(), 6);
        assert!(matches!(
            tickets
                .call("first", Map::new(), Duration::from_secs(2))
                .await,
            Ok(Answer::Result(_))
        ));
        fixture.registry.end_plugin("local.program").await;
        assert!(
            fixture
                .registry
                .program_stopped("local.program", "server", Purpose::Tools)
        );
        assert!(
            !fixture
                .registry
                .program_stopped("local.program", "server", source)
        );
        fixture
            .registry
            .end("local.program", "server", Purpose::Tools)
            .await;
        let recovered = fixture.start(Purpose::Tools, "", "").await.unwrap();
        assert!(matches!(
            recovered
                .call("first", Map::new(), Duration::from_secs(2))
                .await,
            Ok(Answer::Result(_))
        ));
        fixture.registry.end_all().await;
    }

    #[tokio::test]
    async fn a_paused_program_shows_its_last_line_without_secrets_until_try_again() {
        const KEY: &str = "planted-key-384";
        let fixture = Fixture::new();
        let said = |purpose| {
            fixture
                .registry
                .program_last_message("local.program", "server", purpose)
        };
        for crashes in 1..=5 {
            let program = fixture
                .start(Purpose::Tools, "crash-loud", KEY)
                .await
                .unwrap();
            assert!(matches!(
                program
                    .call("first", Map::new(), Duration::from_secs(2))
                    .await,
                Err(Fault::NoAnswer)
            ));
            if crashes < 5 {
                assert_eq!(said(Purpose::Tools), None, "still running after {crashes}");
            }
        }
        assert!(matches!(
            fixture.start(Purpose::Tools, "crash-loud", KEY).await,
            Err(StartError::Crashed)
        ));
        assert!(
            fixture
                .registry
                .program_stopped("local.program", "server", Purpose::Tools)
        );
        // Its two lines can arrive apart, so the first may show for a moment.
        let last_line = tokio::time::timeout(Duration::from_secs(5), async {
            while said(Purpose::Tools).as_deref() != Some("Cannot open [redacted]") {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        assert!(last_line.is_ok(), "{:?}", said(Purpose::Tools));
        assert_eq!(said(Purpose::Tickets), None);

        fixture
            .registry
            .end("local.program", "server", Purpose::Tools)
            .await;
        assert!(
            !fixture
                .registry
                .program_stopped("local.program", "server", Purpose::Tools)
        );
        assert_eq!(said(Purpose::Tools), None);
        fixture.registry.end_all().await;
    }

    async fn start_declared(entry: &str) -> Result<crate::plugins::Program, StartError> {
        let origin = folder("local.declared", entry);
        let root = tempfile::tempdir().unwrap();
        let registry = ExtensionRegistry::new(root.path().join("extensions")).plugins();
        let approved = registry
            .add(
                registry.prepare(origin.path()).unwrap(),
                &approval_workspace(root.path()),
            )
            .unwrap();
        let none = BTreeMap::new();
        let started = registry
            .program(
                "local.declared",
                "server",
                &approved.revision,
                Purpose::Tools,
                Given {
                    settings: &none,
                    secrets: &none,
                },
            )
            .await;
        registry.end_all().await;
        started
    }

    #[tokio::test]
    async fn a_command_that_is_not_on_this_computer_is_not_found_and_any_other_failure_is_not_started()
     {
        assert!(matches!(
            start_declared(r#""server":{"type":"stdio","command":"ticketd-test-no-such-program"}"#)
                .await,
            Err(StartError::CommandNotFound(_))
        ));
        // The command exists. Its working folder does not.
        assert!(matches!(
            start_declared(
                r#""server":{"type":"stdio","command":"sh","cwd":"${PLUGIN_DATA}/missing"}"#
            )
            .await,
            Err(StartError::NotStarted(_))
        ));
    }

    #[tokio::test]
    async fn saved_tools_and_ticket_diagnostics_pause_and_try_again_clears_both() {
        let fixture = Fixture::new();
        let mut workspace = approval_workspace(fixture._registry_root.path());
        let sign_in = fixture.save_sign_in(&mut workspace, "crash");
        for purpose in [Purpose::Tools, Purpose::Tickets] {
            for _ in 0..5 {
                let trial = fixture
                    .registry
                    .try_signed_in_program_at_approval(
                        &fixture.approved,
                        "server",
                        purpose.clone(),
                        &sign_in,
                    )
                    .await
                    .unwrap();
                assert!(matches!(
                    trial
                        .program()
                        .call("first", Map::new(), Duration::from_secs(2))
                        .await,
                    Err(Fault::NoAnswer)
                ));
                trial.end().await.unwrap();
            }
            assert!(
                fixture
                    .registry
                    .program_stopped("local.program", "server", purpose.clone())
            );
            assert!(matches!(
                fixture
                    .registry
                    .try_signed_in_program_at_approval(
                        &fixture.approved,
                        "server",
                        purpose,
                        &sign_in,
                    )
                    .await,
                Err(StartError::Crashed)
            ));
        }
        assert!(matches!(
            fixture
                .registry
                .signed_in_program_at_approval(&fixture.approved, "server", &sign_in)
                .await,
            Err(StartError::Crashed)
        ));
        assert_eq!(fixture.observed("starts").len(), 10);
        fixture
            .registry
            .end("local.program", "server", Purpose::Tools)
            .await;
        for purpose in [Purpose::Tools, Purpose::Tickets] {
            assert!(
                !fixture
                    .registry
                    .program_stopped("local.program", "server", purpose.clone())
            );
            fixture
                .registry
                .try_signed_in_program_at_approval(&fixture.approved, "server", purpose, &sign_in)
                .await
                .unwrap()
                .end()
                .await
                .unwrap();
        }
        assert_eq!(fixture.observed("starts").len(), 12);
    }

    #[tokio::test]
    async fn unsaved_connect_crashes_do_not_pause_the_connector() {
        let fixture = Fixture::new();
        let server = &fixture.approved.folder.servers[0];
        let mut workspace = approval_workspace(fixture._registry_root.path());
        let unsaved = workspace
            .begin_program_connector_sign_in(
                fixture.approved.clone(),
                server,
                BTreeMap::from([
                    ("MODE".into(), "crash-inventory".into()),
                    ("TEST_KEY".into(), "fixture-key".into()),
                ]),
            )
            .unwrap();
        for _ in 0..6 {
            assert!(matches!(
                fixture
                    .registry
                    .try_pending_connector_program(&unsaved, Purpose::Tools)
                    .await,
                Err(StartError::NotStarted(_))
            ));
        }
        assert!(
            !fixture
                .registry
                .program_stopped("local.program", "server", Purpose::Tools)
        );
        let sign_in = fixture.save_sign_in(&mut workspace, "healthy");
        let program = fixture
            .registry
            .signed_in_program_at_approval(&fixture.approved, "server", &sign_in)
            .await
            .unwrap();
        assert_eq!(program.tools().len(), 2);
        assert_eq!(fixture.observed("starts").len(), 7);
        fixture.registry.end_all().await;
    }

    #[tokio::test]
    async fn stale_sign_in_start_keeps_the_new_sign_ins_process() {
        let fixture = Fixture::new();
        let mut workspace = approval_workspace(fixture._registry_root.path());
        let old = fixture.save_sign_in(&mut workspace, "old");
        let current = fixture.save_sign_in(&mut workspace, "current");
        let program = fixture
            .registry
            .signed_in_program_at_approval(&fixture.approved, "server", &current)
            .await
            .unwrap();
        let pids = fixture.observed("starts");
        assert_eq!(pids.len(), 1);
        assert!(
            fixture
                .registry
                .signed_in_program_at_approval(&fixture.approved, "server", &old)
                .await
                .is_err()
        );
        assert!(
            program
                .call("first", Map::new(), Duration::from_secs(2))
                .await
                .is_ok()
        );
        fixture
            .registry
            .signed_in_program_at_approval(&fixture.approved, "server", &current)
            .await
            .unwrap();
        assert_eq!(fixture.observed("starts"), pids);
        fixture.registry.end_all().await;
    }

    #[tokio::test]
    async fn disconnect_drains_stalled_diagnostics_and_keeps_the_saved_ticket_source() {
        let fixture = Fixture::new();
        let server = &fixture.approved.folder.servers[0];
        let mut workspace = approval_workspace(fixture._registry_root.path());
        let sign_in = fixture.save_sign_in(&mut workspace, "hang");
        let tools = fixture
            .registry
            .try_signed_in_program_at_approval(
                &fixture.approved,
                "server",
                Purpose::Tools,
                &sign_in,
            )
            .await
            .unwrap();
        let tickets = fixture
            .registry
            .try_signed_in_program_at_approval(
                &fixture.approved,
                "server",
                Purpose::Tickets,
                &sign_in,
            )
            .await
            .unwrap();
        let independently_saved = fixture
            .start(Purpose::TicketSource("saved-source".into()), "", "")
            .await
            .unwrap();
        let program = tickets.program().clone();
        let sample = tokio::spawn(async move {
            program
                .call("first", Map::new(), Duration::from_secs(10))
                .await
        });
        wait_for_method(&fixture, "tools/call").await;

        let retired = fixture
            .registry
            .retire_connector_programs("local.program", "server")
            .unwrap();
        let pids = fixture.observed("starts");
        assert_eq!(pids.len(), 3);
        for pid in &pids[..2] {
            assert_process_exit(pid);
        }
        assert!(
            fixture
                .registry
                .signed_in_program_at_approval(&fixture.approved, "server", &sign_in)
                .await
                .is_err()
        );
        let disconnect = workspace
            .begin_folder_disconnect(&fixture.approved, server)
            .unwrap();
        workspace
            .complete_folder_disconnect(disconnect, &fixture.registry)
            .unwrap();
        drop(retired);
        assert!(matches!(sample.await.unwrap(), Err(Fault::NoAnswer)));
        assert!(
            fixture
                .registry
                .try_signed_in_program_at_approval(
                    &fixture.approved,
                    "server",
                    Purpose::Tools,
                    &sign_in
                )
                .await
                .is_err()
        );
        assert_eq!(fixture.observed("starts"), pids);
        assert!(matches!(
            independently_saved
                .call("first", Map::new(), Duration::from_secs(2))
                .await,
            Ok(Answer::Result(_))
        ));
        drop((tools, tickets));
        fixture.registry.end_all().await;
    }

    #[tokio::test]
    #[ignore = "subprocess for replacing_a_plugin_retires_inventory_in_another_host"]
    async fn start_inventory_in_separate_host() {
        let root = std::env::var_os("TICKETD_PLUGIN_INVENTORY_FIXTURE").unwrap();
        let registry = ExtensionRegistry::new(PathBuf::from(root).join("extensions")).plugins();
        let approved = registry.list().unwrap().pop().unwrap();
        let result = registry
            .program_at_approval(
                &approved,
                "server",
                Purpose::Tools,
                Given {
                    settings: &BTreeMap::from([("MODE".into(), "stall-inventory".into())]),
                    secrets: &BTreeMap::new(),
                },
            )
            .await;
        assert!(matches!(result, Err(StartError::NotApproved)));
    }

    #[tokio::test]
    async fn replacing_a_plugin_retires_inventory_in_another_host() {
        let fixture = Fixture::new();
        let mut host = tokio::process::Command::new(std::env::current_exe().unwrap());
        host.args([
            "--exact",
            "--ignored",
            "plugins::tests::programs::start_inventory_in_separate_host",
        ])
        .env(
            "TICKETD_PLUGIN_INVENTORY_FIXTURE",
            fixture._registry_root.path(),
        )
        .kill_on_drop(true);
        let mut host = host.spawn().unwrap();
        let stalled = fixture.data.join("inventory-stalled");
        tokio::time::timeout(Duration::from_secs(5), async {
            while !stalled.is_file() {
                assert!(host.try_wait().unwrap().is_none());
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        fs::write(
            fixture.approved.origin.join("server"),
            FIXTURE.replace("safe", "updated"),
        )
        .unwrap();
        let (staged, _) = fixture.registry.prepare_update("local.program").unwrap();
        fixture
            .registry
            .add(staged, &approval_workspace(fixture._registry_root.path()))
            .unwrap();
        let status = tokio::time::timeout(Duration::from_secs(2), host.wait())
            .await
            .expect("the other host should observe retirement during inventory")
            .unwrap();
        assert!(status.success());
        assert_process_exit(&fixture.observed("starts")[0]);
    }

    fn assert_process_exit(pid: &str) {
        assert!(
            !std::process::Command::new("/bin/kill")
                .args(["-0", pid])
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap()
                .success(),
            "plugin process {pid} is still running"
        );
    }

    #[tokio::test]
    async fn program_caches_are_allowed_but_a_same_size_change_to_an_approved_file_blocks_restart()
    {
        let fixture = Fixture::new();
        fs::write(fixture.approved.installed.join("program-cache"), "cache").unwrap();
        fixture.start(Purpose::Tools, "", "").await.unwrap();
        fixture.registry.end_all().await;
        let file = fixture.approved.installed.join("server");
        fs::write(&file, FIXTURE.replace("safe", "oops")).unwrap();
        assert!(matches!(
            fixture.start(Purpose::Tools, "", "").await,
            Err(StartError::NotApproved)
        ));
    }

    async fn wait_for_method(fixture: &Fixture, method: &str) {
        tokio::time::timeout(Duration::from_secs(3), async {
            while !fs::read_to_string(fixture.data.join("methods"))
                .is_ok_and(|recorded| recorded.lines().any(|actual| actual == method))
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }
}

#[test]
fn folder_check_isolates_damaged_approvals() {
    let root = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(root.path().join("extensions")).plugins();
    let entry = r#""server":{"type":"stdio","command":"node"}"#;
    let damaged = folder("local.damaged", entry);
    let approved = folder("local.approved", entry);
    let offline = folder("local.offline", entry);
    for origin in [&damaged, &approved] {
        registry
            .add(
                registry.prepare(origin.path()).unwrap(),
                &approval_workspace(root.path()),
            )
            .unwrap();
    }
    registry
        .approved
        .stage_record("local-damaged", b"{")
        .unwrap()
        .commit()
        .unwrap();

    assert!(registry.has_approved_folder(approved.path()).unwrap());
    let target = super::CheckTarget::Folder(approved.path().to_owned());
    assert_eq!(
        registry.for_check(&target).unwrap().folder.name,
        "local.approved"
    );
    assert!(!registry.has_approved_folder(offline.path()).unwrap());
    assert!(registry.has_approved_folder(damaged.path()).is_err());
}

#[test]
fn reopening_reclaims_owned_orphans_and_keeps_live_plugin_copies() {
    use super::store::{PLUGIN_COPY_MARKER, PLUGIN_STAGE_PREFIX};

    let origin = folder(
        "local.recovery",
        r#""fixture":{"type":"stdio","command":"node"}"#,
    );
    let device = tempfile::tempdir().unwrap();
    let extension_root = device.path().join("extensions");
    let registry = ExtensionRegistry::new(extension_root.clone()).plugins();
    let active_review = registry.prepare(origin.path()).unwrap();
    let root = registry.approved.registry_dir().unwrap();
    let stage = root.join(format!("{PLUGIN_STAGE_PREFIX}{}", uuid::Uuid::new_v4()));
    let unpublished = root.join(uuid::Uuid::new_v4().to_string());
    let unrelated = root.join(uuid::Uuid::new_v4().to_string());
    for path in [&stage, &unpublished, &unrelated] {
        fs::create_dir(path).unwrap();
    }
    for path in [&stage, &unpublished] {
        fs::File::create(path.join(PLUGIN_COPY_MARKER)).unwrap();
    }

    let reopened = ExtensionRegistry::new(extension_root).plugins();
    assert!(reopened.look().unwrap().is_empty());
    assert!(!stage.exists());
    assert!(!unpublished.exists());
    assert!(unrelated.exists());

    let approved = registry
        .add(active_review, &approval_workspace(device.path()))
        .unwrap();
    assert_eq!(
        reopened.look().unwrap()[0].approval_id(),
        approved.approval_id()
    );
    assert!(approved.installed.exists());
}

#[test]
fn installed_diagnostics_refuse_changed_approved_files() {
    use super::CheckTarget;

    let folder = folder(
        "check.changed",
        r#""fixture":{"type":"stdio","command":"node"}"#,
    );
    let device = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(device.path().join("extensions")).plugins();
    let plugin = registry
        .add(
            registry.prepare(folder.path()).unwrap(),
            &approval_workspace(device.path()),
        )
        .unwrap();
    let target = CheckTarget::Folder(folder.path().to_owned());
    assert!(registry.has_approved_folder(folder.path()).unwrap());
    assert_eq!(
        registry.for_check(&target).unwrap().approval_id(),
        plugin.approval_id()
    );
    fs::write(plugin.installed.join("mcp.json"), "{ changed }").unwrap();
    assert!(registry.has_approved_folder(folder.path()).unwrap());
    assert!(registry.for_check(&target).is_err());
}

const MARK: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><rect width="8" height="8" fill="#336"/></svg>"##;

/// A plugin with a logo, a dark one, a server of its own logo and a ticket source.
fn branded(items: &str) -> tempfile::TempDir {
    let folder = folder(
        "acme.board",
        &format!(
            r#""board":{{"type":"stdio","command":"node","extensions":{{"dev.ticketd":{{
                "logo":"assets/board.svg","logoDark":"assets/board-dark.svg",
                "tickets":{{"place":"Board"{items}}}}}}}}}"#
        ),
    );
    let manifest = folder.path().join("plugin.json");
    let mut plugin: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    plugin["extensions"] = serde_json::json!({"dev.ticketd": {
        "logo": "assets/logo.svg", "logoDark": "assets/logo-dark.svg"}});
    fs::write(manifest, plugin.to_string()).unwrap();
    fs::create_dir(folder.path().join("assets")).unwrap();
    for file in ["logo", "logo-dark", "board", "board-dark"] {
        fs::write(folder.path().join(format!("assets/{file}.svg")), MARK).unwrap();
    }
    folder
}

#[test]
fn reads_a_logo_for_the_plugin_and_its_server_and_the_name_of_its_items() {
    let folder = branded(r#","items":{"one":" card ","many":"cards"}"#);
    let registry = ExtensionRegistry::new(folder.path().join("extensions"));
    let report = read(folder.path(), &registry).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let logo = report.logo.as_ref().unwrap();
    assert_eq!(logo.light, "assets/logo.svg");
    assert_eq!(logo.dark.as_deref(), Some("assets/logo-dark.svg"));
    let server = &report.servers[0];
    assert_eq!(server.logo.as_ref().unwrap().light, "assets/board.svg");
    let items = server.tickets.as_ref().unwrap().items.as_ref().unwrap();
    assert_eq!((items.one.as_str(), items.many.as_str()), ("card", "cards"));
    // What is printed and stored names the files and holds no image.
    let printed = serde_json::to_string(&report).unwrap();
    assert!(printed.contains("assets/logo.svg") && !printed.contains("base64"));
}

#[test]
fn a_bad_logo_or_item_name_costs_only_itself() {
    for (items, reason) in [
        (
            r#","items":{"one":"card"}"#,
            "Give both items.one and items.many as text",
        ),
        (
            r#","items":{"one":"card","many":"car\u0007ds"}"#,
            "Use plain text for items.many",
        ),
        (
            r#","items":{"one":"","many":"cards"}"#,
            "Use plain text for items.one",
        ),
        (
            r#","items":{"one":"card","many":"a name that is much longer than forty characters"}"#,
            "Use at most 40 characters for items.many",
        ),
        (
            r#","items":{"one":"Linear","many":"cards"}"#,
            "Use a name for items.one that no built-in service has",
        ),
        (
            r#","items":{"one":"card","many":"cards","few":"x"}"#,
            "Unknown field \"few\" in items",
        ),
    ] {
        let folder = branded(items);
        fs::write(folder.path().join("assets/logo.svg"), "not an image").unwrap();
        let registry = ExtensionRegistry::new(folder.path().join("extensions"));
        let report = read(folder.path(), &registry).unwrap();
        assert_eq!(report.servers.len(), 1, "{items}");
        let tickets = report.servers[0].tickets.as_ref().unwrap();
        assert_eq!(tickets.place, "Board");
        assert!(tickets.items.is_none(), "{items}");
        assert!(report.logo.is_none());
        assert!(report.servers[0].logo.is_some());
        assert!(
            report.warnings.iter().any(|warning| warning
                .starts_with(r#"Skipped item name for "board". "#)
                && warning.contains(reason)),
            "{items}: {:?}",
            report.warnings
        );
        assert!(
            report
                .warnings
                .contains(&r#"Skipped logo "assets/logo.svg". Use a PNG or SVG image."#.to_owned())
        );
        // The normal logo is gone, so its dark one is not used alone.
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.contains("logo-dark.svg"))
        );
    }
}

#[test]
fn unknown_ticketd_fields_warn_in_the_plugin_but_still_refuse_the_server() {
    let folder = branded("");
    let manifest = folder.path().join("plugin.json");
    let mut plugin: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    plugin["extensions"]["dev.ticketd"]["banner"] = "x".into();
    fs::write(manifest, plugin.to_string()).unwrap();
    let registry = ExtensionRegistry::new(folder.path().join("extensions"));
    let report = read(folder.path(), &registry).unwrap();
    assert!(report.logo.is_some());
    assert!(
        report.warnings.contains(
            &r#"plugin.json ignores the unknown field "banner" in dev.ticketd."#.to_owned()
        )
    );

    let folder = folder_with_server_field(r#""banner":"x""#);
    let registry = ExtensionRegistry::new(folder.path().join("extensions"));
    let error = read(folder.path(), &registry).unwrap_err().to_string();
    assert!(error.contains("banner"), "{error}");
}

fn folder_with_server_field(field: &str) -> tempfile::TempDir {
    folder(
        "acme.board",
        &format!(
            r#""board":{{"type":"stdio","command":"node","extensions":{{"dev.ticketd":{{{field}}}}}}}"#
        ),
    )
}

#[test]
fn a_logo_is_read_from_the_approved_copy_never_the_folder_it_came_from() {
    let device = tempfile::tempdir().unwrap();
    let workspace = approval_workspace(device.path());
    let plugins = ExtensionRegistry::new(device.path().join("extensions")).plugins();
    let folder = branded(r#","items":{"one":"card","many":"cards"}"#);
    let prepared = plugins.prepare(folder.path()).unwrap();
    let staged = prepared.logos();
    assert!(
        staged
            .plugin
            .as_ref()
            .unwrap()
            .light
            .starts_with("data:image/svg+xml;base64,")
    );
    assert!(staged.plugin.as_ref().unwrap().dark.is_some());
    assert!(staged.servers.contains_key("board"));
    let approved = plugins.add(prepared, &workspace).unwrap();
    assert_eq!(approved.logos(), staged);
    assert_eq!(
        approved.logos().connector("board"),
        staged.servers.get("board")
    );

    fs::write(
        folder.path().join("assets/logo.svg"),
        MARK.replace("336", "c33"),
    )
    .unwrap();
    let listed = plugins.list().unwrap();
    assert_eq!(listed[0].logos(), staged);
}

#[test]
fn a_review_reports_a_changed_logo_and_item_name_without_a_new_sign_in() {
    let device = tempfile::tempdir().unwrap();
    let workspace = approval_workspace(device.path());
    let plugins = ExtensionRegistry::new(device.path().join("extensions")).plugins();
    let folder = branded(r#","items":{"one":"job","many":"jobs"}"#);
    let prepared = plugins.prepare(folder.path()).unwrap();
    plugins.add(prepared, &workspace).unwrap();

    let (_, review) = plugins.prepare_update("acme.board").unwrap();
    assert!(!review.logo_changed);
    assert!(review.servers.is_empty());

    // Only the words of the item name change.
    let after = branded(r#","items":{"one":"card","many":"cards"}"#);
    fs::copy(
        after.path().join("mcp.json"),
        folder.path().join("mcp.json"),
    )
    .unwrap();
    let (_, review) = plugins.prepare_update("acme.board").unwrap();
    assert!(!review.logo_changed);
    let [server] = &review.servers[..] else {
        panic!("a server whose only change is its item name is kept");
    };
    assert!(!server.reconnect && !server.logo_changed);
    let items = server.items.as_ref().unwrap();
    assert_eq!(items.before.as_ref().unwrap().many, "jobs");
    assert_eq!(items.after.as_ref().unwrap().many, "cards");

    // The plugin's and the server's pictures change by content.
    fs::write(
        folder.path().join("assets/logo.svg"),
        MARK.replace("336", "c33"),
    )
    .unwrap();
    fs::write(
        folder.path().join("assets/board.svg"),
        MARK.replace("336", "3c3"),
    )
    .unwrap();
    let (_, review) = plugins.prepare_update("acme.board").unwrap();
    assert!(review.logo_changed);
    assert!(review.servers[0].logo_changed);
    let wire = serde_json::to_string(&review).unwrap();
    assert!(!wire.contains("base64"));

    // A logo removed is a change too.
    fs::remove_file(folder.path().join("assets/logo.svg")).unwrap();
    let (prepared, review) = plugins.prepare_update("acme.board").unwrap();
    assert!(review.logo_changed);
    assert!(prepared.logos().plugin.is_none());
}

#[test]
fn a_bundle_keeps_its_logo() {
    let folder = branded(r#","items":{"one":"card","many":"cards"}"#);
    let out = tempfile::tempdir().unwrap();
    let bundle = out.path().join("board.ticketd-plugin");
    super::bundle::pack(folder.path(), &bundle).unwrap();
    let registry = ExtensionRegistry::new(out.path().join("extensions"));
    let report = read(&bundle, &registry).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert!(report.logo.is_some() && report.servers[0].logo.is_some());
}
