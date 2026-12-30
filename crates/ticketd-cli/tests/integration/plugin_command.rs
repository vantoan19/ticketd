use serde_json::Value;
use std::{fs, process::Command};

#[test]
fn plugin_check_does_not_quote_a_malformed_server_list() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("plugin.json"),
        r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json","name":"example"}"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("mcp.json"),
        r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json","mcpServers":"PRIVATE_SENTINEL"}"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args(["plugin", "check", "."])
        .current_dir(dir.path())
        .env(
            "TICKETD_TEST_WORKSPACE",
            dir.path().join("workspace.sqlite3"),
        )
        .env(
            "TICKETD_SOURCE_EXTENSIONS_DIR",
            dir.path().join("extensions"),
        )
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("mcpServers"));
    for stream in [output.stderr, output.stdout] {
        assert!(!String::from_utf8_lossy(&stream).contains("PRIVATE_SENTINEL"));
    }
}

#[test]
fn plugin_check_reports_usable_servers_without_opening_the_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("workspace.sqlite3");
    fs::write(&workspace, "not a database").unwrap();
    let plugin = dir.path().join("example plugin");
    fs::create_dir(&plugin).unwrap();
    fs::write(
        plugin.join("plugin.json"),
        r#"{
            "$schema": "https://agent-plugins.org/schemas/1.1.0/plugin.schema.json",
            "name": "example-plugin"
        }"#,
    )
    .unwrap();
    fs::write(
        plugin.join("mcp.json"),
        r#"{
            "$schema": "https://agent-plugins.org/schemas/1.1.0/mcp.schema.json",
            "mcpServers": {
                "usable": {"type":"stdio","command":"example-server"},
                "unusable": {"type":"stdio","command":42}
            }
        }"#,
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args(["plugin", "check", "example plugin"])
        .current_dir(dir.path())
        .env("TICKETD_TEST_WORKSPACE", &workspace)
        .env(
            "TICKETD_SOURCE_EXTENSIONS_DIR",
            dir.path().join("extensions"),
        )
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["name"], "example-plugin");
    assert_eq!(report["servers"].as_array().unwrap().len(), 1);
    assert_eq!(report["servers"][0]["name"], "usable");
    assert!(
        report["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warning| warning
                .as_str()
                .is_some_and(|text| text.contains("unusable")))
    );
    assert_eq!(fs::read_to_string(workspace).unwrap(), "not a database");
}

#[test]
fn installed_plugin_check_requires_open_desktop_for_names_and_approved_paths() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("case");
    let alternate = root.path().join("elsewhere");
    fs::create_dir(&folder).unwrap();
    fs::create_dir(&alternate).unwrap();
    let manifest = |name: &str| {
        serde_json::json!({
            "$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json",
            "name":name
        })
        .to_string()
    };
    let mcp = r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json",
        "mcpServers":{"fixture":{"type":"stdio","command":"example"}}}"#;
    fs::write(folder.join("plugin.json"), manifest("fixture")).unwrap();
    fs::write(folder.join("mcp.json"), mcp).unwrap();
    let extensions = root.path().join("extensions");
    let registry = ticketd_core::source::ExtensionRegistry::new(extensions.clone()).plugins();
    let workspace = root.path().join("workspace.sqlite3");
    let opened = ticketd_core::Workspace::open(root.path().join("approval.sqlite3")).unwrap();
    registry
        .add(registry.prepare(&folder).unwrap(), &opened)
        .unwrap();
    let dotted = root.path().join("dotted");
    fs::create_dir(&dotted).unwrap();
    fs::write(dotted.join("plugin.json"), manifest("fixture.zip")).unwrap();
    fs::write(dotted.join("mcp.json"), mcp).unwrap();
    registry
        .add(registry.prepare(&dotted).unwrap(), &opened)
        .unwrap();
    let hyphenated = root.path().join("hyphenated");
    fs::create_dir(&hyphenated).unwrap();
    fs::write(hyphenated.join("plugin.json"), manifest("other-zip")).unwrap();
    fs::write(hyphenated.join("mcp.json"), mcp).unwrap();
    registry
        .add(registry.prepare(&hyphenated).unwrap(), &opened)
        .unwrap();
    drop(opened);
    let same_name = alternate.join("fixture");
    fs::create_dir(&same_name).unwrap();
    fs::write(same_name.join("plugin.json"), manifest("other")).unwrap();
    fs::write(same_name.join("mcp.json"), mcp).unwrap();
    let check = |target: &std::ffi::OsStr| {
        Command::new(env!("CARGO_BIN_EXE_ticketd"))
            .args(["plugin", "check"])
            .arg(target)
            .current_dir(&alternate)
            .env("TICKETD_TEST_WORKSPACE", &workspace)
            .env("TICKETD_SOURCE_EXTENSIONS_DIR", &extensions)
            .output()
            .unwrap()
    };
    for target in [
        std::ffi::OsStr::new("fixture"),
        std::ffi::OsStr::new("fixture.zip"),
        folder.as_os_str(),
    ] {
        let result = check(target);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("Open ticketd desktop"));
        assert!(result.stdout.is_empty());
    }
    // A bare built-in name must never yield a successful check of an unrelated
    // package in the working directory. An explicit path still selects that package.
    for name in ["notion", "linear", "atlassian"] {
        let local = alternate.join(name);
        fs::create_dir(&local).unwrap();
        fs::write(local.join("plugin.json"), manifest("local-sample")).unwrap();
        fs::write(local.join("mcp.json"), mcp).unwrap();
        let named = check(name.as_ref());
        assert!(!named.status.success(), "{name}");
        assert!(String::from_utf8_lossy(&named.stderr).contains("Open ticketd desktop"));
        for path in [std::path::PathBuf::from(".").join(name), local] {
            let result = check(path.as_os_str());
            assert!(result.status.success(), "{path:?}");
            let report: Value = serde_json::from_slice(&result.stdout).unwrap();
            assert_eq!(report["name"], "local-sample");
        }
    }
    // The registry key normalizes dots to hyphens, but "other-zip" is not "other.zip".
    let missing = check("other.zip".as_ref());
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("Plugin bundle not found"));
    let result = check("./fixture".as_ref());
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["name"], "other");
    assert!(!workspace.exists());
}

#[test]
fn pack_and_check_files_offline_without_overwriting_or_running_a_program() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("example");
    fs::create_dir(&folder).unwrap();
    let workspace = root.path().join("workspace.sqlite3");
    let plugin = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_ticketd"))
            .arg("plugin")
            .args(args)
            .current_dir(root.path())
            .env("TICKETD_TEST_WORKSPACE", &workspace)
            .env(
                "TICKETD_SOURCE_EXTENSIONS_DIR",
                root.path().join("extensions"),
            )
            .output()
            .unwrap()
    };
    fs::write(
        folder.join("plugin.json"),
        r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json","name":"example-plugin"}"#,
    ).unwrap();
    for missing in ["missing.ticketd-plugin", "missing.zip", "./missing.zip"] {
        let failure = plugin(&["check", missing]);
        assert!(!failure.status.success());
        let error = String::from_utf8_lossy(&failure.stderr);
        assert!(
            error.contains("not found") && error.contains(missing),
            "{error}"
        );
        assert!(!error.contains("Open ticketd desktop"));
    }
    let default = "example-plugin.ticketd-plugin";
    assert!(!plugin(&["pack", "example"]).status.success());
    assert!(!root.path().join(default).exists());
    fs::create_dir(folder.join("skills")).unwrap();
    fs::write(folder.join("skills/run"), b"excluded").unwrap();
    fs::write(
        folder.join("mcp.json"),
        r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json",
        "mcpServers":{"excluded":{"type":"stdio","command":"./skills/run"}}}"#,
    )
    .unwrap();
    // The source folder passes inspection but the filtered bundle has no server.
    assert!(plugin(&["check", "example"]).status.success());
    let rejected = plugin(&["pack", "example"]);
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("excluded"));
    assert!(!root.path().join(default).exists());

    fs::write(
        folder.join("mcp.json"),
        r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json",
        "mcpServers":{
            "excluded":{"type":"stdio","command":"node","cwd":"./skills"},
            "fixture":{"type":"stdio","command":"./server"}
        }}"#,
    )
    .unwrap();
    fs::write(folder.join("server"), b"not executable").unwrap();
    for (args, file) in [
        (vec!["pack", "example"], default),
        (vec!["pack", "example", "--output", "copy.zip"], "copy.zip"),
    ] {
        let result = plugin(&args);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let packed: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(packed["path"], file);
        assert_eq!(packed["name"], "example-plugin");
        let result = plugin(&["check", file]);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let report: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(report["name"], "example-plugin");
        assert_eq!(report["servers"][0]["name"], "fixture");
        assert_eq!(packed["warnings"], report["warnings"]);
        assert!(packed["warnings"][0].as_str().unwrap().contains("excluded"));
        let path = root.path().join(file);
        fs::write(&path, b"keep").unwrap();
        assert!(!plugin(&args).status.success());
        assert_eq!(fs::read(path).unwrap(), b"keep");
    }
    assert!(!workspace.exists());
}
