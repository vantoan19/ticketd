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
