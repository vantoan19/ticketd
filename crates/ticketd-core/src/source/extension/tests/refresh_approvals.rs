use std::{
    fs,
    net::Shutdown,
    sync::atomic::{AtomicU64, Ordering},
};

use crate::{
    Workspace,
    source::{Clock, RefreshCoordinator, RefreshOptions, RefreshPolicy, Run, Skip},
};

use super::*;

struct RefreshClock(AtomicU64);

impl Clock for RefreshClock {
    fn now_secs(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

fn refresh_package(root: &Path, provider: &str, label: &str) -> PathBuf {
    let package = root.join(label);
    package_for(&package, provider);
    fs::write(
        package.join("ticketd-source.json"),
        json!({
            "id": provider,
            "version": "0.0.1",
            "executable": "node",
            "args": ["driver.mjs", "refresh-approval", root.join("refresh"), label]
        })
        .to_string(),
    )
    .unwrap();
    package
}

#[test]
fn a_replacement_discards_buffered_results_while_another_source_refreshes() {
    refresh_with_changed_approval(RefreshCase::Manual);
}

#[test]
fn a_retired_refresh_cannot_overwrite_already_committed_replacement_results() {
    refresh_with_changed_approval(RefreshCase::Newer);
}

#[test]
fn a_scheduled_refresh_does_not_count_an_externally_retired_approval() {
    refresh_with_changed_approval(RefreshCase::Scheduled);
}

#[test]
fn scheduled_refresh_discards_unreadable_approval_results_and_keeps_other_results() {
    refresh_with_changed_approval(RefreshCase::Unreadable);
}

#[test]
fn a_registry_lock_failure_discards_only_its_own_refresh_batch() {
    mixed_registry_refresh(
        "extensions/.agent-plugins/.approvals.lock",
        "fixture-tracker",
    );
    mixed_registry_refresh("extensions/.approvals.lock", "z-extension");
}

#[test]
fn unreadable_plugin_approval_is_reported_while_extensions_continue() {
    mixed_registry_refresh(
        "extensions/.agent-plugins/fixture-tracker.json",
        "fixture-tracker",
    );
}

fn mixed_registry_refresh(damaged_path: &str, rejected_provider: &str) {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let registry = ExtensionRegistry::new(root.join("extensions"));
    let extension = refresh_package(root, "z-extension", "Z");
    install_fixture(&registry, &extension);

    let listener = fixture_listener();
    let database = root.join("workspace.sqlite3");
    let mut workspace = Workspace::open(&database).unwrap();
    let folder = root.join("fixture-tracker");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("plugin.json"), r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json","name":"fixture-tracker"}"#).unwrap();
    fs::write(folder.join("mcp.json"), r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json","mcpServers":{"tracker":{"type":"stdio","command":"node","args":["server.mjs"],"extensions":{"dev.ticketd":{"tickets":{"place":"Board"}}}}}}"#).unwrap();
    fs::write(
        folder.join("server.mjs"),
        include_str!("../../../../tests/fixtures/plugin-tickets/server.mjs"),
    )
    .unwrap();
    let plugins = registry.plugins();
    plugins
        .add(plugins.prepare(&folder).unwrap(), &workspace)
        .unwrap();
    let engine = registry.engine().unwrap();
    for (provider, config) in [
        ("fixture-tracker", json!({"places": ["docs"]})),
        (
            "z-extension",
            json!({"mode": "normal", "port": listener.local_addr().unwrap().port().to_string()}),
        ),
    ] {
        workspace
            .add_source_connection(
                &engine,
                provider,
                None,
                None,
                &config.as_object().unwrap().clone(),
            )
            .unwrap();
    }
    let clock = Arc::new(RefreshClock(AtomicU64::new(1_772_323_200)));
    let coordinator = RefreshCoordinator::new(clock.clone(), RefreshPolicy::default());
    let open = || Workspace::open(&database);
    let seed = coordinator.refresh_now(&engine, &open, None).unwrap();
    assert!(seed.failures.is_empty(), "{:?}", seed.failures);
    assert_eq!(seed.imported.len(), 2);
    let retained = workspace
        .list_tickets()
        .unwrap()
        .into_iter()
        .find(|ticket| ticket.source.as_ref().unwrap().provider != rejected_provider)
        .unwrap();

    fs::write(root.join("refresh"), "").unwrap();
    fs::write(
        root.join("extensions/.agent-plugins/plugin-data/fixture-tracker/edited"),
        "true",
    )
    .unwrap();
    clock.0.store(1_772_496_000, Ordering::Relaxed);
    let report = thread::scope(|scope| {
        let run = scope.spawn(|| coordinator.tick(&engine, &open).unwrap());
        let connection = fixture_socket(&listener, Duration::from_secs(5));
        let path = root.join(damaged_path);
        let backup = path.with_extension("backup");
        fs::rename(&path, &backup).unwrap();
        if damaged_path.ends_with(".lock") {
            fs::create_dir(&path).unwrap();
        } else {
            fs::write(&path, b"{").unwrap();
        }
        connection.shutdown(Shutdown::Write).unwrap();
        let Run::Ran(report) = run.join().unwrap() else {
            panic!("expected both connections to be due");
        };
        if damaged_path.ends_with(".lock") {
            fs::remove_dir(&path).unwrap();
        } else {
            fs::remove_file(&path).unwrap();
        }
        fs::rename(backup, path).unwrap();
        report
    });
    assert_eq!(report.updated, vec![retained.reference]);
    let [failure] = report.failures.as_slice() else {
        panic!(
            "expected a failed approval check, got {:?}",
            report.failures
        );
    };
    assert_eq!(failure.provider, rejected_provider);
    assert_eq!(failure.connection_id.as_deref(), Some(rejected_provider));
    assert_eq!(
        coordinator.tick(&engine, &open).unwrap(),
        Run::Skipped(Skip::NotDue { in_secs: 300 })
    );
}

#[test]
fn a_plugin_cannot_take_ownership_of_a_saved_extension_connection() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let provider = "prior-tracker";
    let registry = ExtensionRegistry::new(root.join("extensions"));
    let extension = root.join("prior-extension");
    package_for(&extension, provider);
    install_fixture(&registry, &extension);
    let keys = crate::keys::Keys::memory();
    let mut workspace =
        Workspace::open_with_keys(&root.join("workspace.sqlite3"), keys.clone()).unwrap();
    let saved = workspace
        .add_source_connection(
            &registry.engine().unwrap(),
            provider,
            None,
            None,
            &json!({"mode":"credential_account","fixture_key":"private-first"})
                .as_object()
                .unwrap()
                .clone(),
        )
        .unwrap()
        .source;
    let reference = crate::keys::Keys::source_references(&workspace.connection, &saved.id).unwrap()
        ["fixture_key"];
    registry.remove(provider).unwrap();

    let folder = root.join("plugin");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("plugin.json"), r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json","name":"prior-tracker"}"#).unwrap();
    fs::write(folder.join("mcp.json"), r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json","mcpServers":{"tracker":{"type":"stdio","command":"node","extensions":{"dev.ticketd":{"tickets":{"place":"Board"}}}}}}"#).unwrap();
    let plugins = registry.plugins();
    let preview = plugins.prepare(&folder).unwrap();
    let error = plugins.add(preview, &workspace).unwrap_err();
    assert!(error.to_string().contains("saved ticket source"));
    assert!(plugins.list().unwrap().is_empty());

    // Simulate a record left by the earlier approval path. Even an already
    // approved plugin must not delete another source's connection or key.
    let empty = Workspace::open(root.join("empty.sqlite3")).unwrap();
    plugins
        .add(plugins.prepare(&folder).unwrap(), &empty)
        .unwrap();
    let removal = workspace
        .preview_plugin_removal(&plugins, provider)
        .unwrap();
    workspace.remove_plugin(&plugins, &removal).unwrap();
    assert_eq!(
        workspace.source_connection(&saved.id).unwrap().config,
        saved.config
    );
    assert_eq!(keys.read(reference).unwrap(), "private-first");
}

#[test]
fn extension_partition_warnings_cannot_claim_a_desktop_lifecycle_outcome() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let registry = ExtensionRegistry::new(root.join("extensions"));
    let database = root.join("workspace.sqlite3");
    let open = || Workspace::open(&database);
    let mut workspace = open().unwrap();
    let clock = Arc::new(RefreshClock(AtomicU64::new(1_772_323_200)));
    let coordinator = RefreshCoordinator::new(clock, RefreshPolicy::default());
    let cases = [
        ("reserved", "extension_shutdown_unconfirmed", "unavailable"),
        (
            "arbitrary",
            "fixture_partition_warning",
            "fixture_partition_warning",
        ),
    ];
    for (provider, wire_code, _) in cases {
        let package = root.join(provider);
        package_for(&package, provider);
        fixture_arguments(
            &package,
            json!([
                "driver.mjs",
                "refresh-approval",
                root.join("refresh"),
                provider,
                wire_code
            ]),
        );
        install_fixture(&registry, &package);
        let engine = registry.engine().unwrap();
        workspace
            .add_source_connection(&engine, provider, None, None, &configuration("normal"))
            .unwrap();
    }
    let engine = registry.engine().unwrap();
    fs::write(root.join("refresh"), "").unwrap();
    for (provider, wire_code, desktop_code) in cases {
        let report = workspace
            .refresh_connection(&engine, provider, &RefreshOptions::default())
            .unwrap();
        let [failure] = report.failures.as_slice() else {
            panic!(
                "expected the extension partition warning, got {:?}",
                report.failures
            );
        };
        assert_eq!(failure.code, wire_code);
        let report = coordinator
            .refresh_connection_now(&engine, &open, Some(provider), None)
            .unwrap();
        let [failure] = report.failures.as_slice() else {
            panic!(
                "expected the desktop partition warning, got {:?}",
                report.failures
            );
        };
        assert_eq!(failure.scope, crate::source::FailureScope::Partition);
        assert_eq!(failure.code, desktop_code);
        assert_eq!(failure.message, format!("{provider} warning"));
    }
}

#[test]
fn manual_refresh_preserves_the_owning_hosts_shutdown_guidance() {
    refresh_with_unconfirmed_shutdown(RefreshCaller::Workspace, "unavailable");
}

#[test]
fn coordinator_manual_refresh_reports_unconfirmed_shutdown() {
    refresh_with_unconfirmed_shutdown(RefreshCaller::Coordinator, "extension_shutdown_unconfirmed");
}

#[test]
fn scheduled_refresh_reports_unconfirmed_shutdown_without_delaying_replacement() {
    refresh_with_unconfirmed_shutdown(RefreshCaller::Scheduled, "extension_shutdown_unconfirmed");
}

#[test]
fn manual_refresh_retains_an_approved_programs_idle_shutdown_failure() {
    refresh_after_unconfirmed_idle_shutdown(
        RefreshCaller::Coordinator,
        "extension_shutdown_unconfirmed",
    );
}

#[test]
fn scheduled_refresh_retains_an_approved_programs_idle_shutdown_failure() {
    refresh_after_unconfirmed_idle_shutdown(
        RefreshCaller::Scheduled,
        "extension_shutdown_unconfirmed",
    );
}

#[test]
fn workspace_refresh_keeps_the_public_code_after_an_unconfirmed_idle_shutdown() {
    refresh_after_unconfirmed_idle_shutdown(RefreshCaller::Workspace, "unavailable");
}

#[tokio::test]
async fn external_removal_reports_an_unconfirmed_idle_shutdown_without_a_refresh() {
    let scratch = tempfile::tempdir().unwrap();
    let folder = scratch.path().join("extensions");
    let registry = ExtensionRegistry::new(folder.clone());
    install_fixture(&registry, &fixture_folder());
    let engine = registry.engine().unwrap();
    let database = scratch.path().join("workspace.sqlite3");
    let open = || Workspace::open(&database);
    let mut workspace = open().unwrap();
    workspace
        .add_source_connection(&engine, "scripted", None, None, &configuration("normal"))
        .unwrap();
    let clock = Arc::new(RefreshClock(AtomicU64::new(1_772_323_200)));
    let coordinator = RefreshCoordinator::new(clock, RefreshPolicy::default());
    let seed = coordinator.refresh_now(&engine, &open, None).unwrap();
    assert!(seed.failures.is_empty(), "{:?}", seed.failures);
    assert!(!seed.imported.is_empty());
    let before = open().unwrap().source_statuses().unwrap();
    registry.set_host_limits(Limits {
        retire: Duration::ZERO,
        ..Limits::default()
    });
    retire_extension_process(&folder, None);

    let notices = tokio::time::timeout(Duration::from_secs(5), registry.next_shutdown_notices())
        .await
        .expect("the idle host should warn without a refresh or a registry read")
        .expect("the host is running");
    let [notice] = notices.as_slice() else {
        panic!("expected one host notice, got {notices:?}");
    };
    assert_eq!(notice.desktop_code(), "extension_shutdown_unconfirmed");
    assert!(notice.to_string().contains("scripted"), "{notice}");
    assert!(
        notice.to_string().contains("Quit and restart ticketd"),
        "{notice}"
    );
    assert!(registry.list().unwrap().is_empty());
    assert!(matches!(
        coordinator
            .tick(&registry.engine().unwrap(), &open)
            .unwrap(),
        Run::Skipped(Skip::NotDue { .. })
    ));
    assert_eq!(open().unwrap().source_statuses().unwrap(), before);
    assert!(
        tokio::time::timeout(Duration::from_millis(100), registry.next_shutdown_notices())
            .await
            .is_err()
    );
}

fn refresh_after_unconfirmed_idle_shutdown(caller: RefreshCaller, expected_code: &str) {
    let scratch = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(scratch.path().join("extensions"));
    install_fixture(&registry, &fixture_folder());
    let engine = registry.engine().unwrap();
    let database = scratch.path().join("workspace.sqlite3");
    let open = || Workspace::open(&database);
    let mut workspace = open().unwrap();
    workspace
        .add_source_connection(&engine, "scripted", None, None, &configuration("normal"))
        .unwrap();
    let clock = Arc::new(RefreshClock(AtomicU64::new(1_772_323_200)));
    let coordinator = RefreshCoordinator::new(clock.clone(), RefreshPolicy::default());
    let seed = coordinator.refresh_now(&engine, &open, None).unwrap();
    assert!(seed.failures.is_empty(), "{:?}", seed.failures);
    assert!(!seed.imported.is_empty());
    clock.0.store(1_772_496_000, Ordering::Relaxed);

    let listener = fixture_listener();
    let mut lifetime = configuration("lifetime");
    lifetime.insert(
        "port".into(),
        listener.local_addr().unwrap().port().to_string().into(),
    );
    registry.set_host_limits(Limits {
        idle: Duration::ZERO,
        retire: Duration::ZERO,
        ..Limits::default()
    });
    engine
        .for_connection("scripted", "scripted", &lifetime)
        .check_connection("scripted", &lifetime)
        .unwrap();
    assert_fixture_closed(fixture_socket(&listener, Duration::from_secs(5)));
    assert_eq!(registry.list().unwrap().len(), 1);

    let report = match caller {
        RefreshCaller::Workspace => workspace
            .refresh_connection(&engine, "scripted", &RefreshOptions::default())
            .unwrap(),
        RefreshCaller::Coordinator => coordinator
            .refresh_connection_now(&engine, &open, Some("scripted"), None)
            .unwrap(),
        RefreshCaller::Scheduled => {
            let Run::Ran(report) = coordinator.tick(&engine, &open).unwrap() else {
                panic!("the seeded refresh should be due");
            };
            report
        }
    };

    assert_eq!(report.failures.len(), 1 + seed.imported.len());
    for failure in report.failures {
        assert_eq!(failure.code, expected_code, "{failure:?}");
        assert!(
            failure.message.contains("Quit and restart ticketd"),
            "{failure:?}"
        );
        assert!(
            !failure.message.contains("removed or replaced"),
            "{failure:?}"
        );
    }
    let reopened = open().unwrap();
    assert_eq!(
        reopened.source_statuses().unwrap()[0]
            .error
            .as_ref()
            .unwrap()
            .code,
        "unavailable"
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RefreshCaller {
    Workspace,
    Coordinator,
    Scheduled,
}

fn refresh_with_unconfirmed_shutdown(caller: RefreshCaller, code: &str) {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let folder = root.join("extensions");
    let registry = ExtensionRegistry::new(folder.clone());
    let original = root.join("A");
    let replacement = root.join("B");
    let pause_discovery = root.join("pause-discovery");
    for package in [&original, &replacement] {
        package_for(package, "scripted");
    }
    fixture_arguments(
        &original,
        json!(["driver.mjs", "hold-discovery", pause_discovery]),
    );
    fixture_arguments(
        &replacement,
        json!([
            "driver.mjs",
            "hold-discovery",
            root.join("resume-replacement")
        ]),
    );
    install_fixture(&registry, &original);
    let listener = fixture_listener();
    let mut config = configuration("retire_cooperative");
    config.insert(
        "port".into(),
        listener.local_addr().unwrap().port().to_string().into(),
    );
    let engine = registry.engine().unwrap();
    let database = root.join("workspace.sqlite3");
    let mut workspace = Workspace::open(&database).unwrap();
    workspace
        .add_source_connection(&engine, "scripted", None, None, &config)
        .unwrap();
    let clock = Arc::new(RefreshClock(AtomicU64::new(1_772_323_200))); // 2026-03-01 UTC
    let coordinator = RefreshCoordinator::new(clock.clone(), RefreshPolicy::default());
    let open = || Workspace::open(&database);
    let statuses = || open().unwrap().source_statuses().unwrap();
    let neighbor = if caller == RefreshCaller::Scheduled {
        let package = refresh_package(root, "other", "Z");
        install_fixture(&registry, &package);
        let socket = fixture_listener();
        let mut config = configuration("normal");
        config.insert(
            "port".into(),
            socket.local_addr().unwrap().port().to_string().into(),
        );
        let engine = registry.engine().unwrap();
        workspace
            .add_source_connection(&engine, "other", None, None, &config)
            .unwrap();
        let seed = coordinator.refresh_now(&engine, &open, None).unwrap();
        assert!(seed.failures.is_empty(), "{:?}", seed.failures);
        assert_eq!(seed.imported.len(), 3);
        fs::write(root.join("refresh"), "").unwrap();
        clock.0.store(1_772_496_000, Ordering::Relaxed); // 2026-03-03 UTC
        Some(socket)
    } else {
        None
    };
    let before = statuses();
    let engine = registry.engine().unwrap();
    fs::write(pause_discovery, "").unwrap();

    let report = thread::scope(|scope| {
        let refresh = scope.spawn(|| match caller {
            RefreshCaller::Workspace => workspace
                .refresh_connection(&engine, "scripted", &RefreshOptions::default())
                .unwrap(),
            RefreshCaller::Coordinator => coordinator
                .refresh_connection_now(&engine, &open, Some("scripted"), None)
                .unwrap(),
            RefreshCaller::Scheduled => {
                let Run::Ran(report) = coordinator.tick(&engine, &open).unwrap() else {
                    panic!("the seeded refresh should be due");
                };
                report
            }
        });
        let _page = fixture_socket(&listener, Duration::from_secs(10));
        registry.set_host_limits(Limits {
            retire: Duration::ZERO,
            ..Limits::default()
        });
        replace_extension_process(&folder, &replacement);
        if let Some(neighbor) = &neighbor {
            let connection = fixture_socket(neighbor, Duration::from_secs(5));
            connection.shutdown(Shutdown::Write).unwrap();
        }
        refresh.join().unwrap()
    });

    let [failure] = report.failures.as_slice() else {
        panic!("expected one transient failure, got {:?}", report.failures);
    };
    assert_eq!(failure.code, code);
    assert!(
        failure.message.contains("was removed or replaced"),
        "{failure:?}"
    );
    assert!(
        failure.message.contains("Quit and restart ticketd"),
        "{failure:?}"
    );
    assert!(report.imported.is_empty());
    if caller == RefreshCaller::Scheduled {
        let workspace = open().unwrap();
        let [updated] = report.updated.as_slice() else {
            panic!(
                "expected the unrelated provider to update, got {:?}",
                report.updated
            );
        };
        assert_eq!(workspace.show_ticket(updated).unwrap().title, "Z updated");
        let scripted = |statuses: Vec<crate::source::SourceStatus>| {
            statuses
                .into_iter()
                .find(|status| status.provider == "scripted")
        };
        assert_eq!(scripted(statuses()), scripted(before));
        let Run::Ran(next) = coordinator
            .tick(&registry.engine().unwrap(), &open)
            .unwrap()
        else {
            panic!("the replacement should be eligible immediately");
        };
        assert!(next.failures.is_empty(), "{:?}", next.failures);
    } else {
        assert_eq!(statuses(), before);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RefreshCase {
    Manual,
    Newer,
    Scheduled,
    Unreadable,
}

fn refresh_with_changed_approval(case: RefreshCase) {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let registry = ExtensionRegistry::new(root.join("extensions"));
    let first = refresh_package(root, "fixture", "A");
    let other = refresh_package(root, "other", "Z");
    install_fixture(&registry, &first);
    install_fixture(&registry, &other);
    let listener = fixture_listener();

    let database = root.join("workspace.sqlite3");
    let mut workspace = Workspace::open(&database).unwrap();
    let engine = registry.engine().unwrap();
    for (provider, config) in [
        ("fixture", configuration("normal")),
        (
            "other",
            json!({
                "mode": "normal",
                "port": listener.local_addr().unwrap().port().to_string(),
            })
            .as_object()
            .unwrap()
            .clone(),
        ),
    ] {
        workspace
            .add_source_connection(&engine, provider, Some(provider), None, &config)
            .unwrap();
    }
    // The coordinator staggers a cold start. Seed both connections together
    // so that both will be due on the later scheduled tick.
    let clock = Arc::new(RefreshClock(AtomicU64::new(1_772_323_200))); // 2026-03-01 UTC
    let coordinator = RefreshCoordinator::new(clock.clone(), RefreshPolicy::default());
    let seed = coordinator
        .refresh_now(&engine, &|| Workspace::open(&database), None)
        .unwrap();
    assert!(seed.failures.is_empty(), "{:?}", seed.failures);
    assert_eq!(seed.imported.len(), 2);
    assert!(workspace.workspace_events_after(0, 100).unwrap().is_empty());
    let cursor = workspace.workspace_event_head().unwrap();
    assert_eq!(cursor, 2);
    let statuses = || {
        Workspace::open(&database)
            .unwrap()
            .source_statuses()
            .unwrap()
            .into_iter()
            .find(|status| status.provider == "fixture")
            .unwrap()
    };
    let initial_status = statuses();
    let tickets = workspace.list_tickets().unwrap();
    let ticket_at = |provider| {
        tickets
            .iter()
            .find(|ticket| ticket.source.as_ref().unwrap().provider == provider)
            .unwrap()
    };
    let first_ticket = ticket_at("fixture");
    let other_ticket = ticket_at("other");
    drop(workspace);

    fs::write(root.join("refresh"), "").unwrap();
    clock.0.store(1_772_496_000, Ordering::Relaxed); // 2026-03-03 UTC
    let mut accepted_status = initial_status;
    let mut accepted_ticket_source = first_ticket.source.clone();
    let report = thread::scope(|scope| {
        let run = scope.spawn(|| {
            let open = || Workspace::open(&database);
            if matches!(case, RefreshCase::Scheduled | RefreshCase::Unreadable) {
                let Run::Ran(report) = coordinator.tick(&engine, &open).unwrap() else {
                    panic!("the seeded refresh should be due");
                };
                report
            } else {
                coordinator.refresh_now(&engine, &open, None).unwrap()
            }
        });
        // Conversation reads start after all discovery batches have been gathered.
        let connection = fixture_socket(&listener, Duration::from_secs(5));
        let replacement = || refresh_package(root, "fixture", "B");
        match case {
            RefreshCase::Manual | RefreshCase::Newer => install_fixture(&registry, &replacement()),
            RefreshCase::Scheduled => {
                replace_extension_process(&root.join("extensions"), &replacement())
            }
            RefreshCase::Unreadable => {
                let mut damaged = tempfile::NamedTempFile::new_in(root.join("extensions")).unwrap();
                std::io::Write::write_all(&mut damaged, b"invalid record").unwrap();
                // Windows refuses to replace the record while the refresh reads it.
                let deadline = Instant::now() + Duration::from_secs(5);
                while let Err(refused) = damaged.persist(root.join("extensions/fixture.json")) {
                    assert!(
                        cfg!(windows)
                            && refused.error.kind() == std::io::ErrorKind::PermissionDenied
                            && Instant::now() < deadline,
                        "{refused}"
                    );
                    damaged = refused.file;
                    thread::sleep(Duration::from_millis(10));
                }
            }
        }
        if case == RefreshCase::Newer {
            let mut workspace = Workspace::open(&database).unwrap();
            let new = workspace
                .refresh_connection(
                    &registry.engine().unwrap(),
                    "fixture",
                    &RefreshOptions {
                        ticket: None,
                        now: Some("2026-03-04T00:00:00Z".into()),
                    },
                )
                .unwrap();
            assert_eq!(new.updated, std::slice::from_ref(&first_ticket.reference));
            assert_eq!(workspace.workspace_event_head().unwrap(), cursor + 1);
            accepted_status = statuses();
            assert_eq!(accepted_status.last_checked_tickets, Some(1));
            assert!(
                accepted_status
                    .partial_message
                    .as_deref()
                    .unwrap_or_default()
                    .contains("B warning"),
                "{accepted_status:?}"
            );
            assert!(
                accepted_status
                    .last_refreshed_at
                    .as_deref()
                    .unwrap_or_default()
                    .starts_with("2026-03-04")
            );
            accepted_ticket_source = workspace
                .show_ticket(&first_ticket.reference)
                .unwrap()
                .source;
        }
        connection.shutdown(Shutdown::Write).unwrap();
        run.join().unwrap()
    });
    let reopened = Workspace::open(&database).unwrap();
    let expected_cursor = cursor + i64::from(case == RefreshCase::Newer);
    assert_eq!(
        reopened.workspace_event_head().unwrap(),
        expected_cursor + 1
    );
    let events = reopened
        .workspace_events_after(expected_cursor, 10)
        .unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].ticket_id, other_ticket.id);
    assert_eq!(
        report.updated.as_slice(),
        std::slice::from_ref(&other_ticket.reference)
    );
    assert!(report.imported.is_empty());
    if case == RefreshCase::Unreadable {
        let [failure] = report.failures.as_slice() else {
            panic!(
                "expected the approval read failure, got {:?}",
                report.failures
            );
        };
        assert_eq!(failure.provider, "fixture");
        assert_eq!(failure.connection_id.as_deref(), Some("fixture"));
        assert!(
            failure
                .message
                .contains("confirm the source extension’s approval")
        );
        assert_eq!(
            coordinator
                .tick(&engine, &|| Workspace::open(&database))
                .unwrap(),
            Run::Skipped(Skip::NotDue { in_secs: 300 })
        );
    } else if case == RefreshCase::Scheduled {
        assert!(report.failures.is_empty(), "{:?}", report.failures);
    } else {
        let [failure] = report.failures.as_slice() else {
            panic!(
                "expected an explanation for the discarded refresh, got {:?}",
                report.failures
            );
        };
        assert_eq!(failure.provider, "fixture");
        assert_eq!(failure.connection_id.as_deref(), Some("fixture"));
        assert!(failure.message.contains("removed or replaced"));
        assert_eq!(failure.code, "extension_approval_retired");
    }
    assert_eq!(reopened.list_tickets().unwrap().len(), 2);
    let current = reopened.show_ticket(&first_ticket.reference).unwrap();
    assert_eq!(
        current.title,
        if case == RefreshCase::Newer {
            "B updated"
        } else {
            "A fixture"
        }
    );
    assert_eq!(current.source, accepted_ticket_source);
    assert_eq!(statuses(), accepted_status);
    assert_eq!(
        reopened.show_ticket(&other_ticket.reference).unwrap().title,
        "Z updated"
    );
    if case == RefreshCase::Scheduled {
        let Run::Ran(next) = coordinator
            .tick(&registry.engine().unwrap(), &|| Workspace::open(&database))
            .unwrap()
        else {
            panic!("a new approval must still be eligible after the old batch was discarded");
        };
        assert_eq!(next.updated, std::slice::from_ref(&first_ticket.reference));
    }
}
