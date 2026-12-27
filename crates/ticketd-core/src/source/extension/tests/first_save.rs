use crate::{Error, Workspace};

use super::{ExtensionRegistry, SourceError, configuration, install_fixture, package_for};

const PROVIDER: &str = "scripted";
const FIXTURE_NAME: &str = "Scripted source";

#[test]
fn a_completed_first_save_cannot_commit_under_a_removed_approval() {
    let scratch = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(scratch.path().join("extensions"));
    let package = scratch.path().join("a");
    package_for(&package, PROVIDER);
    install_fixture(&registry, &package);
    let engine = registry.engine().unwrap();
    let database = scratch.path().join("workspace.sqlite3");
    let workspace = Workspace::open(&database).unwrap();
    let config = configuration("valid");

    // All discovery pages have returned through the real connector before retirement.
    let prepared = workspace
        .prepare_source_write(&engine, PROVIDER, PROVIDER, None, &config)
        .unwrap();
    assert!(prepared.preview.complete);
    assert_eq!(prepared.preview.matched, 2);
    registry.remove(PROVIDER).unwrap();

    let outcome = workspace.persist_source(Some(FIXTURE_NAME), None, prepared);
    assert_retired(outcome);
    drop(workspace);
    let reopened = Workspace::open(&database).unwrap();
    assert!(reopened.saved_sources().unwrap().is_empty());
    let presentation = reopened.unavailable_source_description(PROVIDER).unwrap();
    assert_eq!(presentation.descriptor.name, PROVIDER);
}

#[test]
fn removing_an_extension_during_the_initial_page_preserves_the_saved_connection() {
    retirement_during_first_save("initial", true);
}

#[test]
fn replacing_an_extension_during_its_only_page_rejects_the_save() {
    retirement_during_first_save("only", false);
}

#[test]
fn replacing_an_extension_during_its_final_page_rejects_the_save() {
    retirement_during_first_save("final", false);
}

fn retirement_during_first_save(hold_page: &str, local_removal: bool) {
    use super::{fixture_listener, fixture_socket, replace_extension_process};
    use std::{thread, time::Duration};

    const NEIGHBOR: &str = "neighbor";
    const REPLACEMENT_NAME: &str = "Replacement source";
    let scratch = tempfile::tempdir().unwrap();
    let folder = scratch.path().join("extensions");
    let registry = ExtensionRegistry::new(folder.clone());
    let original = scratch.path().join("a");
    let replacement = scratch.path().join("b");
    let neighbor = scratch.path().join("z");
    package_for(&original, PROVIDER);
    package_for(&replacement, PROVIDER);
    package_for(&neighbor, NEIGHBOR);
    let driver = replacement.join("driver.mjs");
    let updated = std::fs::read_to_string(&driver)
        .unwrap()
        .replace(FIXTURE_NAME, REPLACEMENT_NAME)
        .replace(
            "\"retire_cooperative\"",
            "\"replacement_retire_cooperative\"",
        )
        .replace("\"octo\"", "\"replacement-account\"");
    std::fs::write(driver, updated).unwrap();
    install_fixture(&registry, &original);
    install_fixture(&registry, &neighbor);

    let engine = registry.engine().unwrap();
    let database = scratch.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&database).unwrap();
    let config = configuration("session");
    if local_removal {
        workspace
            .add_source_connection(&engine, PROVIDER, None, None, &config)
            .unwrap();
    }
    let neighbor = workspace
        .add_source_connection(&engine, NEIGHBOR, None, None, &config)
        .unwrap();
    let neighbor_engine = engine.for_connection(NEIGHBOR, &neighbor.source.id, &config);
    let neighbor_before = neighbor_engine.check_connection(NEIGHBOR, &config).unwrap();
    let saved = workspace.saved_sources().unwrap();

    let expected = workspace.next_source_connection_id(PROVIDER).unwrap();
    let mut adding_workspace = Workspace::open(&database).unwrap();
    let listener = fixture_listener();
    let blocked = blocked_discovery(&listener, hold_page);
    thread::scope(|scope| {
        let adding = scope.spawn(|| {
            adding_workspace.add_source_connection(
                &engine,
                PROVIDER,
                Some(&expected),
                None,
                &blocked,
            )
        });
        let _page = fixture_socket(&listener, Duration::from_secs(15));

        // The discovery call can wait while another Workspace writer commits.
        workspace
            .create_ticket("Unrelated Workspace write")
            .unwrap();
        if local_removal {
            registry.remove(PROVIDER).unwrap();
        } else {
            replace_extension_process(&folder, &replacement);
        }
        assert_retired(adding.join().unwrap());
    });

    drop(adding_workspace);
    drop(workspace);
    let mut reopened = Workspace::open(&database).unwrap();
    assert_eq!(reopened.saved_sources().unwrap(), saved);
    let presentation = reopened.unavailable_source_description(PROVIDER).unwrap();
    assert_eq!(
        presentation.descriptor.name,
        if local_removal {
            FIXTURE_NAME
        } else {
            PROVIDER
        }
    );
    assert_eq!(
        neighbor_engine.check_connection(NEIGHBOR, &config).unwrap(),
        neighbor_before
    );

    if local_removal {
        install_fixture(&registry, &replacement);
    }
    let retry = reopened
        .add_source_connection(
            &registry.engine().unwrap(),
            PROVIDER,
            Some(&expected),
            None,
            &blocked,
        )
        .unwrap();
    assert_eq!(retry.source.name, REPLACEMENT_NAME);
    assert_eq!(retry.preview.account, "replacement-account");
    drop(reopened);
    let saved = Workspace::open(&database).unwrap().saved_sources().unwrap();
    assert!(saved.contains(&retry.source));
}

fn assert_retired(outcome: Result<crate::source::SaveOutcome, Error>) {
    assert!(
        matches!(&outcome, Err(Error::Source(SourceError::NotSent(message)))
            if message.contains("removed or replaced") && message.contains("retry")),
        "{outcome:?}"
    );
}

#[test]
fn a_competing_first_save_keeps_its_connection_and_account_binding() {
    let scratch = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(scratch.path().join("extensions"));
    install_fixture(&registry, &super::fixture_folder());
    let engine = registry.engine().unwrap();
    let database = scratch.path().join("workspace.sqlite3");
    let workspace = Workspace::open(&database).unwrap();
    let config = configuration("valid");
    let prepared = workspace
        .prepare_source_write(&engine, PROVIDER, PROVIDER, None, &config)
        .unwrap();

    let mut competitor = Workspace::open(&database).unwrap();
    let winner = competitor
        .add_source_connection(&engine, PROVIDER, Some(PROVIDER), Some("Winner"), &config)
        .unwrap();
    let stale = workspace
        .persist_source(Some(FIXTURE_NAME), None, prepared)
        .unwrap_err();
    assert!(
        stale.to_string().contains("another connection was added"),
        "{stale}"
    );
    let duplicate = competitor
        .add_source_connection(&engine, PROVIDER, None, None, &config)
        .unwrap_err();
    assert!(
        duplicate.to_string().contains("already connected"),
        "{duplicate}"
    );
    let saved = Workspace::open(&database).unwrap().saved_sources().unwrap();
    assert_eq!(saved, [winner.source]);
}

#[test]
fn canceling_a_waiting_first_save_leaves_the_connection_available_for_retry() {
    use super::{fixture_listener, fixture_socket};
    use crate::source::RefreshControl;
    use std::{thread, time::Duration};

    let scratch = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(scratch.path().join("extensions"));
    install_fixture(&registry, &super::fixture_folder());
    let control = RefreshControl::default();
    let engine = registry
        .engine()
        .unwrap()
        .with_refresh_control(control.clone());
    let database = scratch.path().join("workspace.sqlite3");
    // Complete the initial Workspace migration before waiting for discovery.
    let mut workspace = Workspace::open(&database).unwrap();
    let listener = fixture_listener();
    let blocked = blocked_discovery(&listener, "only");
    thread::scope(|scope| {
        let adding = scope.spawn(|| {
            workspace.add_source_connection(&engine, PROVIDER, Some(PROVIDER), None, &blocked)
        });
        let _page = fixture_socket(&listener, Duration::from_secs(15));
        control.cancel();

        let canceled = adding.join().unwrap();
        assert!(
            matches!(canceled, Err(Error::Source(SourceError::RefreshCanceled))),
            "{canceled:?}"
        );
    });

    drop(workspace);
    let mut reopened = Workspace::open(&database).unwrap();
    assert!(reopened.saved_sources().unwrap().is_empty());
    let presentation = reopened.unavailable_source_description(PROVIDER).unwrap();
    assert_eq!(presentation.descriptor.name, PROVIDER);
    let retry = reopened
        .add_source_connection(
            &registry.engine().unwrap(),
            PROVIDER,
            Some(PROVIDER),
            None,
            &configuration("valid"),
        )
        .unwrap();
    assert_eq!(retry.source.id, PROVIDER);
}

fn blocked_discovery(listener: &std::net::TcpListener, page: &str) -> crate::source::ConfigValues {
    serde_json::json!({
        "mode": "retire_cooperative",
        "port": listener.local_addr().unwrap().port().to_string(),
        "hold_page": page,
    })
    .as_object()
    .unwrap()
    .clone()
}
