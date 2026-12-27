use std::{
    fs,
    net::Shutdown,
    sync::atomic::{AtomicU64, Ordering},
};

use crate::{
    Workspace,
    source::{Clock, RefreshCoordinator, RefreshPolicy, Run, Skip},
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
    refresh_with_changed_approval(false, |registry, root| {
        install_fixture(registry, &refresh_package(root, "fixture", "B"));
    });
}

#[test]
fn scheduled_refresh_discards_unreadable_approval_results_and_keeps_other_results() {
    refresh_with_changed_approval(true, |_, root| {
        fs::write(root.join("extensions/fixture.json"), "invalid record").unwrap();
    });
}

fn refresh_with_changed_approval(scheduled: bool, change: impl FnOnce(&ExtensionRegistry, &Path)) {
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
    let report = thread::scope(|scope| {
        let run = scope.spawn(|| {
            let open = || Workspace::open(&database);
            if scheduled {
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
        change(&registry, root);
        connection.shutdown(Shutdown::Write).unwrap();
        run.join().unwrap()
    });
    let reopened = Workspace::open(&database).unwrap();
    assert_eq!(reopened.workspace_event_head().unwrap(), 3);
    let events = reopened.workspace_events_after(cursor, 10).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].ticket_id, other_ticket.id);
    assert_eq!(
        report.updated.as_slice(),
        std::slice::from_ref(&other_ticket.reference)
    );
    assert!(report.imported.is_empty());
    if scheduled {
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
    }
    assert_eq!(reopened.list_tickets().unwrap().len(), 2);
    let current = reopened.show_ticket(&first_ticket.reference).unwrap();
    assert_eq!(current.title, "A fixture");
    assert_eq!(current.source, first_ticket.source);
    assert_eq!(statuses(), initial_status);
    assert_eq!(
        reopened.show_ticket(&other_ticket.reference).unwrap().title,
        "Z updated"
    );
}
