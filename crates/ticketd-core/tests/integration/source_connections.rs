use crate::support::fake_source;

use std::path::Path;

use rusqlite::Connection;
use ticketd_core::source::{
    Clock, Engine, PublicationError, PublishOptions, RefreshCoordinator, RefreshOptions,
    RefreshPolicy, Resolution, ResolveOptions, Run, VerifiedGithubLogin,
};
use ticketd_core::{self, Status, SyncKind, SyncRecord, TicketPatch, Workspace};

const LOCAL_NAME: &str = "connection-backup-sentinel-5d53837c";
const CREDENTIAL_REF: &str = "a7b37ef9-2b34-4567-b879-3eb4acff93d3";

#[test]
fn migrates_the_predecessor_and_keeps_publication_and_recovery_evidence() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("workspace.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 92).unwrap();
    let old = Connection::open(&path).unwrap();
    old.execute_batch(
        "INSERT INTO tickets (id, reference, title, status) VALUES
             ('source-ticket', 'T-QZ1', 'Cached title', 'Todo'),
             ('pending-ticket', 'T-QZ2', 'Title to send', 'Todo');
         INSERT INTO source_configurations
             (provider, configuration, account, contract_version, saved_at, derived_configuration, revision)
             VALUES ('github', '{\"repositories\":[\"work/fixtures\"]}', 'first-account', 1,
                     '2026-01-01T00:00:00Z', NULL, 'old-revision');
         INSERT INTO external_identities (ticket_id, provider, external_id, locator, display, url, origin, partition)
             VALUES ('source-ticket', 'github', '123', 'work/fixtures#1', 'work/fixtures#1',
                     'https://github.com/work/fixtures/issues/1', 'imported', 'work/fixtures');
         INSERT INTO external_ownership (ticket_id, authority) VALUES ('source-ticket', 'external');
         INSERT INTO source_sync (ticket_id, state_category, last_error_code, last_error_message)
             VALUES ('source-ticket', 'open', 'unauthenticated', 'The earlier refresh failed');
         INSERT INTO source_status (provider, last_attempt_at, error_code, error_message, last_checked_tickets)
             VALUES ('github', '2026-01-02T00:00:00Z', 'unauthenticated', 'The earlier refresh failed', 1);
         INSERT INTO publication_attempts
             (id, ticket_id, provider, destination, title, body, status, started_at, lease_expires_at, updated_at, failure_code)
             VALUES ('pending-attempt', 'pending-ticket', 'github', 'work/fixtures', 'Title to send',
                     'Exact payload', 'unresolved', '2026-01-02T00:00:00Z', '2026-01-02T00:00:01Z',
                     '2026-01-02T00:00:01Z', 'unavailable');",
    ).unwrap();
    drop(old);

    let mut workspace = Workspace::open(&path).unwrap();
    assert!(workspace.saved_sources().unwrap().is_empty());
    assert_eq!(
        workspace.github_repositories().unwrap()[0].rule.repository,
        "github.com/work/fixtures"
    );
    let ticket = workspace.show_ticket("T-QZ1").unwrap();
    let source = ticket.source.unwrap();
    assert_eq!(ticket.title, "Cached title");
    assert_eq!(source.id, "123");
    assert_eq!(source.last_error.unwrap().code, "unauthenticated");
    assert_eq!(
        workspace.source_statuses().unwrap()[0].last_checked_tickets,
        None
    );
    let notices = workspace
        .reconcile_github_migration(|host, login| {
            assert_eq!(host, "github.com");
            assert!(login.is_none());
            Some(VerifiedGithubLogin {
                login: "first-account".into(),
                account_id: Some("id:1".into()),
            })
        })
        .unwrap();
    assert!(notices.is_empty());
    assert_eq!(
        workspace.source_statuses().unwrap()[0].last_checked_tickets,
        Some(1)
    );
    let pending = workspace.publication_attempts("T-QZ2").unwrap().remove(0);
    assert_eq!(pending.id, "pending-attempt");
    assert_eq!(pending.destination, "work/fixtures");
    assert_eq!(pending.body, "Exact payload");

    let recovery = std::fs::read_dir(folder.path())
        .unwrap()
        .map(Result::unwrap)
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .contains(".pre-migration-")
        })
        .unwrap()
        .path();
    let raw = Connection::open(recovery).unwrap();
    let format: i64 = raw
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(format, 92);
    let account: String = raw
        .query_row("SELECT account FROM source_configurations", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(account, "first-account");
    drop(raw);
    drop(workspace);
    assert_portable_boundary(&path, folder.path());
}

#[allow(clippy::unwrap_used)] // A broken fixture should fail this test immediately.
fn assert_portable_boundary(path: &Path, folder: &Path) {
    let backup = folder.join("portable.sqlite3");
    // An opaque reference from an OS user vault. No real keychain item is needed
    // to prove the portable boundaries and same-device restore behavior.
    let mut workspace = Workspace::open(path).unwrap();
    let mut engine = Engine::new();
    engine
        .register(Box::new(fake_source::FakeSource::default()))
        .unwrap();
    let settings =
        serde_json::from_value(serde_json::json!({"repositories": ["work/fixture"]})).unwrap();
    let source = workspace
        .add_source_connection(&engine, "fake", None, Some(LOCAL_NAME), &settings)
        .unwrap()
        .source;
    let connection = Connection::open(path).unwrap();
    connection.execute(
        "INSERT INTO source_secret_references (connection_id, field, reference) VALUES (?1, 'test_credential', ?2)",
        rusqlite::params![source.id, CREDENTIAL_REF],
    ).unwrap();
    const RETRY_AFTER: &str = "2099-01-01T00:00:00.000Z";
    connection
        .execute(
            "UPDATE github_repository_status SET retry_after = ?1",
            [RETRY_AFTER],
        )
        .unwrap();
    drop(connection);
    let export = workspace.export().unwrap().to_string();
    assert!(!export.contains(LOCAL_NAME));
    assert!(!export.contains(CREDENTIAL_REF));
    let issue = workspace.show_ticket("T-QZ1").unwrap();
    let synced = workspace
        .export_sync_record(SyncKind::Ticket, &issue.id)
        .unwrap()
        .to_markdown();
    assert!(!synced.contains(CREDENTIAL_REF));
    workspace.backup(&backup).unwrap();
    let bytes = std::fs::read(&backup).unwrap();
    for sentinel in [LOCAL_NAME, CREDENTIAL_REF] {
        assert!(
            !bytes
                .windows(sentinel.len())
                .any(|part| part == sentinel.as_bytes())
        );
    }
    let raw = Connection::open(&backup).unwrap();
    let connected: u32 = raw
        .query_row("SELECT COUNT(*) FROM source_connections", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(connected, 0);
    let bound: u32 = raw
        .query_row("SELECT COUNT(*) FROM publication_connections", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(bound, 0);
    let legacy_statuses: u32 = raw
        .query_row("SELECT COUNT(*) FROM source_status", [], |row| row.get(0))
        .unwrap();
    assert_eq!(legacy_statuses, 0);
    drop(raw);
    assert_eq!(
        workspace
            .source_statuses()
            .unwrap()
            .into_iter()
            .find(|status| status.provider == "github")
            .unwrap()
            .error
            .as_ref()
            .unwrap()
            .code,
        "unauthenticated"
    );
    assert_eq!(
        workspace.source_connection("fake").unwrap().name,
        LOCAL_NAME
    );
    drop(workspace);

    let other = folder.join("other.sqlite3");
    Workspace::restore(&other, &backup).unwrap();
    let mut restored = Workspace::open(&other).unwrap();
    assert!(restored.saved_sources().unwrap().is_empty());
    assert!(restored.source_statuses().unwrap()[0].error.is_none());
    assert_eq!(restored.source_hold_until().unwrap(), None);
    let ticket = restored.show_ticket("T-QZ1").unwrap();
    assert_eq!(
        ticket.source.unwrap().unavailable.unwrap().code,
        "not_configured"
    );
    let review = restored
        .review_publication(&Engine::new(), "T-QZ2", false)
        .unwrap();
    assert_eq!(review.attempt.id, "pending-attempt");
    assert!(review.connection_id.is_none());
    assert!(review.actions.iter().all(|action| !action.available));
    let failure = restored
        .refresh_sources(
            &Engine::builtin(),
            &RefreshOptions {
                ticket: Some("T-QZ1".into()),
                now: None,
            },
        )
        .unwrap();
    assert_eq!(failure.failures[0].code, "not_configured");
    assert!(
        failure.failures[0]
            .message
            .ends_with("connect it in Settings › Ticket sources"),
        "{}",
        failure.failures[0].message
    );

    Workspace::restore(path, &backup).unwrap();
    let same = Workspace::open(path).unwrap();
    assert_eq!(same.source_connection("fake").unwrap().name, LOCAL_NAME);
    assert_eq!(
        same.source_statuses()
            .unwrap()
            .into_iter()
            .find(|status| status.provider == "github")
            .unwrap()
            .retry_after
            .as_deref(),
        Some(RETRY_AFTER)
    );
    assert_eq!(
        same.source_connection("fake").unwrap().secret_fields,
        ["test_credential"]
    );
    assert_eq!(
        same.publication_attempts("T-QZ2").unwrap()[0].id,
        "pending-attempt"
    );
}

#[test]
fn a_provider_account_id_deduplicates_different_display_names() {
    let remote = fake_source::FakeSource::default();
    {
        let mut remote = remote.0.lock().unwrap();
        remote.account_from_assignee = true;
        remote.account_id = Some("stable-account-1".into());
    }
    let mut engine = Engine::new();
    engine.register(Box::new(remote.clone())).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
    let alice = values("alice", "owner/repository");
    let renamed = values("alice-renamed", "owner/repository");
    workspace
        .add_source_connection(&engine, "fake", None, None, &alice)
        .unwrap();

    let duplicate = workspace
        .add_source_connection(&engine, "fake", None, None, &renamed)
        .unwrap_err();
    assert!(duplicate.to_string().contains("already connected"));
    let updated = workspace
        .update_source_connection(&engine, "fake", &renamed)
        .unwrap();
    assert_eq!(updated.source.account, "alice-renamed");
    assert_eq!(workspace.saved_sources().unwrap().len(), 1);
}

#[test]
fn a_settings_edit_refuses_to_overwrite_a_newer_configuration() {
    let mut engine = Engine::new();
    engine
        .register(Box::new(fake_source::FakeSource::default()))
        .unwrap();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let original = values("octo", "owner/original");
    workspace
        .add_source_connection(&engine, "fake", None, None, &original)
        .unwrap();
    let concurrent = values("octo", "owner/concurrent");
    let refusal = workspace
        .edit_source_connection(&engine, "fake", |saved| {
            assert_eq!(saved.config, original);
            Workspace::open(&path)
                .unwrap()
                .update_source_connection(&engine, "fake", &concurrent)
                .unwrap();
            Ok(saved.config.clone())
        })
        .unwrap_err();
    assert!(refusal.to_string().contains("changed"));
    assert_eq!(
        workspace.source_connection("fake").unwrap().config,
        concurrent
    );
}

#[test]
fn connection_ids_do_not_collide_with_cli_commands() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    for command in [
        "add",
        "conformance",
        "extension",
        "help",
        "list",
        "publish",
        "reconcile-github",
        "resolve",
        "take-ownership",
    ] {
        assert_eq!(
            workspace.next_source_connection_id(command).unwrap(),
            format!("{command}-2")
        );
    }
}

#[test]
fn conversation_of_an_unbound_ticket_uses_the_live_discovery_parts() {
    let remote = fake_source::FakeSource::default();
    let mut engine = Engine::new();
    engine.register(Box::new(remote.clone())).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
    workspace
        .add_source_connection(
            &engine,
            "fake",
            None,
            None,
            &values("octo", "owner/previous"),
        )
        .unwrap();
    let issue = fake_source::issue_in("owner/added", 1, "Issue from the new part");
    {
        let mut remote = remote.0.lock().unwrap();
        remote.checked_partitions = Some(vec!["owner/added".into()]);
        remote.matching.push(1);
        remote.issues.insert(1, issue);
    }
    // A synced record can arrive before the device learns the new discovery part.
    let mut other = Workspace::open(folder.path().join("other.sqlite3")).unwrap();
    other
        .add_source_connection(&engine, "fake", None, None, &values("octo", "owner/added"))
        .unwrap();
    let imported = other
        .refresh_sources(&engine, &RefreshOptions::default())
        .unwrap();
    let reference = &imported.imported[0];
    let ticket = other.show_ticket(reference).unwrap();
    let synced = other
        .export_sync_record(SyncKind::Ticket, &ticket.id)
        .unwrap();
    workspace.apply_sync_record(&synced).unwrap();
    assert_eq!(workspace.ticket_source_connection(reference).unwrap(), None);
    remote.0.lock().unwrap().conversation_calls.clear();
    workspace
        .refresh_sources(&engine, &RefreshOptions::default())
        .unwrap();
    assert_eq!(remote.0.lock().unwrap().conversation_calls, [1]);
    assert_eq!(
        workspace
            .ticket_source_connection(reference)
            .unwrap()
            .as_deref(),
        Some("fake")
    );
}

#[test]
fn conversation_survives_removal_of_the_first_connection_that_found_an_issue() {
    let remote = fake_source::FakeSource::default();
    let mut engine = Engine::new();
    engine.register(Box::new(remote.clone())).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    remote.0.lock().unwrap().account_from_assignee = true;
    for account in ["alice", "bob"] {
        workspace
            .add_source_connection(
                &engine,
                "fake",
                None,
                None,
                &values(account, "owner/shared"),
            )
            .unwrap();
    }
    {
        let mut remote = remote.0.lock().unwrap();
        remote
            .issues
            .insert(1, fake_source::issue_in("owner/shared", 1, "Shared issue"));
        remote.matching.push(1);
        for account in ["alice", "bob"] {
            let comment_id = format!("comment-from-{account}");
            remote.conversations_by_account.insert(
                (account.into(), 1),
                ticketd_core::source::Conversation {
                    comments: vec![ticketd_core::source::ExternalComment {
                        id: comment_id.clone(),
                        author: account.into(),
                        body: "This comment belongs to the issue.".into(),
                        url: format!("https://example.test/owner/shared/issues/1#{comment_id}"),
                        created_at: "2026-01-01T00:00:00Z".into(),
                        updated_at: "2026-01-01T00:00:00Z".into(),
                    }],
                    events: Vec::new(),
                },
            );
        }
        remote.before_conversation.insert(
            1,
            std::sync::Arc::new(move || {
                Workspace::open(&path)
                    .unwrap()
                    .remove_source_connection("fake")
                    .unwrap();
            }),
        );
    }
    let report = workspace
        .refresh_sources(&engine, &RefreshOptions::default())
        .unwrap();
    assert_eq!(report.imported.len(), 1);
    assert_eq!(
        workspace
            .ticket_source_connection(&report.imported[0])
            .unwrap()
            .as_deref(),
        Some("fake-2")
    );
    let transcript = workspace.source_conversation(&report.imported[0]).unwrap();
    assert!(transcript.iter().any(|entry| matches!(
        entry,
        ticketd_core::source::ConversationEntry::Comment { id, .. } if id == "comment-from-bob"
    )));
    assert_eq!(remote.0.lock().unwrap().conversation_calls, [1, 1]);
}

#[test]
fn publication_review_uses_the_bound_connection_until_it_is_removed() {
    let source = fake_source::FakeSource::default();
    {
        let mut remote = source.0.lock().unwrap();
        remote.account_from_assignee = true;
        remote.publish_mode = fake_source::PublishMode::LoseResponse;
    }
    let mut engine = Engine::new();
    engine.register(Box::new(source)).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
    let destination = "owner/shared";
    for account in ["alice", "bob"] {
        workspace
            .add_source_connection(&engine, "fake", None, None, &values(account, destination))
            .unwrap();
    }
    let reference = workspace.create_ticket("Publish this").unwrap().reference;
    let result = workspace.publish_ticket(
        &engine,
        &reference,
        &PublishOptions {
            connection: Some("fake-2".into()),
            destination: Some(destination.into()),
            ..PublishOptions::default()
        },
    );
    assert!(matches!(
        result,
        Err(ticketd_core::Error::Publication(
            PublicationError::Unresolved { .. }
        ))
    ));
    let review = workspace
        .review_publication(&engine, &reference, true)
        .unwrap();
    assert_eq!(review.connection_id.as_deref(), Some("fake-2"));
    assert_eq!(review.attempt.destination, destination);

    workspace.remove_source_connection("fake-2").unwrap();
    let review = workspace
        .review_publication(&engine, &reference, true)
        .unwrap();
    assert!(review.connection_id.is_none());
    assert!(review.actions.iter().all(|action| !action.available));
    let result = workspace.resolve_publication(
        &engine,
        &reference,
        &ResolveOptions {
            resolution: Resolution::NotCreated,
            now: None,
            agent: None,
            accept_different_content: false,
        },
    );
    assert!(matches!(
        result,
        Err(ticketd_core::Error::Publication(
            PublicationError::Unverified { .. }
        ))
    ));
}

#[test]
fn refresh_prefers_discovery_then_the_first_local_connection_covering_the_part() {
    let remote = fake_source::FakeSource::default();
    {
        let mut remote = remote.0.lock().unwrap();
        remote.account_from_assignee = true;
        remote
            .issues
            .insert(1, fake_source::issue_in("owner/shared", 1, "Shared issue"));
        remote.matching.push(1);
    }
    let mut engine = Engine::new();
    engine.register(Box::new(remote.clone())).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let alice = values("alice", "owner/shared");
    let bob = values("bob", "owner/shared");
    workspace
        .add_source_connection(&engine, "fake", None, None, &alice)
        .unwrap();
    workspace
        .add_source_connection(&engine, "fake", None, None, &bob)
        .unwrap();

    let import = workspace
        .refresh_connection(&engine, "fake-2", &RefreshOptions::default())
        .unwrap();
    let reference = import.imported[0].clone();
    let only = RefreshOptions {
        ticket: Some(reference.clone()),
        now: None,
    };
    assert!(
        workspace
            .refresh_connection(&engine, "fake", &only)
            .is_err()
    );
    assert!(
        workspace
            .refresh_connection(&engine, "fake-2", &only)
            .unwrap()
            .failures
            .is_empty()
    );
    assert!(
        workspace
            .refresh_sources(&engine, &RefreshOptions::default())
            .unwrap()
            .imported
            .is_empty()
    );
    assert_eq!(workspace.list_tickets().unwrap().len(), 1);

    let backup = folder.path().join("portable.sqlite3");
    workspace.backup(&backup).unwrap();
    drop(workspace);
    Workspace::restore(&path, &backup).unwrap();
    let workspace = Workspace::open(&path).unwrap();
    assert_eq!(
        workspace
            .ticket_source_connection(&reference)
            .unwrap()
            .as_deref(),
        Some("fake-2")
    );

    let other = folder.path().join("other.sqlite3");
    Workspace::restore(&other, &backup).unwrap();
    let mut restored = Workspace::open(&other).unwrap();
    restored
        .add_source_connection(&engine, "fake", None, None, &alice)
        .unwrap();
    restored
        .add_source_connection(&engine, "fake", None, None, &bob)
        .unwrap();
    assert!(
        restored
            .refresh_connection(&engine, "fake-2", &only)
            .is_err()
    );
    assert!(
        restored
            .refresh_connection(&engine, "fake", &only)
            .unwrap()
            .failures
            .is_empty()
    );
    assert!(
        restored
            .show_ticket(&reference)
            .unwrap()
            .source
            .unwrap()
            .unavailable
            .is_none()
    );

    remote
        .0
        .lock()
        .unwrap()
        .hidden_from_account
        .insert("alice".into(), vec![1]);
    restored
        .refresh_sources(&engine, &RefreshOptions::default())
        .unwrap();
    assert_eq!(
        restored
            .ticket_source_connection(&reference)
            .unwrap()
            .as_deref(),
        Some("fake-2")
    );
    assert!(
        restored
            .show_ticket(&reference)
            .unwrap()
            .source
            .unwrap()
            .unavailable
            .is_none()
    );
    assert_eq!(restored.list_tickets().unwrap().len(), 1);
}

#[test]
fn canceling_during_the_second_connections_conversation_leaves_both_unapplied() {
    use ticketd_core::source::{RefreshControl, SourceError};

    let control = RefreshControl::default();
    let remote = fake_source::FakeSource::default();
    {
        let mut remote = remote.0.lock().unwrap();
        let first = "owner/first";
        let second = "owner/second";
        remote.account_from_assignee = true;
        remote
            .issues
            .insert(1, fake_source::issue_in(first, 1, "First issue"));
        remote
            .issues
            .insert(2, fake_source::issue_in(second, 2, "Second issue"));
        remote.matching_by_repository.insert(first.into(), vec![1]);
        remote.matching_by_repository.insert(second.into(), vec![2]);
        let control = control.clone();
        remote
            .before_conversation
            .insert(2, std::sync::Arc::new(move || control.cancel()));
    }
    let mut engine = Engine::new();
    engine.register(Box::new(remote.clone())).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
    for (account, part) in [("alice", "owner/first"), ("bob", "owner/second")] {
        workspace
            .add_source_connection(&engine, "fake", None, None, &values(account, part))
            .unwrap();
    }

    let canceled = workspace.refresh_sources(
        &engine.clone().with_refresh_control(control),
        &RefreshOptions::default(),
    );
    assert!(matches!(
        canceled,
        Err(ticketd_core::Error::Source(SourceError::RefreshCanceled))
    ));
    assert_eq!(remote.0.lock().unwrap().conversation_calls, [1, 2]);
    assert!(workspace.list_tickets().unwrap().is_empty());
    assert!(
        workspace
            .source_statuses()
            .unwrap()
            .iter()
            .all(|source| source.last_attempt_at.is_none())
    );

    let report = workspace
        .refresh_sources(&engine, &RefreshOptions::default())
        .unwrap();
    assert_eq!(report.imported.len(), 2);
    assert_eq!(workspace.list_tickets().unwrap().len(), 2);
}

#[test]
fn removing_a_connection_preserves_work_and_only_rediscovery_resumes_sync() {
    let remote = fake_source::FakeSource::default();
    {
        let mut remote = remote.0.lock().unwrap();
        remote.account_from_assignee = true;
        remote
            .issues
            .insert(1, fake_source::issue_in("owner/shared", 1, "Original"));
        remote.issues.insert(
            2,
            fake_source::issue_in("owner/shared", 2, "Take this one over"),
        );
        remote.matching = vec![1, 2];
    }
    let mut engine = Engine::new();
    engine.register(Box::new(remote.clone())).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    workspace
        .add_source_connection(
            &engine,
            "fake",
            None,
            None,
            &values("alice", "owner/shared"),
        )
        .unwrap();
    workspace
        .add_source_connection(&engine, "fake", None, None, &values("bob", "owner/shared"))
        .unwrap();
    let import = workspace
        .refresh_connection(&engine, "fake", &RefreshOptions::default())
        .unwrap();
    let first = &import.imported[0];
    let second = &import.imported[1];
    workspace
        .change_ticket(
            first,
            TicketPatch {
                status: Some(Status::InProgress),
                ..Default::default()
            },
        )
        .unwrap();
    workspace
        .add_activity(first, "My local work", None)
        .unwrap();
    let original = workspace.show_ticket(first).unwrap();

    {
        let mut remote = remote.0.lock().unwrap();
        remote.matching.clear();
        let changed = remote.issues.get_mut(&1).unwrap();
        changed.title = "Edited at the source".into();
        changed.updated_at = "2026-03-01T00:00:00Z".into();
    }
    // A refresh that finished discovery before removal cannot restore the old connection.
    let removal_path = path.clone();
    remote.0.lock().unwrap().before_discovery = Some(std::sync::Arc::new(move || {
        Workspace::open(&removal_path)
            .unwrap()
            .remove_source_connection("fake")
            .unwrap();
    }));
    workspace
        .refresh_connection(&engine, "fake", &RefreshOptions::default())
        .unwrap();

    assert!(workspace.source_connection("fake").is_err());
    let detached = workspace.show_ticket(first).unwrap();
    assert_eq!(detached.title, original.title);
    assert_eq!(detached.body, original.body);
    assert_eq!(detached.status, Status::InProgress);
    assert_eq!(detached.latest_update, original.latest_update);
    let detached_source = detached.source.unwrap();
    assert_eq!(detached_source.id, original.source.unwrap().id);
    assert_eq!(
        detached_source.unavailable.unwrap().code,
        "connection_removed"
    );
    assert!(detached_source.content_locked);

    remote.0.lock().unwrap().fetch_calls.clear();
    workspace
        .refresh_connection(&engine, "fake-2", &RefreshOptions::default())
        .unwrap();
    assert_eq!(workspace.show_ticket(first).unwrap().title, "Original");
    assert_eq!(
        workspace
            .show_ticket(first)
            .unwrap()
            .source
            .unwrap()
            .unavailable
            .unwrap()
            .code,
        "connection_removed"
    );
    assert!(remote.0.lock().unwrap().fetch_calls.is_empty());

    {
        let mut remote = remote.0.lock().unwrap();
        remote.matching = vec![1];
        remote.issues.get_mut(&1).unwrap().updated_at = "2026-01-01T00:00:00Z".into();
    }
    let stale = workspace
        .refresh_connection(&engine, "fake-2", &RefreshOptions::default())
        .unwrap();
    assert!(stale.updated.is_empty());
    assert_eq!(workspace.ticket_source_connection(first).unwrap(), None);
    assert_eq!(
        workspace
            .show_ticket(first)
            .unwrap()
            .source
            .unwrap()
            .unavailable
            .unwrap()
            .code,
        "connection_removed"
    );
    {
        let mut remote = remote.0.lock().unwrap();
        remote.matching.clear();
        remote.issues.get_mut(&1).unwrap().updated_at = "2026-03-01T00:00:00Z".into();
    }

    workspace.take_ownership(second, None).unwrap();
    let reconnected = workspace
        .add_source_connection(
            &engine,
            "fake",
            None,
            None,
            &values("alice", "owner/shared"),
        )
        .unwrap();
    assert_eq!(
        workspace
            .show_ticket(first)
            .unwrap()
            .source
            .unwrap()
            .unavailable
            .unwrap()
            .code,
        "connection_removed"
    );
    remote.0.lock().unwrap().matching = vec![1, 2];
    let result = workspace
        .refresh_connection(&engine, &reconnected.source.id, &RefreshOptions::default())
        .unwrap();
    assert!(result.imported.is_empty());
    let resumed = workspace.show_ticket(first).unwrap();
    assert_eq!(resumed.id, original.id);
    assert_eq!(resumed.title, "Edited at the source");
    assert_eq!(resumed.status, Status::InProgress);
    assert!(resumed.source.unwrap().unavailable.is_none());
    let local = workspace.show_ticket(second).unwrap().source.unwrap();
    assert_eq!(local.ownership, ticketd_core::source::Ownership::Local);
    assert_eq!(workspace.list_tickets().unwrap().len(), 2);
}

#[test]
fn a_synced_ticket_without_a_connection_uses_its_cached_provider_and_allows_takeover() {
    const LOCAL_GUIDANCE: &str = "device-local-provider-guidance-8d1a8858";
    const ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="10"/></svg>"#;
    let remote = fake_source::FakeSource::default();
    {
        let mut remote = remote.0.lock().unwrap();
        remote.display_name = Some("Beacon Tracker".into());
        remote.presentation.icon_svg = Some(ICON.into());
        remote.presentation.sign_in.desktop_instruction = Some(LOCAL_GUIDANCE.into());
        remote
            .issues
            .insert(1, fake_source::issue_in("owner/shared", 1, "Original"));
        remote.matching = vec![1];
    }
    let mut engine = Engine::new();
    engine.register(Box::new(remote)).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("origin.sqlite3");
    let mut origin = Workspace::open(&path).unwrap();
    origin
        .add_source_connection(
            &engine,
            "fake",
            None,
            Some(LOCAL_NAME),
            &values("alice", "owner/shared"),
        )
        .unwrap();
    let import = origin
        .refresh_connection(&engine, "fake", &RefreshOptions::default())
        .unwrap();
    let reference = &import.imported[0];
    let id = origin.show_ticket(reference).unwrap().id;
    origin.remove_source_connection("fake").unwrap();
    let markdown = origin
        .export_sync_record(SyncKind::Ticket, &id)
        .unwrap()
        .to_markdown();
    assert!(!markdown.contains(LOCAL_NAME));
    assert!(!markdown.contains("connection_removed"));
    assert!(!markdown.contains(LOCAL_GUIDANCE));
    let backup = folder.path().join("portable.sqlite3");
    origin.backup(&backup).unwrap();
    let mut remote = Workspace::open(folder.path().join("other.sqlite3")).unwrap();
    remote
        .apply_sync_record(&SyncRecord::parse(&markdown).unwrap())
        .unwrap();
    let ticket = remote.show_ticket(reference).unwrap();
    assert_eq!(ticket.title, "Original");
    let source = ticket.source.unwrap();
    assert_eq!(source.provider_name, "Beacon Tracker");
    assert_eq!(source.provider_icon_svg.as_deref(), Some(ICON));
    assert!(source.content_locked);
    assert_eq!(source.unavailable.unwrap().code, "not_configured");
    remote
        .add_source_connection(&engine, "fake", None, None, &values("alice", "owner/other"))
        .unwrap();
    let statuses = remote.source_statuses().unwrap();
    let unrelated = statuses
        .iter()
        .find(|status| status.connection_id.as_deref() == Some("fake"))
        .unwrap();
    assert_eq!(
        (unrelated.tracked_tickets, unrelated.unavailable_tickets),
        (0, 0)
    );
    let unbound = statuses
        .iter()
        .find(|status| status.connection_id.is_none())
        .unwrap();
    assert_eq!(
        (unbound.tracked_tickets, unbound.unavailable_tickets),
        (1, 1)
    );

    assert_eq!(
        remote
            .take_ownership(reference, None)
            .unwrap()
            .source
            .unwrap()
            .ownership,
        ticketd_core::source::Ownership::Local,
    );

    drop(origin);
    Workspace::restore(&path, &backup).unwrap();
    assert_eq!(
        Workspace::open(&path)
            .unwrap()
            .show_ticket(reference)
            .unwrap()
            .source
            .unwrap()
            .unavailable
            .unwrap()
            .code,
        "connection_removed",
    );
    let portable_path = folder.path().join("restored.sqlite3");
    Workspace::restore(&portable_path, &backup).unwrap();
    let portable = Workspace::open(&portable_path)
        .unwrap()
        .show_ticket(reference)
        .unwrap()
        .source
        .unwrap();
    assert_eq!(portable.provider_name, "Beacon Tracker");
    assert_eq!(portable.provider_icon_svg.as_deref(), Some(ICON));
    assert_eq!(portable.unavailable.unwrap().code, "not_configured");
}

#[test]
fn activity_follows_the_saved_connection_selected_by_the_coordinator() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("workspace.sqlite3");
    let open = || Workspace::open(&path);
    let remote = fake_source::FakeSource::default();
    remote.0.lock().unwrap().account_from_assignee = true;
    let mut engine = Engine::new();
    engine.register(Box::new(remote.clone())).unwrap();
    let mut workspace = open().unwrap();
    for (account, repository) in [("alice", "owner/alice"), ("bob", "owner/bob")] {
        workspace
            .add_source_connection(&engine, "fake", None, None, &values(account, repository))
            .unwrap();
    }
    drop(workspace);
    let coordinator = RefreshCoordinator::new(
        std::sync::Arc::new(TestClock::default()),
        RefreshPolicy::default(),
    );
    let activity = coordinator.activity();
    {
        let activity = activity.clone();
        let mut remote = remote.0.lock().unwrap();
        remote
            .issues
            .insert(1, fake_source::issue_in("owner/alice", 1, "First"));
        remote
            .issues
            .insert(2, fake_source::issue_in("owner/bob", 2, "Second"));
        remote
            .matching_by_repository
            .insert("owner/alice".into(), vec![1]);
        remote
            .matching_by_repository
            .insert("owner/bob".into(), vec![2]);
        remote.before_conversation.insert(
            1,
            std::sync::Arc::new({
                let activity = activity.clone();
                move || {
                    assert_eq!(
                        activity.borrow().connections.keys().collect::<Vec<_>>(),
                        ["fake"]
                    );
                }
            }),
        );
        remote.before_conversation.insert(
            2,
            std::sync::Arc::new(move || {
                assert_eq!(
                    activity.borrow().connections.keys().collect::<Vec<_>>(),
                    ["fake-2"]
                );
            }),
        );
    }

    let Run::Ran(first) = coordinator.tick(&engine, &open).unwrap() else {
        panic!("first connection must be due on startup");
    };
    assert_eq!(first.imported.len(), 1);
    assert_eq!(activity.borrow().finished, 1);
    assert!(activity.borrow().connections.is_empty());
    let second = coordinator
        .refresh_connection_now(&engine, &open, Some("fake-2"), None)
        .unwrap();
    assert_eq!(second.imported.len(), 1);
    assert_eq!(activity.borrow().finished, 2);
    assert!(activity.borrow().connections.is_empty());

    remote.0.lock().unwrap().before_conversation.remove(&2);
    coordinator
        .refresh_now(&engine, &open, Some(&second.imported[0]))
        .unwrap();
    assert_eq!(activity.borrow().finished, 2);
    assert!(activity.borrow().connections.is_empty());
}

#[test]
fn a_staggered_second_connection_runs_while_the_first_is_rate_limited() {
    let remote = fake_source::FakeSource::default();
    remote.0.lock().unwrap().account_from_assignee = true;
    let mut engine = Engine::new();
    engine.register(Box::new(remote.clone())).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("workspace.sqlite3");
    let open = || Workspace::open(&path);
    let mut workspace = open().unwrap();
    workspace
        .add_source_connection(&engine, "fake", None, None, &values("alice", "owner/alice"))
        .unwrap();
    workspace
        .add_source_connection(&engine, "fake", None, None, &values("bob", "owner/bob"))
        .unwrap();
    drop(workspace);
    remote.0.lock().unwrap().rate_limited_account = Some(("alice".into(), 1800));

    let clock = std::sync::Arc::new(TestClock::default());
    let coordinator = RefreshCoordinator::new(clock.clone(), RefreshPolicy::default());
    let Run::Ran(first) = coordinator.tick(&engine, &open).unwrap() else {
        unreachable!()
    };
    assert_eq!(first.failures[0].connection_id.as_deref(), Some("fake"));
    let statuses = open().unwrap().source_statuses().unwrap();
    assert_eq!(
        statuses[1].health,
        ticketd_core::source::SourceHealth::Waiting
    );
    clock.0.store(2, std::sync::atomic::Ordering::Relaxed);
    let Run::Ran(second) = coordinator.tick(&engine, &open).unwrap() else {
        unreachable!()
    };
    assert!(second.failures.is_empty());
    let statuses = open().unwrap().source_statuses().unwrap();
    assert_eq!(
        statuses[0].health,
        ticketd_core::source::SourceHealth::Delayed
    );
    assert_eq!(
        statuses[1].health,
        ticketd_core::source::SourceHealth::Synced
    );
}

#[test]
fn an_oversized_rate_limit_clamps_to_one_hour_keeps_a_healthy_batch_and_allows_retry() {
    use ticketd_core::source::SourceHealth;

    // Cover values beyond 1 hour, including 10 years, year 10000, i64::MAX, and u64::MAX.
    for seconds in [315_360_000, 253_402_300_800, i64::MAX as u64, u64::MAX] {
        let remote = fake_source::FakeSource::default();
        remote.0.lock().unwrap().account_from_assignee = true;
        let mut engine = Engine::new();
        engine.register(Box::new(remote.clone())).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("workspace.sqlite3");
        let open = || Workspace::open(&path);
        let mut workspace = open().unwrap();
        for (account, repository) in [("alice", "owner/alice"), ("bob", "owner/bob")] {
            workspace
                .add_source_connection(&engine, "fake", None, None, &values(account, repository))
                .unwrap();
        }
        drop(workspace);
        {
            let mut remote = remote.0.lock().unwrap();
            remote.rate_limited_account = Some(("alice".into(), seconds));
            remote.issues.insert(
                1,
                fake_source::issue_in("owner/bob", 1, "Healthy connection issue"),
            );
            remote.matching.push(1);
        }
        let clock = std::sync::Arc::new(TestClock::default());
        let coordinator = RefreshCoordinator::new(clock.clone(), RefreshPolicy::default());

        let report = coordinator.refresh_now(&engine, &open, None).unwrap();

        assert_eq!(report.imported.len(), 1);
        assert_eq!(report.failures.len(), 1);
        assert_eq!(report.failures[0].connection_id.as_deref(), Some("fake"));
        assert_eq!(report.failures[0].code, "rate_limited");
        assert_eq!(report.failures[0].retry_after_secs, Some(3600));
        let reopened = open().unwrap();
        let statuses = reopened.source_statuses().unwrap();
        assert_eq!(statuses[0].health, SourceHealth::Delayed);
        assert!(
            statuses[0]
                .error
                .as_ref()
                .unwrap()
                .message
                .contains("3600 seconds")
        );
        assert_eq!(
            statuses[0].retry_after.as_deref(),
            Some("1970-01-01T01:00:00.000Z")
        );
        assert_eq!(reopened.source_hold_until().unwrap(), Some(3600));
        assert_eq!(statuses[1].health, SourceHealth::Synced);
        assert_eq!(
            reopened.show_ticket(&report.imported[0]).unwrap().title,
            "Healthy connection issue"
        );
        drop(reopened);

        remote.0.lock().unwrap().rate_limited_account = None;
        clock.0.store(3600, std::sync::atomic::Ordering::Relaxed);
        assert!(matches!(
            coordinator.tick(&engine, &open).unwrap(),
            Run::Ran(_)
        ));
        assert_eq!(
            open().unwrap().source_statuses().unwrap()[0].health,
            SourceHealth::Synced
        );
    }
}

#[derive(Default)]
struct TestClock(std::sync::atomic::AtomicU64);

impl Clock for TestClock {
    fn now_secs(&self) -> u64 {
        self.0.load(std::sync::atomic::Ordering::Relaxed)
    }
}

fn values(account: &str, repository: &str) -> ticketd_core::source::ConfigValues {
    [
        ("assignee".into(), serde_json::json!(account)),
        ("repositories".into(), serde_json::json!([repository])),
    ]
    .into_iter()
    .collect()
}

#[test]
fn project_can_set_up_a_compatible_extension_alongside_github() {
    let mut engine = Engine::builtin();
    engine
        .register(Box::new(fake_source::FakeSource::default()))
        .unwrap();
    let folder = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
    let project = workspace
        .create_project_with_remote(
            "Project",
            folder.path().to_str().unwrap(),
            Some("example.test/a/project"),
        )
        .unwrap();
    let candidates = workspace
        .project_source_candidates(&engine, &project.id)
        .unwrap();
    assert_eq!(candidates.len(), 2);
    assert!(
        candidates
            .iter()
            .any(|candidate| candidate.source == "github")
    );
    let extension = candidates
        .iter()
        .find(|candidate| candidate.provider == "fake")
        .unwrap();
    assert_eq!(extension.connection_id, None);
    let preview = workspace
        .preview_connect_source(&engine, &extension.source, &project.id)
        .unwrap();
    assert_eq!(
        preview.source,
        ticketd_core::source::ConnectSourceAction::NotConnected
    );
    assert_eq!(preview.repository, "a/project");
}

#[test]
fn project_source_review_binds_to_the_selected_connection() {
    let fake = fake_source::FakeSource::default();
    fake.0.lock().unwrap().account_from_assignee = true;
    let mut engine = Engine::new();
    engine.register(Box::new(fake)).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
    let first = workspace
        .add_source_connection(
            &engine,
            "fake",
            None,
            Some("Alice"),
            &values("alice", "a/one"),
        )
        .unwrap()
        .source;
    let second = workspace
        .add_source_connection(&engine, "fake", None, Some("Bob"), &values("bob", "a/two"))
        .unwrap()
        .source;
    let project = workspace
        .create_project_with_remote(
            "Project",
            folder.path().to_str().unwrap(),
            Some("example.test/a/project"),
        )
        .unwrap();
    let candidates = workspace
        .project_source_candidates(&engine, &project.id)
        .unwrap();
    assert_eq!(
        candidates
            .iter()
            .map(|candidate| candidate.source.as_str())
            .collect::<Vec<_>>(),
        [first.id.as_str(), second.id.as_str()],
    );
    let review = workspace
        .preview_connect_source(&engine, &second.id, &project.id)
        .unwrap();
    assert_eq!(review.connection_id.as_deref(), Some(second.id.as_str()));
    assert!(matches!(
        workspace.connect_source(&engine, &first.id, &project.id, &review.fingerprint),
        Err(ticketd_core::Error::ConnectSourceChanged)
    ));
    let outcome = workspace
        .connect_source(&engine, &second.id, &project.id, &review.fingerprint)
        .unwrap();
    assert!(outcome.repository_added);
    assert_eq!(
        workspace.source_connection(&first.id).unwrap().config,
        first.config
    );
    assert_eq!(
        workspace.source_connection(&second.id).unwrap().config["repositories"],
        serde_json::json!(["a/two", "a/project"]),
    );
}

#[test]
fn restoring_a_legacy_backup_preserves_the_devices_own_settings() {
    let folder = tempfile::tempdir().unwrap();
    let backup = folder.path().join("legacy-backup.sqlite3");
    let current = folder.path().join("legacy-workspace.sqlite3");
    for (path, account) in [(&backup, "backup-account"), (&current, "device-account")] {
        ticketd_core::create_workspace_at_format_version(path, 88).unwrap();
        Connection::open(path)
            .unwrap()
            .execute(
                "INSERT INTO source_configurations (provider, configuration, account, contract_version)
                 VALUES ('github', '{\"repositories\":[\"owner/repo\"]}', ?1, 1)",
                [account],
            )
            .unwrap();
    }

    let empty = folder.path().join("new-workspace.sqlite3");
    Workspace::restore(&empty, &backup).unwrap();
    let restored = Workspace::open(&empty).unwrap();
    assert!(restored.saved_sources().unwrap().is_empty());
    assert!(restored.github_repositories().unwrap().is_empty());

    let safety = Workspace::restore(&current, &backup).unwrap().unwrap();
    let mut restored = Workspace::open(&current).unwrap();
    let notices = restored.reconcile_github_migration(|_, _| None).unwrap();
    assert!(notices[0].message.contains("device-account"));
    assert_eq!(
        restored.github_repositories().unwrap()[0].rule.repository,
        "github.com/owner/repo"
    );
    let recovery = Connection::open(safety).unwrap();
    let account: String = recovery
        .query_row("SELECT account FROM source_configurations", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(account, "device-account");
}

struct NamedFakeSource {
    provider: &'static str,
    inner: fake_source::FakeSource,
}

impl ticketd_core::source::SourceAdapter for NamedFakeSource {
    fn descriptor(&self) -> ticketd_core::source::SourceDescriptor {
        let mut descriptor = self.inner.descriptor();
        descriptor.provider = self.provider.into();
        descriptor
    }

    fn presentation(&self) -> ticketd_core::source::SourcePresentation {
        self.inner.presentation()
    }

    fn validate(
        &self,
        config: &ticketd_core::source::ConfigValues,
    ) -> Result<Vec<ticketd_core::source::FieldIssue>, ticketd_core::source::SourceError> {
        self.inner.validate(config)
    }

    fn check_connection(
        &self,
        config: &ticketd_core::source::ConfigValues,
    ) -> Result<ticketd_core::source::ConnectionCheck, ticketd_core::source::SourceError> {
        self.inner.check_connection(config)
    }

    fn options(
        &self,
        field: &str,
        query: &str,
        config: &ticketd_core::source::ConfigValues,
    ) -> Result<Vec<ticketd_core::source::ChoiceOption>, ticketd_core::source::SourceError> {
        self.inner.options(field, query, config)
    }

    fn discover(
        &self,
        request: ticketd_core::source::DiscoveryRequest<'_>,
    ) -> Result<ticketd_core::source::DiscoveryPage, ticketd_core::source::SourceError> {
        self.inner.discover(request)
    }

    fn fetch(
        &self,
        config: &ticketd_core::source::ConfigValues,
        reference: &ticketd_core::source::ExternalRef,
    ) -> Result<ticketd_core::source::ExternalIssue, ticketd_core::source::SourceError> {
        self.inner.fetch(config, reference)
    }

    fn conversation(
        &self,
        config: &ticketd_core::source::ConfigValues,
        reference: &ticketd_core::source::ExternalRef,
    ) -> Result<ticketd_core::source::Conversation, ticketd_core::source::SourceError> {
        self.inner.conversation(config, reference)
    }

    fn repository_for_destination(&self, destination: &str) -> Option<String> {
        self.inner.repository_for_destination(destination)
    }

    fn same_destination(&self, first: &str, second: &str) -> bool {
        self.inner.same_destination(first, second)
    }

    fn publication(&self) -> Option<&dyn ticketd_core::source::Publication> {
        self.inner.publication()
    }
}

#[test]
fn save_source_refuses_to_overwrite_a_different_providers_connection_and_add_creates_its_own() {
    use ticketd_core::source::SourceError;

    let desk = fake_source::FakeSource::default();
    desk.0.lock().unwrap().account_from_assignee = true;
    desk.0.lock().unwrap().display_name = Some("Desk".into());
    let desk_next = fake_source::FakeSource::default();
    desk_next.0.lock().unwrap().account_from_assignee = true;
    desk_next.0.lock().unwrap().display_name = Some("Desk Next".into());

    let mut engine = Engine::new();
    engine
        .register(Box::new(NamedFakeSource {
            provider: "desk",
            inner: desk.clone(),
        }))
        .unwrap();
    engine
        .register(Box::new(NamedFakeSource {
            provider: "desk-2",
            inner: desk_next.clone(),
        }))
        .unwrap();

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();

    let first = workspace
        .add_source_connection(
            &engine,
            "desk",
            Some("desk"),
            Some("Desk North"),
            &values("alice", "owner/north"),
        )
        .unwrap()
        .source;
    let second = workspace
        .add_source_connection(
            &engine,
            "desk",
            Some("desk-2"),
            Some("Desk Studio"),
            &values("bob", "owner/existing"),
        )
        .unwrap()
        .source;
    assert_eq!(first.id, "desk");
    assert_eq!(second.id, "desk-2");
    assert_eq!(
        workspace.next_source_connection_id("desk-2").unwrap(),
        "desk-2-2"
    );

    desk.0.lock().unwrap().connection_calls = 0;
    desk_next.0.lock().unwrap().connection_calls = 0;
    let inbox = values("bob", "owner/inbox");
    let refusal = workspace
        .save_source(&engine, "desk-2", &inbox)
        .expect_err("save_source must refuse to overwrite desk's desk-2 connection");
    assert!(
        matches!(
            refusal,
            ticketd_core::Error::Source(SourceError::InvalidConfiguration(_))
        ),
        "unexpected error: {refusal}"
    );
    assert!(
        refusal.to_string().contains("desk"),
        "error should name the owning provider: {refusal}"
    );
    assert_eq!(desk.0.lock().unwrap().connection_calls, 0);
    assert_eq!(desk_next.0.lock().unwrap().connection_calls, 0);

    drop(workspace);
    let mut reopened = Workspace::open(&path).unwrap();
    let persisted = reopened.source_connection("desk-2").unwrap();
    assert_eq!(persisted.provider, "desk");
    assert_eq!(persisted.name, "Desk Studio");
    assert_eq!(persisted.config, second.config);

    let created = reopened
        .add_source_connection(&engine, "desk-2", Some("desk-2-2"), None, &inbox)
        .unwrap()
        .source;
    assert_eq!(created.id, "desk-2-2");
    assert_eq!(created.provider, "desk-2");
    assert_eq!(created.config, inbox);
    drop(reopened);

    let final_workspace = Workspace::open(&path).unwrap();
    let old_desk_2 = final_workspace.source_connection("desk-2").unwrap();
    assert_eq!(old_desk_2.provider, "desk");
    assert_eq!(old_desk_2.config, second.config);
    let new_conn = final_workspace.source_connection("desk-2-2").unwrap();
    assert_eq!(new_conn.provider, "desk-2");
    assert_eq!(new_conn.config, inbox);
}

#[test]
fn update_source_connection_for_provider_refuses_mismatch_before_and_during_write() {
    use ticketd_core::source::SourceError;

    let desk = fake_source::FakeSource::default();
    desk.0.lock().unwrap().account_from_assignee = true;
    desk.0.lock().unwrap().display_name = Some("Desk".into());
    let desk_next = fake_source::FakeSource::default();
    desk_next.0.lock().unwrap().account_from_assignee = true;
    desk_next.0.lock().unwrap().display_name = Some("Desk Next".into());

    let mut engine = Engine::new();
    engine
        .register(Box::new(NamedFakeSource {
            provider: "desk",
            inner: desk.clone(),
        }))
        .unwrap();
    engine
        .register(Box::new(NamedFakeSource {
            provider: "desk-2",
            inner: desk_next.clone(),
        }))
        .unwrap();

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    workspace
        .add_source_connection(
            &engine,
            "desk",
            Some("desk"),
            Some("Desk North"),
            &values("alice", "owner/north"),
        )
        .unwrap();
    let original = values("bob", "owner/existing");
    workspace
        .add_source_connection(
            &engine,
            "desk",
            Some("desk-2"),
            Some("Desk Studio"),
            &original,
        )
        .unwrap();

    desk.0.lock().unwrap().connection_calls = 0;
    desk_next.0.lock().unwrap().connection_calls = 0;
    let inbox = values("bob", "owner/inbox");
    let mismatch = workspace
        .update_source_connection_for_provider(&engine, "desk-2", "desk-2", &inbox)
        .expect_err("wrong provider must be refused");
    assert!(matches!(
        mismatch,
        ticketd_core::Error::Source(SourceError::InvalidConfiguration(_))
    ));
    assert!(mismatch.to_string().contains("desk"), "{mismatch}");
    assert_eq!(desk.0.lock().unwrap().connection_calls, 0);
    assert_eq!(desk_next.0.lock().unwrap().connection_calls, 0);
    assert_eq!(
        workspace.source_connection("desk-2").unwrap().config,
        original
    );

    // Matching provider updates succeed.
    let updated = values("bob", "owner/updated");
    let outcome = workspace
        .update_source_connection_for_provider(&engine, "desk", "desk-2", &updated)
        .unwrap();
    assert_eq!(outcome.source.provider, "desk");
    assert_eq!(outcome.source.config, updated);

    // A concurrent swap to another provider before commit is refused inside write_source's transaction.
    let swap_path = path.clone();
    desk.0.lock().unwrap().after_check = Some(std::sync::Arc::new(move || {
        Connection::open(&swap_path)
            .unwrap()
            .execute(
                "UPDATE source_connections SET provider = 'desk-2', revision = 'swapped-rev' WHERE id = 'desk-2'",
                [],
            )
            .unwrap();
    }));
    let swapped = workspace
        .update_source_connection_for_provider(&engine, "desk", "desk-2", &inbox)
        .expect_err("concurrent provider swap must be refused");
    assert!(matches!(
        swapped,
        ticketd_core::Error::Source(SourceError::InvalidConfiguration(_))
    ));
    assert!(swapped.to_string().contains("desk-2"), "{swapped}");
    let reopened = Workspace::open(&path).unwrap();
    let persisted = reopened.source_connection("desk-2").unwrap();
    assert_eq!(persisted.provider, "desk-2");
    assert_eq!(persisted.config, updated);
}
