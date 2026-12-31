use std::{path::Path, process::Command};

use serde_json::Value;
use ticketd_core::source::ExtensionRegistry;

/// Run the desktop side in another process so its PATH, shell profile,
/// extension environment and diagnostics stay isolated from the test runner.
#[test]
#[ignore = "invoked by the CLI integration tests"]
fn desktop_review_fixture() {
    use std::io::{BufRead, BufReader, Write};
    use ticketd_core::terminal_ipc::*;
    let Ok(decision) = std::env::var("TICKETD_TEST_REVIEW") else {
        return;
    };
    let workspace = ticketd_core::test_workspace_env().unwrap();
    let endpoint = endpoint_path_for_workspace(&workspace);
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let metadata = TerminalEndpointMetadata {
        version: PROTOCOL_VERSION,
        port: listener.local_addr().unwrap().port(),
        token: generate_token(),
        pid: std::process::id(),
    };
    write_endpoint_metadata(&endpoint, &metadata).unwrap();
    let (mut stream, _) = listener.accept().unwrap();
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).unwrap();
    let request: ExtensionIpcRequest = serde_json::from_str(&line).unwrap();
    assert_eq!(request.token, metadata.token);
    let registry = ExtensionRegistry::device().unwrap();
    let pending = ticketd_core::source::PendingExtensions::default();
    let (token, outcome) = pending
        .request(&registry, &request.folder, request.action, &[])
        .unwrap();
    let shown = pending.command().unwrap();
    assert_eq!(shown.token, token);
    assert!(registry.list().unwrap().is_empty());
    std::fs::write(
        workspace.with_extension("shown.json"),
        serde_json::to_vec(&shown.consent).unwrap(),
    )
    .unwrap();
    match decision.as_str() {
        "approve" => {
            pending.approve(&registry, &token, &[]).unwrap();
        }
        "cancel" => pending.cancel(&token),
        _ => unreachable!(),
    }
    remove_endpoint_metadata_if_matches(&endpoint, &metadata);
    serde_json::to_writer(&stream, &outcome.blocking_recv().unwrap()).unwrap();
    stream.write_all(b"\n").unwrap();
}

fn review(command: &mut Command, decision: &str) -> std::io::Result<std::process::Output> {
    use std::{
        io::Write,
        process::Stdio,
        time::{Duration, Instant},
    };
    let mut app = Command::new(std::env::current_exe()?);
    for (key, value) in command.get_envs() {
        if let Some(value) = value {
            app.env(key, value);
        } else {
            app.env_remove(key);
        }
    }
    if let Some(cwd) = command.get_current_dir() {
        app.current_dir(cwd);
    }
    let workspace = command
        .get_envs()
        .find(|(key, _)| *key == "TICKETD_TEST_WORKSPACE")
        .and_then(|(_, value)| value)
        .ok_or_else(|| std::io::Error::other("review requires a disposable Workspace"))?;
    let endpoint = ticketd_core::terminal_ipc::endpoint_path_for_workspace(Path::new(workspace));
    let mut app = app
        .args([
            "--ignored",
            "--exact",
            "source_extension::desktop_review_fixture",
            "--nocapture",
        ])
        .env("TICKETD_TEST_REVIEW", decision)
        .spawn()?;
    let start = Instant::now();
    while !endpoint.is_file() {
        assert!(app.try_wait()?.is_none() && start.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut cli = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // A typed yes must have no authority over the desktop's answer.
    let _ = cli
        .stdin
        .take()
        .ok_or_else(|| std::io::Error::other("missing CLI input pipe"))?
        .write_all(b"yes\n");
    let output = cli.wait_with_output()?;
    if endpoint.exists() {
        let _ = app.kill();
    }
    assert!(
        app.wait()?.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output)
}

#[test]
fn links_and_syncs_the_typescript_tracker() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = directory.path().join("workspace.sqlite3");
    let registry = directory.path().join("extensions");
    let sample =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/ticket-source-example-ts");
    let example = directory.path().join("example");
    std::fs::create_dir(&example).unwrap();
    for name in ["ticketd-source.json", "tracker.ts"] {
        std::fs::copy(sample.join(name), example.join(name)).unwrap();
    }
    let command = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_ticketd"))
            .env("TICKETD_TEST_WORKSPACE", &workspace)
            .env("TICKETD_SOURCE_EXTENSIONS_DIR", &registry)
            .args(args)
            .output()
            .unwrap()
    };
    let run = |args: &[&str]| {
        let output = command(args);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };

    let output = review(
        Command::new(env!("CARGO_BIN_EXE_ticketd"))
            .env("TICKETD_TEST_WORKSPACE", &workspace)
            .env("TICKETD_SOURCE_EXTENSIONS_DIR", &registry)
            .args(["source", "extension", "link"])
            .arg(&example),
        "approve",
    )
    .unwrap();
    assert!(output.status.success());
    let link: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(link["development"], true);
    assert!(!workspace.exists());
    let linked_list = run(&["source", "extension", "list"]);
    assert_eq!(linked_list, serde_json::json!([link]));
    std::fs::write(
        example.join("changed-after-link"),
        "still a development folder",
    )
    .unwrap();
    let no_reason = command(&[
        "source",
        "conformance",
        "example-tracker",
        "--set",
        "board=Demo",
        "--strict",
        "--past-end-cursor",
        "fixture-end",
    ]);
    assert!(!no_reason.status.success());
    let no_reason: Value = serde_json::from_slice(&no_reason.stdout).unwrap();
    assert!(
        no_reason["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|check| check["name"] == "typed_closure" && check["outcome"] == "failed")
    );
    let report = run(&[
        "source",
        "conformance",
        "example-tracker",
        "--set",
        "board=Demo",
        "--strict",
        "--past-end-cursor",
        "fixture-end",
        "--skip-check",
        "typed_closure=the example fixture has no typed closure cases",
    ]);
    assert_eq!(report["passed"], true, "{report}");
    let checks = report["checks"].as_array().unwrap();
    for name in [
        "cancellation",
        "empty_continuation",
        "past_end_cursor",
        "stable_identity",
        "conversation",
    ] {
        assert!(
            checks
                .iter()
                .any(|check| check["name"] == name && check["outcome"] == "passed"),
            "{name}: {report}"
        );
    }

    assert!(checks.iter().any(|check| check["name"] == "typed_closure"
        && check["outcome"] == "skipped"
        && check["reason"] == "the example fixture has no typed closure cases"));

    let added = run(&["source", "add", "example-tracker", "--set", "board=Demo"]);
    assert_eq!(added["preview"]["matched"], 2);
    let report = run(&["source", "example-tracker", "refresh"]);
    assert_eq!(report["failures"], serde_json::json!([]));
    let tickets = run(&["list", "--source", "example-tracker"]);
    assert_eq!(tickets.as_array().unwrap().len(), 2);
    assert_eq!(tickets[0]["source"]["provider_name"], "Example Tracker");
    assert!(
        tickets[0]["source"]["provider_icon_svg"]
            .as_str()
            .unwrap()
            .starts_with("<svg")
    );
    let reference = tickets[0]["reference"].as_str().unwrap();
    run(&["source", "extension", "remove", "example-tracker"]);
    let sources = run(&["source", "list"]);
    let missing = sources
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["saved"]["id"] == "example-tracker")
        .unwrap();
    assert_eq!(missing["unavailable"], true);
    assert_eq!(missing["connector"]["name"], "Example Tracker");
    assert_eq!(missing["connector"]["capabilities"], serde_json::json!([]));
    let failed = command(&["source", "example-tracker", "refresh"]);
    assert!(!failed.status.success());
    let report: Value = serde_json::from_slice(&failed.stdout).unwrap();
    assert!(
        report["failures"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["code"] == "unknown_provider")
    );
    let ticket = run(&["show", reference]);
    assert_eq!(ticket["source"]["unavailable"]["code"], "unknown_provider");
    let taken = run(&["source", "take-ownership", reference]);
    assert_eq!(taken["source"]["ownership"], "local");

    // Workspaces with missing presentation metadata keep their connection controls.
    rusqlite::Connection::open(&workspace)
        .unwrap()
        .execute(
            "DELETE FROM source_presentations WHERE provider = 'example-tracker'",
            [],
        )
        .unwrap();
    let sources = run(&["source", "list"]);
    let missing = sources
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["saved"]["id"] == "example-tracker")
        .unwrap();
    assert_eq!(missing["connector"]["name"], "example-tracker");
}

#[test]
fn installs_only_after_consent_and_refuses_a_changed_install() {
    use std::fs;

    let directory = tempfile::tempdir().unwrap();
    let workspace = directory.path().join("workspace.sqlite3");
    let registry = directory.path().join("extensions");
    let package = directory.path().join("package");
    fs::create_dir(&package).unwrap();
    let example =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/ticket-source-example-ts");
    let tracker = fs::read_to_string(example.join("tracker.ts")).unwrap();
    // An optional capability from a newer extension must not prevent this
    // host from installing it and using the capabilities it already knows.
    let tracker = tracker.replace("capabilities: [", "capabilities: [\"future_optional\", ");
    fs::write(
        package.join("tracker.ts"),
        format!(
            "if (!process.env.PATH || !(process.env.HOME || process.env.USERPROFILE) ||
                process.env.EXTRA_TRACKER_SETTING !== 'docs' ||
                process.env.UNRELATED_TRACKER_SETTING ||
                process.env.TICKETD_EXTENSION_TEST) {{
                throw new Error('unexpected environment');
            }}
            for (let i = 0; i < 512; i++) {{
                process.stderr.write('x'.repeat(1024) + '\\n');
            }}
            process.stderr.write('tracker ran with ' + process.env.EXTRA_TRACKER_SETTING + '\\n');
            \n{tracker}"
        ),
    )
    .unwrap();
    let mut manifest: Value =
        serde_json::from_slice(&fs::read(example.join("ticketd-source.json")).unwrap()).unwrap();
    manifest["hosts"] = serde_json::json!(["tracker.example"]);
    manifest["env"] = serde_json::json!(["EXTRA_TRACKER_SETTING", "TICKETD_EXTENSION_TEST"]);
    fs::write(
        package.join("ticketd-source.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();

    let cli = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ticketd"));
        command
            .env("TICKETD_TEST_WORKSPACE", &workspace)
            .env("TICKETD_SOURCE_EXTENSIONS_DIR", &registry)
            .env("EXTRA_TRACKER_SETTING", "docs")
            .env("UNRELATED_TRACKER_SETTING", "filtered")
            .env("TICKETD_EXTENSION_TEST", "filtered");
        command
    };
    let command = || {
        let mut command = cli();
        command.args(["source", "extension"]);
        command
    };
    let add = |decision| review(command().arg("add").arg(&package), decision);
    let canceled = add("cancel").unwrap();
    assert!(!canceled.status.success());
    assert!(String::from_utf8_lossy(&canceled.stderr).contains("canceled"));
    assert!(!registry.join("example-tracker.json").exists());
    let shown: Value =
        serde_json::from_slice(&fs::read(workspace.with_extension("shown.json")).unwrap()).unwrap();
    assert_eq!(shown["extension"]["id"], "example-tracker");
    assert_eq!(shown["extension"]["version"], "0.1.0");
    assert_eq!(shown["extension"]["hosts"][0], "tracker.example");
    assert!(
        shown["extension"]["command"]
            .as_str()
            .unwrap()
            .contains("tracker.ts")
    );
    let accepted = add("approve").unwrap();
    assert!(
        accepted.status.success(),
        "{}",
        String::from_utf8_lossy(&accepted.stderr)
    );
    let extension: Value = serde_json::from_slice(&accepted.stdout).unwrap();
    assert_eq!(extension["development"], false);
    assert_eq!(extension["hosts"], serde_json::json!(["tracker.example"]));
    assert!(!workspace.exists());

    let listed = command().arg("list").output().unwrap();
    assert!(listed.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&listed.stdout).unwrap(),
        serde_json::json!([extension])
    );

    let conformance = || {
        cli()
            .args([
                "source",
                "conformance",
                "example-tracker",
                "--set",
                "board=Demo",
                "--strict",
                "--past-end-cursor",
                "fixture-end",
                "--skip-check",
                "typed_closure=the example fixture has no typed closure cases",
            ])
            .output()
            .unwrap()
    };
    let report = conformance();
    assert!(
        report.status.success(),
        "{}",
        String::from_utf8_lossy(&report.stderr)
    );

    let added = cli()
        .args(["source", "add", "example-tracker", "--set", "board=Demo"])
        .output()
        .unwrap();
    assert!(
        added.status.success(),
        "{}",
        String::from_utf8_lossy(&added.stderr)
    );
    let logs = directory.path().join("logs/sources");
    let current = logs.join("example-tracker.log");
    let previous = logs.join("example-tracker.1.log");
    for path in [&current, &previous] {
        let bytes = fs::read(path).unwrap();
        assert!(!bytes.is_empty() && bytes.len() <= 256 * 1024);
        assert!(!String::from_utf8_lossy(&bytes).contains("docs"));
    }
    assert!(
        fs::read_to_string(current)
            .unwrap()
            .contains("tracker ran with [redacted]")
    );

    let installed = Path::new(extension["path"].as_str().unwrap());
    fs::write(installed.join("extra.txt"), "a new file").unwrap();
    let blocked = conformance();
    assert!(!blocked.status.success());
    assert!(
        String::from_utf8_lossy(&blocked.stderr).contains("add it again"),
        "{}",
        String::from_utf8_lossy(&blocked.stderr)
    );

    let removed = command()
        .args(["remove", "example-tracker"])
        .output()
        .unwrap();
    assert!(removed.status.success());
    assert!(!installed.exists());
    let listed = command().arg("list").output().unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&listed.stdout).unwrap(),
        serde_json::json!([])
    );
}

#[cfg(target_os = "macos")]
#[test]
fn add_finds_node_from_a_dock_launch_and_refresh_keeps_the_approved_program() {
    use std::{fs, os::unix::fs::symlink};

    let directory = tempfile::tempdir().unwrap();
    let home = directory.path();
    let bin = home.join("terminal bin");
    fs::create_dir(&bin).unwrap();
    let node = Command::new("node")
        .args(["-p", "process.execPath"])
        .output()
        .unwrap();
    assert!(node.status.success());
    let node = String::from_utf8(node.stdout).unwrap();
    symlink(node.trim(), bin.join("node")).unwrap();
    // Neither an empty nor a relative entry may select a program in the working folder.
    for name in ["node", "printenv"] {
        symlink("/usr/bin/false", home.join(name)).unwrap();
    }
    fs::write(
        home.join(".zprofile"),
        r#"export PATH=":.:$HOME/terminal bin:/usr/bin:/bin""#,
    )
    .unwrap();

    let cli = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ticketd"));
        command
            .current_dir(home)
            .env("TICKETD_TEST_WORKSPACE", home.join("workspace.sqlite3"))
            .env("TICKETD_SOURCE_EXTENSIONS_DIR", home.join("extensions"))
            .env("HOME", home)
            .env("ZDOTDIR", home)
            .env("SHELL", "/bin/zsh")
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin");
        command
    };
    let example =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/ticket-source-example-ts");
    let output = review(
        cli().args(["source", "extension", "add"]).arg(example),
        "approve",
    )
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let shown: Value =
        serde_json::from_slice(&fs::read(home.join("workspace.shown.json")).unwrap()).unwrap();
    assert_eq!(shown["executable"], node.trim());

    fs::remove_file(bin.join("node")).unwrap();
    symlink("/usr/bin/false", bin.join("node")).unwrap();
    let run = |args: &[&str]| {
        let output = cli().args(args).output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    run(&["source", "add", "example-tracker", "--set", "board=Demo"]);
    let refreshed = run(&["source", "example-tracker", "refresh"]);
    assert_eq!(refreshed["imported"].as_array().unwrap().len(), 2);
    assert_eq!(refreshed["failures"], serde_json::json!([]));
}

#[test]
fn an_extension_credential_is_resolved_for_each_cli_invocation() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = directory.path().join("workspace.sqlite3");
    let registry = directory.path().join("extensions");
    let example =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/ticket-source-example-ts");
    let run = |args: &[&str], credentials: &[(&str, &str)]| {
        Command::new(env!("CARGO_BIN_EXE_ticketd"))
            .env("TICKETD_TEST_WORKSPACE", &workspace)
            .env("TICKETD_SOURCE_EXTENSIONS_DIR", &registry)
            .env_remove("TICKETD_SOURCE_EXAMPLE_TRACKER_API_KEY")
            .env_remove("TICKETD_SOURCE_EXAMPLE_TRACKER_API_KEY_COMMAND")
            .envs(credentials.iter().copied())
            .args(args)
            .output()
            .unwrap()
    };
    let succeeded = |output: &std::process::Output| {
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    ExtensionRegistry::new(registry.clone())
        .link(&example)
        .unwrap();
    let synthetic = "qz85-not-a-live-api-key";
    let from_env = [("TICKETD_SOURCE_EXAMPLE_TRACKER_API_KEY", synthetic)];
    let added = run(
        &["source", "add", "example-tracker", "--set", "board=Sign-in"],
        &from_env,
    );
    succeeded(&added);
    assert!(!String::from_utf8_lossy(&added.stdout).contains(synthetic));
    let refresh = ["source", "example-tracker", "refresh"];
    let missing = run(&refresh, &[]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stdout).contains("unauthenticated"));
    let command =
        serde_json::to_string(&["node", "-e", &format!("console.log('{synthetic}')")]).unwrap();
    let from_command = [(
        "TICKETD_SOURCE_EXAMPLE_TRACKER_API_KEY_COMMAND",
        command.as_str(),
    )];
    // A text setting can become an address even when its previous value wasn't one.
    for (operation, credentials) in [
        (&["options", "labels"][..], &from_env),
        (&["preview"][..], &from_command),
        (&["edit"][..], &from_env),
    ] {
        let mut args = vec!["source", "example-tracker"];
        args.extend_from_slice(operation);
        args.extend(["--set", "board=tracker.example"]);
        let refused = run(&args, credentials);
        assert!(!refused.status.success(), "{args:?}");
        let error = String::from_utf8_lossy(&refused.stderr);
        assert!(error.contains(credentials[0].0), "{args:?}: {error}");
        assert!(!error.contains(synthetic));
    }
    let refreshed = run(&refresh, &from_command);
    succeeded(&refreshed);
    assert!(!String::from_utf8_lossy(&refreshed.stdout).contains(synthetic));
    assert!(!String::from_utf8_lossy(&std::fs::read(&workspace).unwrap()).contains(synthetic));
    let backup = directory.path().join("backup.sqlite3");
    succeeded(&run(&["backup", backup.to_str().unwrap()], &[]));
    assert!(!String::from_utf8_lossy(&std::fs::read(&backup).unwrap()).contains(synthetic));
    let export = run(&["export"], &[]);
    succeeded(&export);
    assert!(!String::from_utf8_lossy(&export.stdout).contains(synthetic));
}

#[test]
fn an_old_shell_cannot_supply_credentials_after_an_address_change() {
    let directory = tempfile::tempdir().unwrap();
    let registry = directory.path().join("extensions");
    let workspace = directory.path().join("workspace.sqlite3");
    ExtensionRegistry::new(registry.clone())
        .link(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../ticketd-core/tests/fixtures/source-extension"),
        )
        .unwrap();
    let name = "TICKETD_SOURCE_SCRIPTED_FIXTURE_KEY";
    let command = "TICKETD_SOURCE_SCRIPTED_FIXTURE_KEY_COMMAND";
    let run_command = |args: &[&str], overrides: &[(&str, &str)]| {
        let output = Command::new(env!("CARGO_BIN_EXE_ticketd"))
            .env("TICKETD_TEST_WORKSPACE", &workspace)
            .env("TICKETD_SOURCE_EXTENSIONS_DIR", &registry)
            .env_remove(name)
            .env_remove(command)
            .envs(overrides.iter().copied())
            .args(args)
            .output()
            .unwrap();
        for bytes in [&output.stdout, &output.stderr] {
            assert!(!String::from_utf8_lossy(bytes).contains("private-"));
        }
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let run = |args: &[&str], overrides: &[(&str, &str)]| {
        let args = ["source"]
            .into_iter()
            .chain(args.iter().copied())
            .collect::<Vec<_>>();
        run_command(&args, overrides)
    };
    let direct = [(name, "private-old")];
    run(
        &[
            "add",
            "scripted",
            "--set",
            "mode=ok",
            "--set",
            "address=a.example",
        ],
        &direct,
    );
    let show = || run(&["scripted", "show"], &direct)["credential_overrides"].clone();
    assert_eq!(
        show()["fixture_key"],
        serde_json::json!({"variable": name, "command": command})
    );
    // The editing process has no overrides. This mode rejects any key it receives.
    run(
        &[
            "scripted",
            "edit",
            "--set",
            "address=b.example",
            "--set",
            "mode=secret_error",
        ],
        &[],
    );
    let stale_command = [(command, "must never be parsed")];
    for overrides in [&direct, &stale_command] {
        run(&["scripted", "refresh"], overrides);
        run(&["scripted", "preview"], overrides);
    }

    let current = show();
    // An empty optional address is omitted from the saved settings.
    run(&["scripted", "edit", "--set", "baseUrl= "], &[]);
    assert_eq!(show(), current);
    let variable = current["fixture_key"]["variable"].as_str().unwrap();
    let password = current["fixture_key"]["command"].as_str().unwrap();
    assert_ne!(variable, name);
    assert_eq!(password, format!("{variable}_COMMAND"));
    // Only private-first authenticates as the saved account in this mode.
    run(
        &["scripted", "edit", "--set", "mode=credential_account"],
        &[(variable, "private-first")],
    );
    assert_eq!(show(), current);
    let backup = directory.path().join("portable.sqlite3");
    ticketd_core::Workspace::open(&workspace)
        .unwrap()
        .backup(&backup)
        .unwrap();
    ticketd_core::Workspace::restore(&workspace, &backup).unwrap();
    assert_eq!(show(), current);
    let provider = r#"["node","-e","console.log('private-first')"]"#;
    run(
        &["scripted", "test"],
        &[(password, provider), (name, "private-old")],
    );

    let local = run_command(&["create", "Publish after changing address"], &[]);
    let published = run(
        &["publish", local["reference"].as_str().unwrap()],
        &[
            (password, provider),
            (name, "private-old"),
            (command, "must never be parsed"),
        ],
    );
    assert_eq!(published["ticket"]["source"]["origin"], "published");

    run(
        &[
            "scripted",
            "edit",
            "--set",
            "address=a.example",
            "--set",
            "mode=secret_error",
        ],
        &[],
    );
    assert_ne!(show(), current);
    run(
        &["scripted", "preview"],
        &[(name, "private-old"), (password, provider)],
    );

    run(&["scripted", "remove"], &[]);
    let recreated = run(
        &[
            "add",
            "scripted",
            "--set",
            "address=a.example",
            "--set",
            "mode=secret_error",
        ],
        &[
            (name, "private-old"),
            (password, provider),
            (command, "must never be parsed"),
        ],
    );
    assert_ne!(recreated["source"]["id"], "scripted");
}

#[cfg(unix)]
#[test]
fn sign_in_does_not_send_stdin_credentials_to_a_concurrently_edited_address() {
    use std::{
        io::{ErrorKind, Write},
        os::{fd::OwnedFd, unix::net::UnixStream},
        process::Stdio,
        time::Duration,
    };

    let directory = tempfile::tempdir().unwrap();
    let registry = directory.path().join("extensions");
    let workspace = directory.path().join("workspace.sqlite3");
    ExtensionRegistry::new(registry.clone())
        .link(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../ticketd-core/tests/fixtures/source-extension"),
        )
        .unwrap();
    let command = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ticketd"));
        command
            .env("TICKETD_TEST_WORKSPACE", &workspace)
            .env("TICKETD_SOURCE_EXTENSIONS_DIR", &registry)
            .env_remove("TICKETD_SOURCE_SCRIPTED_FIXTURE_KEY")
            .env_remove("TICKETD_SOURCE_SCRIPTED_FIXTURE_KEY_COMMAND")
            .arg("source")
            .args(args);
        command
    };
    // The fixture rejects any credential on the first request with "tracker refused".
    assert!(
        command(&[
            "add",
            "scripted",
            "--set",
            "mode=secret_error",
            "--set",
            "address=one.example",
        ])
        .output()
        .unwrap()
        .status
        .success()
    );

    // Fill stdin before launch. Writing again can only succeed once sign-in has
    // read the connection and started draining stdin. Hold EOF until after edit.
    let (reader, mut input) = UnixStream::pair().unwrap();
    input.set_nonblocking(true).unwrap();
    let padding = [b' '; 4096];
    loop {
        match input.write(&padding) {
            Ok(written) => assert!(written > 0),
            Err(error) if error.kind() == ErrorKind::WouldBlock => break,
            Err(error) => panic!("could not fill stdin: {error}"),
        }
    }
    input.set_nonblocking(false).unwrap();
    input
        .set_write_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    let child = command(&["scripted", "sign-in", "--config-file", "-"])
        .stdin(Stdio::from(OwnedFd::from(reader)))
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    input.write_all(&padding).unwrap();
    assert!(
        command(&["scripted", "edit", "--set", "address=two.example"])
            .output()
            .unwrap()
            .status
            .success()
    );
    input
        .write_all(br#"{"fixture_key":"private-first"}"#)
        .unwrap();
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!error.contains("tracker refused"), "{error}");
    assert!(error.contains("connection changed"), "{error}");
}

#[test]
fn a_hidden_environment_override_blocks_an_address_change() {
    let directory = tempfile::tempdir().unwrap();
    let extension = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../ticketd-core/tests/fixtures/source-extension");
    let name = "TICKETD_SOURCE_SCRIPTED_PAGE_KEY";
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_ticketd"))
            .env(
                "TICKETD_TEST_WORKSPACE",
                directory.path().join("workspace.sqlite3"),
            )
            .env(
                "TICKETD_SOURCE_EXTENSIONS_DIR",
                directory.path().join("extensions"),
            )
            .env(name, "synthetic-hidden-key")
            .args(args)
            .output()
            .unwrap()
    };
    ExtensionRegistry::new(directory.path().join("extensions"))
        .link(&extension)
        .unwrap();
    let output = run(&[
        "source",
        "add",
        "scripted",
        "--set",
        "mode=ok",
        "--set",
        "address=old.example",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let output = run(&["source", "scripted", "edit", "--set", "address=new.example"]);
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success() && error.contains(name), "{error}");
}

#[test]
fn a_publication_uses_the_same_credential_as_its_account_check() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = directory.path().join("workspace.sqlite3");
    let registry = directory.path().join("extensions");
    let extension = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../ticketd-core/tests/fixtures/source-extension");
    let count = directory.path().join("credential-calls");
    let alternating = serde_json::to_string(&[
        "node",
        "-e",
        "const fs = require('node:fs'); const f = process.argv[1];
         const n = fs.existsSync(f) ? Number(fs.readFileSync(f, 'utf8')) : 0;
         fs.writeFileSync(f, String(n + 1));
         console.log(n % 2 === 0 ? 'private-first' : 'private-second');",
        count.to_str().unwrap(),
    ])
    .unwrap();
    let run = |args: &[&str], password_command: bool| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ticketd"));
        command
            .env("TICKETD_TEST_WORKSPACE", &workspace)
            .env("TICKETD_SOURCE_EXTENSIONS_DIR", &registry)
            .env_remove("TICKETD_SOURCE_SCRIPTED_FIXTURE_KEY")
            .env_remove("TICKETD_SOURCE_SCRIPTED_FIXTURE_KEY_COMMAND");
        if password_command {
            command.env("TICKETD_SOURCE_SCRIPTED_FIXTURE_KEY_COMMAND", &alternating);
        } else {
            command.env("TICKETD_SOURCE_SCRIPTED_FIXTURE_KEY", "private-first");
        }
        let output = command.args(args).output().unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    ExtensionRegistry::new(registry.clone())
        .link(&extension)
        .unwrap();
    run(
        &[
            "source",
            "add",
            "scripted",
            "--set",
            "mode=credential_account",
        ],
        false,
    );
    let local = run(&["create", "Send this ticket"], false);
    let outcome = run(
        &["source", "publish", local["reference"].as_str().unwrap()],
        true,
    );
    assert_eq!(outcome["ticket"]["source"]["origin"], "published");
    assert_eq!(std::fs::read_to_string(count).unwrap(), "1");
}

#[test]
fn a_retired_connection_cannot_leak_its_override_to_a_new_provider() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = directory.path().join("workspace.sqlite3");
    let registry = directory.path().join("extensions");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../ticketd-core/tests/fixtures/source-extension");
    let run = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_ticketd"))
            .env("TICKETD_TEST_WORKSPACE", &workspace)
            .env("TICKETD_SOURCE_EXTENSIONS_DIR", &registry)
            .env("TICKETD_SOURCE_DEV_TRACKER_FIXTURE_KEY", "private-retired")
            .env_remove("TICKETD_SOURCE_DEV_TRACKER_2_FIXTURE_KEY")
            .env_remove("TICKETD_SOURCE_DEV_TRACKER_2_FIXTURE_KEY_COMMAND")
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let link = |provider: &str| {
        let folder = directory.path().join(provider);
        std::fs::create_dir(&folder).unwrap();
        for file in ["driver.mjs", "ticketd-source.json"] {
            let text = std::fs::read_to_string(fixture.join(file)).unwrap();
            std::fs::write(
                folder.join(file),
                text.replace("\"scripted\"", &format!("\"{provider}\"")),
            )
            .unwrap();
        }
        ExtensionRegistry::new(registry.clone())
            .link(&folder)
            .unwrap();
    };
    link("dev--tracker");
    let first = run(&["source", "add", "dev--tracker", "--set", "mode=valid"]);
    assert_eq!(first["source"]["id"], "dev-tracker");
    run(&["source", "dev-tracker", "remove"]);

    let backup = directory.path().join("portable.sqlite3");
    run(&["backup", backup.to_str().unwrap()]);
    ticketd_core::Workspace::restore(&workspace, &backup).unwrap();

    link("dev-tracker");
    // This fixture rejects the request if a credential reaches a result.
    let next = run(&[
        "source",
        "add",
        "dev-tracker",
        "--set",
        "mode=secret_result",
    ]);
    assert_eq!(next["source"]["id"], "dev-tracker-2");
}

#[test]
fn known_credentials_are_redacted_in_diagnostics_and_rejected_in_results() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = directory.path().join("workspace.sqlite3");
    let registry = directory.path().join("extensions");
    let extension = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../ticketd-core/tests/fixtures/source-extension");
    let secret = "private-qz85/to%ken";
    let command = |credential: &str, args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_ticketd"))
            .env("TICKETD_TEST_WORKSPACE", &workspace)
            .env("TICKETD_SOURCE_EXTENSIONS_DIR", &registry)
            .env("TICKETD_SOURCE_SCRIPTED_FIXTURE_KEY", credential)
            .env("TICKETD_LOG", "ticketd_core::source::extension::wire=debug")
            // The direct override takes precedence over a failed password command.
            .env(
                "TICKETD_SOURCE_SCRIPTED_FIXTURE_KEY_COMMAND",
                "[\"invalid-executable\"]",
            )
            .args(args)
            .output()
            .unwrap()
    };
    ExtensionRegistry::new(registry.clone())
        .link(&extension)
        .unwrap();
    for (mode, value, expected) in [
        (
            "secret_stdout",
            secret,
            "unexpected source extension stdout",
        ),
        ("secret_error", secret, "tracker refused [redacted]"),
        (
            "secret_result",
            secret,
            "source extension returned a credential in its result",
        ),
        (
            "embedded_secret_result",
            "mv3k2",
            "source extension returned a credential in its result",
        ),
    ] {
        let result = command(
            value,
            &[
                "source",
                "add",
                "scripted",
                "--set",
                &format!("mode={mode}"),
            ],
        );
        assert!(!result.status.success(), "{mode}");
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains(expected), "{mode}: {stderr}");
        assert!(!stderr.contains(value));
        assert!(!stderr.contains("private-qz85%2Fto%25ken"));
    }
    for mode in ["safe_detail", "private_detail", "credential_detail"] {
        let output = command(
            secret,
            &[
                "source",
                "add",
                "scripted",
                "--set",
                &format!("mode={mode}"),
            ],
        );
        assert!(!output.status.success());
        let logs = String::from_utf8_lossy(&output.stderr);
        assert!(logs.contains("error_kind=\"protocol\""), "{mode}: {logs}");
        assert!(!logs.contains("fixture_response_missing"));
        assert!(!logs.contains("error_detail="));
        assert!(!logs.contains(secret));
        assert!(!logs.contains("someone@example.invalid"));
        assert!(
            logs.lines()
                .any(|line| line.starts_with("error:")
                    && line.contains("could not read the tracker"))
        );
    }

    let logs = directory.path().join("logs/sources");
    let captured = std::fs::read_dir(&logs)
        .unwrap()
        .map(|entry| std::fs::read_to_string(entry.unwrap().path()).unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(captured.contains("fragment [redacted]"), "{captured}");
    assert!(captured.contains("encoded [redacted]"), "{captured}");
    assert!(!captured.contains(secret));
    assert!(!captured.contains("cHJpdmF0ZS1xejg1L3RvJWtlbg=="));
}

#[cfg(target_os = "linux")]
#[test]
fn an_unavailable_linux_keyring_reports_session_only_and_does_not_persist_a_key() {
    use std::{io::Write, process::Stdio};

    let directory = tempfile::tempdir().unwrap();
    let workspace = directory.path().join("workspace.sqlite3");
    let registry = directory.path().join("extensions");
    let example =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/ticket-source-example-ts");
    let env_key = "TICKETD_SOURCE_EXAMPLE_TRACKER_API_KEY";
    let secret = "synthetic-ephemeral-credential";
    let command = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ticketd"));
        command
            .env("TICKETD_TEST_WORKSPACE", &workspace)
            .env("TICKETD_SOURCE_EXTENSIONS_DIR", &registry)
            .env_remove(env_key)
            .env_remove("TICKETD_SOURCE_EXAMPLE_TRACKER_API_KEY_COMMAND")
            .env(
                "DBUS_SESSION_BUS_ADDRESS",
                format!(
                    "unix:path={}",
                    directory.path().join("no-session.sock").display()
                ),
            );
        command
    };
    ExtensionRegistry::new(registry.clone())
        .link(&example)
        .unwrap();
    assert!(
        command()
            .env(env_key, "synthetic-initial")
            .args(["source", "add", "example-tracker", "--set", "board=Sign-in"])
            .status()
            .unwrap()
            .success()
    );
    let refresh = ["source", "example-tracker", "refresh"];
    let denied = command().args(refresh).output().unwrap();
    assert!(!denied.status.success());
    assert!(String::from_utf8_lossy(&denied.stderr).contains("sign-in --config-file -"));
    let mut sign_in = command()
        .args(["source", "example-tracker", "sign-in", "--config-file", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let credentials = serde_json::json!({"api_key": secret}).to_string();
    sign_in
        .stdin
        .take()
        .unwrap()
        .write_all(credentials.as_bytes())
        .unwrap();
    let updated = sign_in.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&updated.stderr);
    assert!(updated.status.success(), "{stderr}");
    assert!(stderr.contains("credentials last until this invocation exits"));
    let saved: Value = serde_json::from_slice(&updated.stdout).unwrap();
    assert_eq!(
        saved["session_secret_fields"],
        serde_json::json!(["api_key"])
    );
    assert_eq!(saved["config"], serde_json::json!({"board": "Sign-in"}));
    assert!(!String::from_utf8_lossy(&updated.stdout).contains(secret));
    assert!(!String::from_utf8_lossy(&std::fs::read(&workspace).unwrap()).contains(secret));
    let expired = command().args(refresh).output().unwrap();
    assert!(!expired.status.success());
    assert!(String::from_utf8_lossy(&expired.stdout).contains("unauthenticated"));
}
#[test]
fn an_extension_rate_limit_beyond_one_hour_is_clamped_and_cleared_on_success() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = directory.path().join("workspace.sqlite3");
    let registry = directory.path().join("extensions");
    let extension = directory.path().join("rate-limited-ext");
    std::fs::create_dir(&extension).unwrap();
    let state_file = directory.path().join("attempt-count");
    let manifest = serde_json::json!({
        "id": "rate-limited-tracker",
        "version": "0.1.0",
        "executable": "node",
        "args": ["tracker.mjs"],
        "hosts": []
    });
    std::fs::write(
        extension.join("ticketd-source.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    let script = format!(
        r#"import {{ createInterface }} from "node:readline";
import {{ existsSync, readFileSync, writeFileSync }} from "node:fs";
const stateFile = {state:?};
const description = {{
  provider: "rate-limited-tracker",
  name: "Rate Limited Tracker",
  contract_version: 2,
  capabilities: ["discover", "fetch"],
  schema: {{ fields: [] }},
  presentation: {{}},
}};
for await (const line of createInterface({{ input: process.stdin, crlfDelay: Infinity }})) {{
  if (!line.trim()) continue;
  const req = JSON.parse(line);
  if (req.method === "describe") {{
    process.stdout.write(JSON.stringify({{
      jsonrpc: "2.0",
      id: req.id,
      result: {{ contract_versions: [2], contract_version: 2, version: "0.1.0", description }},
    }}) + "\n");
  }} else if (req.method === "check_connection") {{
    process.stdout.write(JSON.stringify({{
      jsonrpc: "2.0",
      id: req.id,
      result: {{
        connection: {{ account: "octo", site: "" }},
        derived: {{ partitions: [""], discovery_scope: "", publication: {{ destinations: [], case_insensitive: false }} }},
      }},
    }}) + "\n");
  }} else if (req.method === "validate" || req.method === "options") {{
    process.stdout.write(JSON.stringify({{ jsonrpc: "2.0", id: req.id, result: [] }}) + "\n");
  }} else if (req.method === "discover") {{
    const count = existsSync(stateFile) ? Number(readFileSync(stateFile, "utf8")) : 0;
    writeFileSync(stateFile, String(count + 1));
    if (count === 1) {{
      process.stdout.write(JSON.stringify({{
        jsonrpc: "2.0",
        id: req.id,
        error: {{
          code: -32000,
          message: "Too many requests",
          data: {{ code: "rate_limited", class: "transient", message: "Slow down for 10 years", retry_after_secs: 315360000 }},
        }},
      }}) + "\n");
    }} else {{
      process.stdout.write(JSON.stringify({{
        jsonrpc: "2.0",
        id: req.id,
        result: {{ issues: [], next_cursor: null, skipped: [] }},
      }}) + "\n");
    }}
  }} else {{
    process.stdout.write(JSON.stringify({{ jsonrpc: "2.0", id: req.id, error: {{ code: -32601, message: "not found" }} }}) + "\n");
  }}
}}
"#,
        state = state_file.to_str().unwrap()
    );
    std::fs::write(extension.join("tracker.mjs"), script).unwrap();

    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_ticketd"))
            .env("TICKETD_TEST_WORKSPACE", &workspace)
            .env("TICKETD_SOURCE_EXTENSIONS_DIR", &registry)
            .args(args)
            .output()
            .unwrap()
    };
    ExtensionRegistry::new(registry.clone())
        .link(&extension)
        .unwrap();
    let add = run(&["source", "add", "rate-limited-tracker"]);
    assert!(
        add.status.success(),
        "{}",
        String::from_utf8_lossy(&add.stderr)
    );

    let before = chrono::Utc::now().timestamp();
    let limited = run(&["source", "rate-limited-tracker", "refresh"]);
    let after = chrono::Utc::now().timestamp();
    assert!(!limited.status.success());
    let report: Value = serde_json::from_slice(&limited.stdout).unwrap();
    assert_eq!(report["failures"][0]["code"], "rate_limited");
    assert_eq!(report["failures"][0]["retry_after_secs"], 3600);
    let stored = ticketd_core::Workspace::open(&workspace).unwrap();
    let status = stored.source_statuses().unwrap().remove(0);
    assert_eq!(status.health, ticketd_core::source::SourceHealth::Delayed);
    let retry_at = chrono::DateTime::parse_from_rfc3339(status.retry_after.as_deref().unwrap())
        .unwrap()
        .timestamp();
    assert!(
        (before + 3600..=after + 3600).contains(&retry_at),
        "expected retry_after ~1 hour from attempt window ({before}..={after}), got {retry_at}"
    );
    drop(stored);

    // A subsequent successful manual refresh clears the future hold immediately.
    let recovered = run(&["source", "rate-limited-tracker", "refresh"]);
    assert!(
        recovered.status.success(),
        "{}",
        String::from_utf8_lossy(&recovered.stderr)
    );
    let ok_report: Value = serde_json::from_slice(&recovered.stdout).unwrap();
    assert_eq!(ok_report["failures"], serde_json::json!([]));
    let stored = ticketd_core::Workspace::open(&workspace).unwrap();
    assert_eq!(stored.source_hold_until().unwrap(), None);
    let status = stored.source_statuses().unwrap().remove(0);
    assert_eq!(status.health, ticketd_core::source::SourceHealth::Synced);
    assert_eq!(status.retry_after, None);
}

#[test]
fn typing_yes_cannot_add_or_link_an_extension_without_the_desktop() {
    use std::{io::Write, process::Stdio};
    let scratch = tempfile::tempdir().unwrap();
    let registry = scratch.path().join("extensions");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../ticketd-core/tests/fixtures/source-extension");
    for operation in ["add", "link"] {
        for (chat, automation) in [(false, false), (true, false), (true, true), (false, true)] {
            let mut command = Command::new(env!("CARGO_BIN_EXE_ticketd"));
            command
                .env_remove(ticketd_core::CHAT_ID_VARIABLE)
                .env_remove(ticketd_core::AUTOMATION_RUN_ID_VARIABLE);
            if chat {
                command.env(ticketd_core::CHAT_ID_VARIABLE, "chat");
            }
            if automation {
                command.env(ticketd_core::AUTOMATION_RUN_ID_VARIABLE, "run");
            }
            let mut child = command
                .env(
                    "TICKETD_TEST_WORKSPACE",
                    scratch.path().join("workspace.sqlite3"),
                )
                .env("TICKETD_SOURCE_EXTENSIONS_DIR", &registry)
                .args(["source", "extension", operation])
                .arg(&fixture)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let _ = child.stdin.take().unwrap().write_all(b"yes\n");
            let output = child.wait_with_output().unwrap();
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(
                !output.status.success()
                    && error.contains(if automation {
                        "Automation"
                    } else {
                        "Open ticketd"
                    }),
                "{operation}: {error}"
            );
            assert!(!registry.exists());
        }
    }
}

#[test]
fn plugin_add_requests_review_without_reading_or_installing_the_folder() {
    use std::io::{BufRead, BufReader, Write};
    use ticketd_core::terminal_ipc::{
        PROTOCOL_VERSION, PluginFolderIpcRequest, TerminalEndpointMetadata,
        endpoint_path_for_workspace, generate_token, write_endpoint_metadata,
    };

    let fixture = tempfile::tempdir().unwrap();
    let workspace = fixture.path().join("workspace.sqlite3");
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let metadata = TerminalEndpointMetadata {
        version: PROTOCOL_VERSION,
        port: listener.local_addr().unwrap().port(),
        token: generate_token(),
        pid: std::process::id(),
    };
    write_endpoint_metadata(&endpoint_path_for_workspace(&workspace), &metadata).unwrap();

    let mut cli = Command::new(env!("CARGO_BIN_EXE_ticketd"));
    cli.current_dir(fixture.path())
        .env("TICKETD_TEST_WORKSPACE", &workspace)
        .env_remove(ticketd_core::AUTOMATION_RUN_ID_VARIABLE)
        .args(["plugin", "add", "choose-in-window"]);
    let call = std::thread::spawn(move || cli.output().unwrap());
    listener.set_nonblocking(true).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(
                    std::time::Instant::now() < deadline,
                    "CLI did not open the Add plugin dialog"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(error) => panic!("{error}"),
        }
    };
    // On macOS an accepted connection is nonblocking like its listener.
    stream.set_nonblocking(false).unwrap();
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).unwrap();
    let request: PluginFolderIpcRequest = serde_json::from_str(&line).unwrap();
    assert_eq!(request.token, metadata.token);
    assert_eq!(
        request.plugin_folder.canonicalize().unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    );
    assert_eq!(
        request.plugin_folder.file_name().unwrap(),
        "choose-in-window"
    );
    serde_json::to_writer(&stream, &Ok::<(), String>(())).unwrap();
    stream.write_all(b"\n").unwrap();
    let output = call.join().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("Opened Add plugin"));
    assert!(!workspace.exists());
    assert!(!fixture.path().join("extensions").exists());
}
