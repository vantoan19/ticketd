//! Automatic refresh, freshness, and the Source unavailable state, through the
//! workspace workflow boundary with a controllable fake adapter and a manual clock.
// Clippy exempts #[test] functions but not the fake adapter and fixture helpers they
// share; those unwrap so a broken setup fails the test loudly.
#![allow(clippy::unwrap_used)]

use crate::support::fake_source;

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread,
};

use serde_json::json;
use ticketd_core::{
    self, Status, Workspace,
    source::{
        Clock, Engine, ExternalIssue, ExternalSource, ExternalState, FailureScope,
        RefreshCoordinator, RefreshOptions, RefreshPolicy, RefreshReport, Run, Skip, SourceHealth,
        StateCategory,
    },
};

use crate::support::fake_source::{Failure, FakeSource, Remote};

fn issue(id: u64, updated_at: &str) -> ExternalIssue {
    let mut issue = fake_source::issue(id, &format!("Issue {id}"));
    issue.body = "Body".into();
    issue.author = None;
    issue.updated_at = updated_at.into();
    issue
}

const T0: &str = "2026-02-01T00:00:00Z";
const T1: &str = "2026-02-01T00:10:00Z";
const T2: &str = "2026-02-01T00:20:00Z";
const T3: &str = "2026-02-01T00:30:00Z";
/// Seconds since the Unix epoch of 2026-02-01T00:00:00Z.
const DAY: u64 = 20_485 * 86_400;

struct Fixture {
    fake: FakeSource,
    engine: Engine,
    workspace: Workspace,
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let fake = FakeSource::default();
        let mut engine = Engine::new();
        engine.register_source(Box::new(fake.clone())).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let config = json!({"repositories": ["o/r"]})
            .as_object()
            .unwrap()
            .clone();
        workspace.save_source(&engine, "fake", &config).unwrap();
        Self {
            fake,
            engine,
            workspace,
            dir,
        }
    }
    fn remote(&self, change: impl FnOnce(&mut Remote)) {
        change(&mut self.fake.0.lock().unwrap());
    }
    fn publish(&self, issue: ExternalIssue) {
        self.remote(|remote| {
            let id: u64 = issue.reference.identity.id.parse().unwrap();
            if !remote.matching.contains(&id) {
                remote.matching.push(id);
            }
            remote.issues.insert(id, issue);
        });
    }
    fn refresh_at(&mut self, now: &str) -> RefreshReport {
        self.workspace
            .refresh_sources(
                &self.engine,
                &RefreshOptions {
                    ticket: None,
                    now: Some(now.into()),
                },
            )
            .unwrap()
    }
    fn source(&self, number: u32) -> ExternalSource {
        self.workspace
            .show_ticket(&format!("T-KQ{number}"))
            .unwrap()
            .source
            .unwrap()
    }
    fn open_workspace(&self) -> Result<Workspace, ticketd_core::Error> {
        Workspace::open(self.dir.path().join("workspace.sqlite3"))
    }
}

#[test]
fn refresh_checks_the_connection_before_reading_discovery_or_tracked_issues() {
    let mut f = Fixture::new();
    f.publish(issue(1, T0));
    f.refresh_at(T0);
    f.remote(|remote| {
        remote.issues.get_mut(&1).unwrap().title = "Title without a verified connection".into();
        remote.matching.clear();
        remote.connection_error = Some("the credential expired".into());
    });
    let report = f.refresh_at(T1);
    assert_eq!(report.failures[0].scope, FailureScope::Source);
    assert_eq!(report.failures[0].code, "unauthenticated");
    assert_eq!(f.workspace.show_ticket("T-KQ1").unwrap().title, "Issue 1");
    let status = f.workspace.source_statuses().unwrap().remove(0);
    assert_eq!(status.last_refreshed_at.as_deref(), Some(T0));
    assert_eq!(status.error.unwrap().code, "unauthenticated");
}

#[test]
fn provider_checked_count_tracks_accepted_runs_and_survives_failures_and_reopen() {
    let mut f = Fixture::new();
    let status = f.workspace.source_statuses().unwrap().remove(0);
    assert_eq!(
        (status.last_checked_tickets, status.tracked_tickets),
        (None, 0)
    );
    f.publish(issue(1, T0));
    f.publish(issue(2, T0));
    f.remote(|remote| remote.matching.push(1));
    f.refresh_at(T0);
    let status = f.workspace.source_statuses().unwrap().remove(0);
    assert_eq!(
        (status.last_checked_tickets, status.tracked_tickets),
        (Some(2), 2)
    );

    // One discovered issue is also tracked; another leaves discovery and its
    // direct read fails. A newly discovered issue counts once as well.
    f.publish(issue(3, T0));
    f.remote(|remote| {
        remote.matching.retain(|id| *id != 2);
        remote.deleted.push(2);
    });
    f.refresh_at(T1);
    let status = f.workspace.source_statuses().unwrap().remove(0);
    assert_eq!(status.health, SourceHealth::Partial);
    assert_eq!(
        (status.last_checked_tickets, status.tracked_tickets),
        (Some(3), 3)
    );
    assert_eq!(status.last_refreshed_at.as_deref(), Some(T1));
    assert_eq!(
        f.workspace.export().unwrap()["source_status"],
        serde_json::json!([])
    );

    // A single-ticket read is not a whole-provider run.
    f.workspace
        .refresh_sources(
            &f.engine,
            &RefreshOptions {
                ticket: Some("T-KQ1".into()),
                now: Some(T2.into()),
            },
        )
        .unwrap();
    let status = f.workspace.source_statuses().unwrap().remove(0);
    assert_eq!(
        (
            status.last_checked_tickets,
            status.last_refreshed_at.as_deref()
        ),
        (Some(3), Some(T1))
    );
    f.workspace.take_ownership("T-KQ2", None).unwrap();
    let status = f.workspace.source_statuses().unwrap().remove(0);
    assert_eq!(
        (status.last_checked_tickets, status.tracked_tickets),
        (Some(3), 2)
    );

    f.remote(|remote| remote.outage = Some(Failure::Unavailable));
    f.refresh_at(T3);
    let reopened = f.open_workspace().unwrap();
    let status = reopened.source_statuses().unwrap().remove(0);
    assert_eq!(
        (status.last_checked_tickets, status.tracked_tickets),
        (Some(3), 2)
    );
    assert_eq!(status.last_refreshed_at.as_deref(), Some(T1));
    assert!(status.error.is_some());
}

#[test]
fn older_serialized_source_status_defaults_the_added_fields() {
    let f = Fixture::new();
    let mut value = serde_json::to_value(&f.workspace.source_statuses().unwrap()[0]).unwrap();
    let object = value.as_object_mut().unwrap();
    object.remove("last_checked_tickets");
    object.remove("tracked_tickets");
    let status: ticketd_core::source::SourceStatus = serde_json::from_value(value).unwrap();
    assert_eq!(
        (status.last_checked_tickets, status.tracked_tickets),
        (None, 0)
    );
}

#[test]
fn migration_from_28_keeps_freshness_but_does_not_invent_a_count() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 28).unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO tickets (id, title, status) VALUES ('issue-1', 'Old ticket', 'Todo');
         INSERT INTO source_configurations (provider, configuration, account, contract_version)
           VALUES ('fake', '{\"repositories\":[\"o/r\"]}', 'octo', 1);
         INSERT INTO external_identities (ticket_id, provider, external_id, locator, display, url, origin)
           VALUES ('issue-1', 'fake', '1', 'o/r#1', 'o/r#1', 'https://example.test/o/r/issues/1', 'imported');
         INSERT INTO external_ownership (ticket_id, authority) VALUES ('issue-1', 'external');
         INSERT INTO source_sync (ticket_id, external_state) VALUES ('issue-1', 'open');",
    )
    .unwrap();
    db.execute(
        "INSERT INTO source_status (provider, last_refreshed_at) VALUES ('fake', ?1)",
        [T0],
    )
    .unwrap();
    drop(db);
    let migrated = Workspace::open(path).unwrap();
    let status = migrated.source_statuses().unwrap().remove(0);
    assert_eq!(status.last_refreshed_at.as_deref(), Some(T0));
    assert_eq!(
        (status.last_checked_tickets, status.tracked_tickets),
        (None, 1)
    );
}

#[test]
fn an_outage_marks_tickets_unavailable_since_the_first_failure_and_keeps_everything() {
    let mut f = Fixture::new();
    f.publish(issue(1, T0));
    f.refresh_at(T0);
    assert!(f.source(1).unavailable.is_none());

    f.remote(|r| r.outage = Some(Failure::Unavailable));
    let report = f.refresh_at(T1);
    assert_eq!(report.failures.len(), 2, "discovery and the ticket");
    let source = f.source(1);
    let unavailable = source.unavailable.clone().unwrap();
    assert_eq!(unavailable.code, "unavailable");
    assert_eq!(unavailable.since, T1);
    // Nothing is deleted, completed, or presented as refreshed.
    assert_eq!(source.last_refreshed_at.as_deref(), Some(T0));
    assert_eq!(source.last_attempt_at.as_deref(), Some(T1));
    let ticket = f.workspace.show_ticket("T-KQ1").unwrap();
    assert_eq!(ticket.status, Status::Todo);
    assert_eq!(ticket.title, "Issue 1");
    let metadata = f
        .workspace
        .find_ticket_metadata(
            &ticketd_core::TicketFilter::default(),
            Some(ticketd_core::MetadataSelection::Ids(std::slice::from_ref(
                &ticket.id,
            ))),
            true,
        )
        .unwrap();
    assert_eq!(
        serde_json::to_value(&metadata.items[0].source.as_ref().unwrap().unavailable).unwrap(),
        serde_json::to_value(&source.unavailable).unwrap()
    );

    // A second failure keeps the original "since".
    f.refresh_at(T2);
    assert_eq!(f.source(1).unavailable.unwrap().since, T1);

    // Recovery clears the state and advances freshness.
    f.remote(|r| r.outage = None);
    f.refresh_at(T3);
    let source = f.source(1);
    assert!(source.unavailable.is_none() && source.last_error.is_none());
    assert_eq!(source.last_refreshed_at.as_deref(), Some(T3));
    let metadata = f
        .workspace
        .find_ticket_metadata(
            &ticketd_core::TicketFilter::default(),
            Some(ticketd_core::MetadataSelection::Ids(std::slice::from_ref(
                &ticket.id,
            ))),
            true,
        )
        .unwrap();
    assert!(
        metadata.items[0]
            .source
            .as_ref()
            .unwrap()
            .unavailable
            .is_none()
    );
}

#[test]
fn a_failed_discovery_is_recorded_per_source_even_with_no_tracked_tickets() {
    let mut f = Fixture::new();
    f.remote(|r| r.outage = Some(Failure::Forbidden));
    f.refresh_at(T1);
    let status = f.workspace.source_statuses().unwrap().remove(0);
    assert_eq!(status.provider, "fake");
    assert_eq!(status.error.as_ref().unwrap().code, "forbidden");
    assert_eq!(status.failing_since.as_deref(), Some(T1));
    assert_eq!(status.last_attempt_at.as_deref(), Some(T1));
    assert_eq!(status.last_refreshed_at, None);

    f.remote(|r| r.outage = None);
    f.refresh_at(T2);
    let status = f.workspace.source_statuses().unwrap().remove(0);
    assert!(status.error.is_none() && status.failing_since.is_none());
    assert_eq!(status.last_refreshed_at.as_deref(), Some(T2));
}

#[test]
fn an_unreachable_source_is_not_an_empty_discovery_result() {
    let mut f = Fixture::new();
    f.publish(issue(1, T0));
    f.publish(issue(2, T0));
    f.refresh_at(T0);
    f.remote(|r| r.outage = Some(Failure::Unavailable));
    f.refresh_at(T1);
    assert_eq!(f.workspace.list_tickets().unwrap().len(), 2);
    let status = f.workspace.source_statuses().unwrap().remove(0);
    assert_eq!(status.unavailable_tickets, 2);
    assert_eq!(status.last_refreshed_at.as_deref(), Some(T0));
}

#[test]
fn a_rate_limit_is_delayed_not_unavailable_and_records_when_to_ask_again() {
    let mut f = Fixture::new();
    f.publish(issue(1, T0));
    f.refresh_at(T0);
    f.remote(|r| r.outage = Some(Failure::RateLimited(Some(600))));
    let report = f.refresh_at(T1);
    assert_eq!(report.failures[0].code, "rate_limited");
    assert_eq!(report.failures[0].retry_after_secs, Some(600));
    assert!(f.source(1).unavailable.is_none());
    assert_eq!(f.source(1).last_error.unwrap().code, "rate_limited");
    let status = f.workspace.source_statuses().unwrap().remove(0);
    assert_eq!(
        status.retry_after.as_deref(),
        Some("2026-02-01T00:20:00.000Z")
    );
    assert_eq!(status.unavailable_tickets, 0);
    // Only discovery was attempted; the limit stopped the per-ticket fetches.
    assert!(f.fake.0.lock().unwrap().fetch_calls.is_empty());
}

#[test]
fn a_deleted_or_revoked_issue_is_unavailable_alone_and_others_keep_refreshing() {
    let mut f = Fixture::new();
    f.publish(issue(1, T0));
    f.publish(issue(2, T0));
    f.refresh_at(T0);
    // Issue 1 leaves discovery scope but stays accessible; issue 2 is deleted.
    f.remote(|r| {
        r.matching.clear();
        r.deleted.push(2);
        let moved = r.issues.get_mut(&1).unwrap();
        moved.title = "Moved out of scope".into();
        moved.updated_at = T1.into();
    });
    f.refresh_at(T1);
    assert_eq!(
        f.workspace.show_ticket("T-KQ1").unwrap().title,
        "Moved out of scope"
    );
    assert!(f.source(1).unavailable.is_none());
    let gone = f.source(2).unavailable.unwrap();
    assert_eq!(gone.code, "not_found");
    assert_eq!(gone.since, T1);
    assert!(f.workspace.source_statuses().unwrap()[0].error.is_none());
}

#[test]
fn an_older_observation_never_regresses_confirmed_source_state() {
    let mut f = Fixture::new();
    f.publish(issue(1, T0));
    f.refresh_at(T0);
    let mut closed = issue(1, "2026-02-01T00:20:00.500Z");
    closed.state = ExternalState::named(StateCategory::Completed, "Closed");
    f.publish(closed);
    f.refresh_at(T2);
    assert_eq!(
        f.workspace.show_ticket("T-KQ1").unwrap().status,
        Status::Done
    );

    // A slower overlapping run delivers what it saw before the closure.
    f.remote(|r| {
        let stale = r.issues.get_mut(&1).unwrap();
        stale.state = ExternalState::named(StateCategory::Open, "Open");
        stale.updated_at = "2026-02-01T00:20:00Z".into();
        stale.title = "Stale title".into();
    });
    f.refresh_at(T3);
    let ticket = f.workspace.show_ticket("T-KQ1").unwrap();
    assert_eq!(ticket.status, Status::Done);
    assert_eq!(ticket.title, "Issue 1");

    f.remote(|r| r.issues.get_mut(&1).unwrap().updated_at = "unknown".into());
    let report = f.refresh_at(T3);
    assert!(
        report.failures.iter().any(|failure| {
            failure.code == "protocol" && failure.message.contains("updated_at")
        })
    );
    let ticket = f.workspace.show_ticket("T-KQ1").unwrap();
    assert_eq!(ticket.status, Status::Done);
    assert_eq!(ticket.title, "Issue 1");
}

#[test]
fn a_dated_observation_repairs_an_undated_cached_issue() {
    let mut f = Fixture::new();
    f.publish(issue(1, T0));
    f.refresh_at(T0);
    let cache = rusqlite::Connection::open(f.dir.path().join("workspace.sqlite3")).unwrap();
    cache
        .execute("UPDATE source_sync SET external_updated_at = 'unknown'", [])
        .unwrap();
    drop(cache);

    let mut closed = issue(1, T1);
    closed.state = ExternalState::named(StateCategory::Completed, "Closed");
    f.publish(closed);
    f.refresh_at(T1);
    assert_eq!(
        f.workspace.show_ticket("T-KQ1").unwrap().status,
        Status::Done
    );
}

#[test]
fn a_rate_limit_persists_a_hold_that_survives_a_restart() {
    let mut f = Fixture::new();
    f.publish(issue(1, T0));
    f.refresh_at(T0);
    assert_eq!(f.workspace.source_hold_until().unwrap(), None);
    f.remote(|r| r.outage = Some(Failure::RateLimited(Some(600))));
    f.refresh_at(T1);
    let calls = f.fake.0.lock().unwrap().discover_calls;
    assert_eq!(
        f.workspace.source_hold_until().unwrap(),
        Some(DAY + 20 * 60)
    );

    // A new process starts 100 seconds before the hold ends.
    let clock = ManualClock::at(DAY + 20 * 60 - 100);
    let restarted = coordinator(&clock);
    let open = || f.open_workspace();
    assert!(matches!(
        restarted.tick(&f.engine, &open).unwrap(),
        Run::Skipped(Skip::NotDue { in_secs: 100 })
    ));
    assert_eq!(
        f.fake.0.lock().unwrap().discover_calls,
        calls,
        "no new attempt"
    );
}

#[test]
fn a_successful_refresh_clears_a_future_rate_limit_hold() {
    let mut f = Fixture::new();
    f.publish(issue(1, T0));
    f.refresh_at(T0);
    f.remote(|r| r.outage = Some(Failure::RateLimited(Some(1800))));
    assert_eq!(f.refresh_at(T0).failures[0].code, "rate_limited");
    assert_eq!(
        f.workspace.source_hold_until().unwrap(),
        Some(DAY + 30 * 60)
    );
    f.remote(|r| r.outage = None);

    // A single-ticket refresh is not a full-provider read and leaves the hold intact.
    assert!(
        f.workspace
            .refresh_sources(
                &f.engine,
                &RefreshOptions {
                    ticket: Some("T-KQ1".into()),
                    now: Some(T1.into()),
                },
            )
            .unwrap()
            .failures
            .is_empty()
    );
    assert_eq!(
        f.workspace.source_hold_until().unwrap(),
        Some(DAY + 30 * 60)
    );

    // A full refresh succeeds and clears the future hold immediately.
    assert!(f.refresh_at(T1).failures.is_empty());
    let status = f.workspace.source_statuses().unwrap().remove(0);
    assert_eq!(status.health, SourceHealth::Synced);
    assert_eq!(status.last_refreshed_at.as_deref(), Some(T1));
    assert!(status.error.is_none());
    assert_eq!(status.retry_after, None);
    assert_eq!(f.workspace.source_hold_until().unwrap(), None);
}

#[test]
fn a_rate_limit_beyond_one_hour_is_clamped_and_none_uses_the_five_minute_default() {
    let mut f = Fixture::new();
    f.publish(issue(1, T0));
    f.refresh_at(T0);

    f.remote(|r| r.outage = Some(Failure::RateLimited(None)));
    let default_report = f.refresh_at(T0);
    assert_eq!(default_report.failures[0].retry_after_secs, Some(300));
    assert_eq!(f.workspace.source_hold_until().unwrap(), Some(DAY + 300));

    // A ten-year retry-after (or u64::MAX) is capped to 1 hour (3600s).
    for huge in [315_360_000, u64::MAX] {
        f.remote(|r| r.outage = Some(Failure::RateLimited(Some(huge))));
        let report = f.refresh_at(T1);
        assert_eq!(report.failures[0].code, "rate_limited");
        assert_eq!(report.failures[0].retry_after_secs, Some(3600));
        let status = f.workspace.source_statuses().unwrap().remove(0);
        assert_eq!(status.health, SourceHealth::Delayed);
        assert_eq!(
            status.retry_after.as_deref(),
            Some("2026-02-01T01:10:00.000Z")
        );
        assert_eq!(f.workspace.source_hold_until().unwrap(), Some(DAY + 4200));
    }

    // A manual refresh via the coordinator clears both the persisted hold and backoff.
    let clock = ManualClock::at(DAY + 900);
    let coordinator = coordinator(&clock);
    let open = || f.open_workspace();
    assert_eq!(
        not_due_in(coordinator.tick(&f.engine, &open).unwrap()),
        3300
    );
    f.remote(|r| r.outage = None);
    assert!(
        coordinator
            .refresh_now(&f.engine, &open, None)
            .unwrap()
            .failures
            .is_empty()
    );
    assert_eq!(f.workspace.source_hold_until().unwrap(), None);
    assert_eq!(not_due_in(coordinator.tick(&f.engine, &open).unwrap()), 300);
}

#[test]
fn a_restored_local_hold_without_attempt_metadata_is_delayed() {
    let f = Fixture::new();
    let destination = f.dir.path().join("workspace.sqlite3");
    let portable = f.dir.path().join("portable.sqlite3");
    ticketd_core::create_workspace_at_format_version(&portable, 134).unwrap();
    drop(f.workspace);
    {
        let legacy = rusqlite::Connection::open(&destination).unwrap();
        legacy
            .execute(
                "INSERT INTO source_connection_status (connection_id, retry_after)
                 VALUES ('fake', '2026-02-01T01:00:00.000Z')",
                [],
            )
            .unwrap();
    }

    Workspace::restore(&destination, &portable).unwrap();
    let workspace = Workspace::open(destination).unwrap();
    let status = workspace.source_statuses().unwrap().remove(0);
    assert_eq!(status.last_attempt_at, None);
    assert_eq!(status.last_refreshed_at, None);
    assert_eq!(
        status.retry_after.as_deref(),
        Some("2026-02-01T01:00:00.000Z")
    );
    assert_eq!(status.health, SourceHealth::Delayed);
}

#[test]
fn a_preexisting_multi_year_hold_in_sqlite_is_capped_when_scheduled() {
    let f = Fixture::new();
    f.publish(issue(1, T0));
    {
        let conn = rusqlite::Connection::open(f.dir.path().join("workspace.sqlite3")).unwrap();
        conn.execute(
            "INSERT INTO source_connection_status (connection_id, last_attempt_at, error_code, error_message, retry_after)
             VALUES ('fake', ?1, 'rate_limited', 'legacy 10-year hold', '2036-02-01T00:00:00.000Z')",
            [T0],
        )
        .unwrap();
    }

    let clock = ManualClock::at(DAY);
    let first = coordinator(&clock);
    let open = || f.open_workspace();

    // The first tick persists the healed 1-hour deadline in SQLite so both status
    // reads and restarted coordinators agree on it.
    assert_eq!(not_due_in(first.tick(&f.engine, &open).unwrap()), 3600);
    assert_eq!(f.workspace.source_hold_until().unwrap(), Some(DAY + 3600));
    let status = f.workspace.source_statuses().unwrap().remove(0);
    assert_eq!(
        status.retry_after.as_deref(),
        Some("2026-02-01T01:00:00.000Z")
    );

    // Even a brand-new coordinator after a restart continues counting down the
    // persisted 1-hour deadline rather than starting a fresh 1-hour wait.
    clock.advance(1800);
    let restarted = coordinator(&clock);
    assert_eq!(not_due_in(restarted.tick(&f.engine, &open).unwrap()), 1800);
    clock.advance(1800);
    let report = ran(restarted.tick(&f.engine, &open).unwrap());
    assert!(report.failures.is_empty());
    assert_eq!(report.imported, vec!["T-KQ1".to_owned()]);
    assert_eq!(f.workspace.source_hold_until().unwrap(), None);
}

#[test]
fn a_preexisting_90_minute_hold_in_sqlite_fires_at_one_hour_not_90_minutes() {
    let f = Fixture::new();
    f.publish(issue(1, T0));
    {
        let conn = rusqlite::Connection::open(f.dir.path().join("workspace.sqlite3")).unwrap();
        conn.execute(
            "INSERT INTO source_connection_status (connection_id, last_attempt_at, error_code, error_message, retry_after)
             VALUES ('fake', ?1, 'rate_limited', 'legacy 90m hold', '2026-02-01T01:30:00.000Z')",
            [T0],
        )
        .unwrap();
    }

    let clock = ManualClock::at(DAY);
    let first = coordinator(&clock);
    let open = || f.open_workspace();

    // First sight persists the 1-hour deadline (t = 60m) back into SQLite.
    assert_eq!(not_due_in(first.tick(&f.engine, &open).unwrap()), 3600);
    assert_eq!(f.workspace.source_hold_until().unwrap(), Some(DAY + 3600));
    let status = f.workspace.source_statuses().unwrap().remove(0);
    assert_eq!(
        status.retry_after.as_deref(),
        Some("2026-02-01T01:00:00.000Z")
    );

    // At t = 30m, both the active coordinator and a restarted one fire at t = 60m.
    clock.advance(1800);
    assert_eq!(not_due_in(first.tick(&f.engine, &open).unwrap()), 1800);
    let restarted = coordinator(&clock);
    assert_eq!(not_due_in(restarted.tick(&f.engine, &open).unwrap()), 1800);
    clock.advance(1800);
    let report = ran(restarted.tick(&f.engine, &open).unwrap());
    assert!(report.failures.is_empty());
    assert_eq!(report.imported, vec!["T-KQ1".to_owned()]);
    assert_eq!(f.workspace.source_hold_until().unwrap(), None);
}

#[test]
fn one_unreadable_issue_neither_stops_the_others_nor_backs_off_the_source() {
    let mut f = Fixture::new();
    for id in 1..=3 {
        f.publish(issue(id, T0));
    }
    f.refresh_at(T0);
    // All three leave the discovery rules. Issue 1 now answers unusably; issue 2 was closed.
    f.remote(|r| {
        r.matching.clear();
        r.broken.push(1);
        let closed = r.issues.get_mut(&2).unwrap();
        closed.state = ExternalState::named(StateCategory::Completed, "Closed");
        closed.updated_at = T1.into();
    });
    let report = f.refresh_at(T1);
    assert_eq!(
        f.workspace.show_ticket("T-KQ2").unwrap().status,
        Status::Done
    );
    assert!(f.source(2).unavailable.is_none() && f.source(3).unavailable.is_none());
    let own = f.source(1).unavailable.unwrap();
    assert_eq!(own.code, "protocol");
    assert!(!own.message.contains("not refreshed"), "{}", own.message);
    assert!(!report.interrupted_by_source());
    let status = f.workspace.source_statuses().unwrap().remove(0);
    assert!(status.error.is_none());
    assert_eq!(status.health, SourceHealth::Partial);
    assert_eq!(status.unavailable_tickets, 1);
}

#[test]
fn an_unreadable_repository_is_skipped_visibly_without_stopping_discovery() {
    let mut f = Fixture::new();
    f.publish(issue(1, T0));
    f.remote(|r| r.inaccessible = vec!["o/gone".into()]);
    let report = f.refresh_at(T0);
    assert_eq!(report.imported, vec!["T-KQ1".to_owned()]);
    assert_eq!(report.failures.len(), 1);
    assert_eq!(report.failures[0].scope, FailureScope::Partition);
    assert!(!report.interrupted_by_source());
    let status = f.workspace.source_statuses().unwrap().remove(0);
    assert_eq!(status.health, SourceHealth::Partial);
    assert!(status.partial_message.unwrap().contains("o/gone"));
    assert!(status.error.is_none());

    f.remote(|r| r.inaccessible.clear());
    f.refresh_at(T1);
    let status = f.workspace.source_statuses().unwrap().remove(0);
    assert_eq!(status.health, SourceHealth::Synced);
    assert!(status.partial_message.is_none());
}

#[test]
fn a_failure_from_a_run_that_started_earlier_never_overwrites_a_newer_confirmation() {
    let mut f = Fixture::new();
    f.publish(issue(1, T0));
    f.refresh_at(T0);
    f.publish(issue(2, T0));
    // The run that started at T2 confirms the ticket and commits first.
    f.refresh_at(T2);
    // The slower run, which started at T1 and failed, commits last.
    f.remote(|r| r.outage = Some(Failure::Unavailable));
    f.refresh_at(T1);
    let source = f.source(1);
    assert!(source.unavailable.is_none() && source.last_error.is_none());
    assert_eq!(source.last_refreshed_at.as_deref(), Some(T2));
    let status = f.workspace.source_statuses().unwrap().remove(0);
    assert!(status.error.is_none() && status.failing_since.is_none());
    assert_eq!(status.last_attempt_at.as_deref(), Some(T2));
    assert_eq!(status.health, SourceHealth::Synced);
    assert_eq!(status.last_checked_tickets, Some(2));
}

#[test]
fn an_older_full_refresh_records_its_result_without_clearing_a_newer_ticket_hold() {
    let mut f = Fixture::new();
    f.publish(issue(1, T0));
    f.refresh_at(T0);

    // Keep an old full-run error so the newer hold must be visible beside it.
    f.remote(|remote| remote.outage = Some(Failure::Unavailable));
    f.refresh_at(T0);
    f.remote(|remote| remote.outage = Some(Failure::RateLimited(Some(3600))));
    let options = RefreshOptions {
        ticket: Some("T-KQ1".into()),
        now: Some(T2.into()),
    };
    let report = f.workspace.refresh_sources(&f.engine, &options).unwrap();
    assert_eq!(report.retry_after_secs(), Some(3600));
    assert_eq!(f.workspace.source_hold_until().unwrap(), Some(DAY + 4800));
    let before = f.workspace.source_statuses().unwrap().remove(0);
    assert_eq!(before.last_attempt_at.as_deref(), Some(T0));
    assert_eq!(before.health, SourceHealth::Delayed);

    // The full refresh started earlier but saves a successful read last.
    f.publish(issue(2, T1));
    f.remote(|remote| remote.outage = None);
    assert!(f.refresh_at(T1).failures.is_empty());
    assert_eq!(f.workspace.source_hold_until().unwrap(), Some(DAY + 4800));
    let after = f.workspace.source_statuses().unwrap().remove(0);
    assert_eq!(after.last_attempt_at.as_deref(), Some(T1));
    assert_eq!(after.last_refreshed_at.as_deref(), Some(T1));
    assert_eq!(after.last_checked_tickets, Some(2));
    assert_eq!(after.health, SourceHealth::Delayed);
    assert!(after.error.is_none() && after.failing_since.is_none());

    assert!(f.refresh_at(T3).failures.is_empty());
    assert_eq!(f.workspace.source_hold_until().unwrap(), None);

    // A late failure from an attempt older than the manual success changes no hold.
    f.remote(|remote| remote.outage = Some(Failure::RateLimited(Some(3600))));
    let report = f.workspace.refresh_sources(&f.engine, &options).unwrap();
    assert_eq!(report.retry_after_secs(), Some(3600));
    assert_eq!(f.workspace.source_hold_until().unwrap(), None);
}

#[test]
fn a_portable_restore_keeps_the_local_hold_order() {
    let mut f = Fixture::new();
    f.publish(issue(1, T0));
    f.refresh_at(T0);
    f.remote(|remote| remote.outage = Some(Failure::RateLimited(Some(3600))));
    f.workspace
        .refresh_sources(
            &f.engine,
            &RefreshOptions {
                ticket: Some("T-KQ1".into()),
                now: Some(T2.into()),
            },
        )
        .unwrap();

    let destination = f.dir.path().join("workspace.sqlite3");
    let previous_format = f.dir.path().join("portable-before-hold-order.sqlite3");
    ticketd_core::create_workspace_at_format_version(&previous_format, 134).unwrap();
    drop(f.workspace);
    Workspace::restore(&destination, &previous_format).unwrap();
    f.workspace = Workspace::open(destination).unwrap();
    assert_eq!(f.workspace.source_hold_until().unwrap(), Some(DAY + 4800));

    f.remote(|remote| remote.outage = None);
    assert!(f.refresh_at(T1).failures.is_empty());
    assert_eq!(f.workspace.source_hold_until().unwrap(), Some(DAY + 4800));
    assert!(f.refresh_at(T3).failures.is_empty());
    assert_eq!(f.workspace.source_hold_until().unwrap(), None);
}

#[test]
fn the_core_states_how_each_source_is_doing() {
    let mut f = Fixture::new();
    f.publish(issue(1, T0));
    let health = |f: &Fixture| f.workspace.source_statuses().unwrap().remove(0).health;
    assert_eq!(health(&f), SourceHealth::Waiting);
    f.refresh_at(T0);
    assert_eq!(health(&f), SourceHealth::Synced);
    f.remote(|r| r.outage = Some(Failure::RateLimited(Some(60))));
    f.refresh_at(T1);
    assert_eq!(health(&f), SourceHealth::Delayed);
    f.remote(|r| r.outage = Some(Failure::Unavailable));
    f.refresh_at(T2);
    assert_eq!(health(&f), SourceHealth::Unavailable);
    f.remote(|r| r.outage = None);
    f.refresh_at(T3);
    assert_eq!(health(&f), SourceHealth::Synced);
    // One deleted issue is a partial result, never an unavailable source.
    f.remote(|r| {
        r.matching.clear();
        r.deleted.push(1);
    });
    f.refresh_at("2026-02-01T00:40:00Z");
    assert_eq!(health(&f), SourceHealth::Partial);
}

#[test]
fn retrying_one_ticket_does_not_reset_the_schedule_of_the_full_refresh() {
    let f = Fixture::new();
    f.publish(issue(1, T0));
    let clock = ManualClock::default();
    let coordinator = coordinator(&clock);
    let open = || f.open_workspace();
    ran(coordinator.tick(&f.engine, &open).unwrap());
    f.remote(|r| r.outage = Some(Failure::Unavailable));
    clock.advance(300);
    ran(coordinator.tick(&f.engine, &open).unwrap());
    assert_eq!(not_due_in(coordinator.tick(&f.engine, &open).unwrap()), 600);

    // The source recovers and the person retries one ticket.
    f.remote(|r| r.outage = None);
    coordinator
        .refresh_now(&f.engine, &open, Some("T-KQ1"))
        .unwrap();
    assert_eq!(
        not_due_in(coordinator.tick(&f.engine, &open).unwrap()),
        600,
        "the full refresh keeps its own schedule"
    );
}

// ---- coordination ----

#[derive(Clone, Default)]
struct ManualClock(Arc<AtomicU64>);
impl Clock for ManualClock {
    fn now_secs(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}
impl ManualClock {
    fn at(secs: u64) -> Self {
        Self(Arc::new(AtomicU64::new(secs)))
    }
    fn advance(&self, secs: u64) {
        self.0.fetch_add(secs, Ordering::SeqCst);
    }
}

fn coordinator(clock: &ManualClock) -> RefreshCoordinator {
    RefreshCoordinator::new(
        Arc::new(clock.clone()),
        RefreshPolicy {
            interval_secs: 300,
            max_backoff_secs: 3600,
        },
    )
}

// A helper, so Clippy does not exempt its panic like it does a #[test] function's.
#[allow(clippy::panic)]
fn ran<T>(run: Run<T>) -> T {
    match run {
        Run::Ran(value) => value,
        Run::Skipped(skip) => panic!("skipped: {skip:?}"),
    }
}

#[allow(clippy::panic)]
fn not_due_in<T>(run: Run<T>) -> u64 {
    match run {
        Run::Skipped(Skip::NotDue { in_secs }) => in_secs,
        _ => panic!("expected a skipped run"),
    }
}

#[test]
fn startup_runs_immediately_then_waits_one_interval() {
    let f = Fixture::new();
    f.publish(issue(1, T0));
    let clock = ManualClock::default();
    let coordinator = coordinator(&clock);
    let open = || f.open_workspace();

    let report = ran(coordinator.tick(&f.engine, &open).unwrap());
    assert_eq!(report.imported, vec!["T-KQ1".to_owned()]);
    let before = f.fake.0.lock().unwrap().discover_calls;
    assert_eq!(not_due_in(coordinator.tick(&f.engine, &open).unwrap()), 300);
    clock.advance(299);
    assert_eq!(not_due_in(coordinator.tick(&f.engine, &open).unwrap()), 1);
    clock.advance(1);
    ran(coordinator.tick(&f.engine, &open).unwrap());
    assert_eq!(f.fake.0.lock().unwrap().discover_calls, before + 1);
}

#[test]
fn failures_back_off_without_a_tight_retry_loop_and_recovery_resets() {
    let f = Fixture::new();
    f.publish(issue(1, T0));
    let clock = ManualClock::default();
    let coordinator = coordinator(&clock);
    let open = || f.open_workspace();
    f.remote(|r| r.outage = Some(Failure::Unavailable));

    ran(coordinator.tick(&f.engine, &open).unwrap());
    for expected in [600, 1200, 2400, 3600, 3600] {
        assert_eq!(
            not_due_in(coordinator.tick(&f.engine, &open).unwrap()),
            expected
        );
        clock.advance(expected);
        ran(coordinator.tick(&f.engine, &open).unwrap());
    }
    f.remote(|r| r.outage = None);
    clock.advance(3600);
    ran(coordinator.tick(&f.engine, &open).unwrap());
    assert_eq!(not_due_in(coordinator.tick(&f.engine, &open).unwrap()), 300);
}

#[test]
fn a_rate_limit_hold_starts_when_the_tracker_replies() {
    let f = Fixture::new();
    let clock = ManualClock::at(DAY);
    let coordinator = coordinator(&clock);
    let open = || {
        assert!(
            coordinator.is_refreshing(),
            "take the refresh slot before reading the schedule"
        );
        f.open_workspace()
    };
    let remote_clock = clock.clone();
    f.remote(|r| {
        r.before_discovery = Some(Arc::new(move || remote_clock.advance(120)));
        r.outage = Some(Failure::RateLimited(Some(1800)));
    });
    ran(coordinator.tick(&f.engine, &open).unwrap());
    assert_eq!(
        f.workspace.source_hold_until().unwrap(),
        Some(DAY + 120 + 1800)
    );
    assert!(!coordinator.is_refreshing());
}

#[test]
fn a_rate_limit_delays_the_next_run_by_what_the_source_asked() {
    let f = Fixture::new();
    f.publish(issue(1, T0));
    let clock = ManualClock::default();
    let coordinator = coordinator(&clock);
    let open = || f.open_workspace();
    f.remote(|r| r.outage = Some(Failure::RateLimited(Some(1800))));
    ran(coordinator.tick(&f.engine, &open).unwrap());
    assert_eq!(
        not_due_in(coordinator.tick(&f.engine, &open).unwrap()),
        1800
    );
}

#[test]
fn a_full_refresh_from_another_workspace_resets_the_desktop_schedule() {
    let f = Fixture::new();
    f.publish(issue(1, T0));
    let clock = ManualClock::at(DAY);
    let coordinator = coordinator(&clock);
    let open = || f.open_workspace();
    f.remote(|r| r.outage = Some(Failure::RateLimited(Some(3600))));
    ran(coordinator.tick(&f.engine, &open).unwrap());
    assert_eq!(
        not_due_in(coordinator.tick(&f.engine, &open).unwrap()),
        3600
    );

    clock.advance(60);
    f.remote(|r| r.outage = None);
    let mut cli = f.open_workspace().unwrap();
    let report = cli
        .refresh_sources(
            &f.engine,
            &RefreshOptions {
                ticket: None,
                now: Some("2026-02-01T00:01:00Z".into()),
            },
        )
        .unwrap();
    assert!(report.failures.is_empty());
    assert_eq!(cli.source_hold_until().unwrap(), None);
    assert_eq!(not_due_in(coordinator.tick(&f.engine, &open).unwrap()), 300);
    clock.advance(300);
    ran(coordinator.tick(&f.engine, &open).unwrap());
}

#[test]
fn a_late_desktop_failure_cannot_back_off_after_a_newer_full_refresh() {
    let f = Fixture::new();
    f.publish(issue(1, T0));
    let clock = ManualClock::at(DAY);
    let coordinator = coordinator(&clock);
    let open = || f.open_workspace();
    let cli_clock = clock.clone();
    let cli_path = f.dir.path().join("workspace.sqlite3");
    let fake = f.fake.clone();
    f.remote(|remote| {
        remote.before_discovery = Some(Arc::new(move || {
            cli_clock.advance(60);
            let mut engine = Engine::new();
            engine.register_source(Box::new(fake.clone())).unwrap();
            let mut cli = Workspace::open(&cli_path).unwrap();
            let report = cli
                .refresh_sources(
                    &engine,
                    &RefreshOptions {
                        ticket: None,
                        now: Some("2026-02-01T00:01:00Z".into()),
                    },
                )
                .unwrap();
            assert!(report.failures.is_empty());
            fake.0.lock().unwrap().outage = Some(Failure::RateLimited(Some(3600)));
        }));
    });

    let old = ran(coordinator.tick(&f.engine, &open).unwrap());
    assert_eq!(old.retry_after_secs(), Some(3600));
    assert_eq!(f.workspace.source_hold_until().unwrap(), None);
    assert_eq!(not_due_in(coordinator.tick(&f.engine, &open).unwrap()), 300);
    clock.advance(300);
    f.remote(|remote| remote.outage = Some(Failure::Unavailable));
    ran(coordinator.tick(&f.engine, &open).unwrap());
    assert_eq!(not_due_in(coordinator.tick(&f.engine, &open).unwrap()), 600);
}

#[test]
fn a_missing_ticket_alone_does_not_back_off_the_schedule() {
    let f = Fixture::new();
    f.publish(issue(1, T0));
    let clock = ManualClock::default();
    let coordinator = coordinator(&clock);
    let open = || f.open_workspace();
    ran(coordinator.tick(&f.engine, &open).unwrap());
    f.remote(|r| {
        r.deleted.push(1);
        r.matching.clear();
    });
    clock.advance(300);
    let report = ran(coordinator.tick(&f.engine, &open).unwrap());
    assert_eq!(report.failures.len(), 1);
    assert_eq!(not_due_in(coordinator.tick(&f.engine, &open).unwrap()), 300);
}

#[test]
fn a_manual_refresh_overlapping_a_running_one_waits_instead_of_interleaving() {
    use std::sync::mpsc;
    let clock = ManualClock::default();
    let coordinator = Arc::new(coordinator(&clock));
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (waiting_tx, waiting_rx) = mpsc::channel::<()>();
    let order = Arc::new(Mutex::new(Vec::new()));
    let background = {
        let coordinator = Arc::clone(&coordinator);
        let order = Arc::clone(&order);
        thread::spawn(move || {
            coordinator.run_if_due(|| {
                started_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                order.lock().unwrap().push("background");
                Ok(RefreshReport::default())
            })
        })
    };
    started_rx.recv().unwrap();
    assert!(coordinator.is_refreshing());
    // A periodic tick during a run is skipped, never queued or run twice.
    assert!(matches!(
        coordinator
            .run_if_due(|| panic!("must not run while another refresh is running"))
            .unwrap(),
        Run::Skipped(Skip::Running)
    ));
    let manual = {
        let coordinator = Arc::clone(&coordinator);
        let order = Arc::clone(&order);
        thread::spawn(move || {
            waiting_tx.send(()).unwrap();
            coordinator
                .run_now(|| {
                    order.lock().unwrap().push("manual");
                    Ok(RefreshReport::default())
                })
                .unwrap()
        })
    };
    // The manual refresh is on its way to the coordinator. If it did not wait for
    // the running one it would record itself before the background run is released.
    waiting_rx.recv().unwrap();
    release_tx.send(()).unwrap();
    background.join().unwrap().unwrap();
    manual.join().unwrap();
    assert_eq!(*order.lock().unwrap(), vec!["background", "manual"]);
    assert!(!coordinator.is_refreshing());
}

#[test]
fn a_queued_manual_refresh_can_be_canceled_before_the_running_one_finishes() {
    use std::{sync::mpsc, time::Duration};
    let coordinator = Arc::new(coordinator(&ManualClock::default()));
    let (running_tx, running_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let background = {
        let coordinator = coordinator.clone();
        thread::spawn(move || {
            coordinator.run_now(|| {
                running_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                Ok(RefreshReport::default())
            })
        })
    };
    running_rx.recv().unwrap();
    let control = ticketd_core::source::RefreshControl::default();
    let engine = Engine::new().with_refresh_control(control.clone());
    let (result_tx, result_rx) = mpsc::channel();
    let foreground = {
        let coordinator = coordinator.clone();
        thread::spawn(move || {
            let result = coordinator.refresh_now(
                &engine,
                &|| -> Result<Workspace, ticketd_core::Error> {
                    panic!("a canceled queued refresh must not open its Workspace");
                },
                None,
            );
            result_tx.send(result).unwrap();
        })
    };
    control.cancel();
    let result = result_rx.recv_timeout(Duration::from_secs(2));
    release_tx.send(()).unwrap();
    background.join().unwrap().unwrap();
    foreground.join().unwrap();
    assert!(matches!(
        result.unwrap(),
        Err(ticketd_core::Error::Source(
            ticketd_core::source::SourceError::RefreshCanceled
        ))
    ));
}

#[test]
fn a_manual_refresh_failure_still_backs_off_and_a_success_reschedules() {
    let f = Fixture::new();
    f.publish(issue(1, T0));
    let clock = ManualClock::default();
    let coordinator = coordinator(&clock);
    let open = || f.open_workspace();
    f.remote(|r| r.outage = Some(Failure::Unavailable));
    let report = coordinator.refresh_now(&f.engine, &open, None).unwrap();
    assert!(!report.failures.is_empty());
    assert_eq!(not_due_in(coordinator.tick(&f.engine, &open).unwrap()), 600);

    f.remote(|r| r.outage = None);
    coordinator.refresh_now(&f.engine, &open, None).unwrap();
    assert_eq!(not_due_in(coordinator.tick(&f.engine, &open).unwrap()), 300);
}

// ---- overlapping refresh ordering ----

fn engine_for(fake: &FakeSource) -> Engine {
    let mut engine = Engine::new();
    engine.register_source(Box::new(fake.clone())).unwrap();
    engine
}

fn live_refresh(workspace: &mut Workspace, engine: &Engine, ticket: Option<&str>) -> RefreshReport {
    workspace
        .refresh_sources(
            engine,
            &RefreshOptions {
                ticket: ticket.map(str::to_owned),
                now: None,
            },
        )
        .unwrap()
}

fn wait_for_release(
    entered: std::sync::mpsc::Sender<()>,
    release: std::sync::mpsc::Receiver<()>,
) -> Arc<dyn Fn() + Send + Sync> {
    let release = Mutex::new(Some(release));
    Arc::new(move || {
        entered.send(()).unwrap();
        release
            .lock()
            .unwrap()
            .take()
            .unwrap()
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
    })
}

fn unavailable_history_entries(workspace: &Workspace, reference: &str) -> Vec<String> {
    workspace
        .ticket_history(reference)
        .unwrap()
        .into_iter()
        .filter(|entry| entry.kind == "source_unavailable")
        .map(|entry| entry.to_value)
        .collect()
}

fn copy_remote_into(from: &FakeSource, to: &FakeSource) {
    let source = from.0.lock().unwrap();
    let mut target = to.0.lock().unwrap();
    target.issues = source.issues.clone();
    target.matching = source.matching.clone();
}

#[test]
fn late_successful_refresh_keeps_newer_unavailable_warning_and_allows_takeover() {
    use std::{sync::mpsc, time::Duration};
    let mut f = Fixture::new();
    f.publish(issue(1, T0));
    live_refresh(&mut f.workspace, &f.engine, None);
    let path = f.dir.path().join("workspace.sqlite3");

    let fake_a = FakeSource::default();
    copy_remote_into(&f.fake, &fake_a);
    let (a_entered_tx, a_entered_rx) = mpsc::channel();
    let (a_release_tx, a_release_rx) = mpsc::channel();
    fake_a.0.lock().unwrap().after_discovery = Some(wait_for_release(a_entered_tx, a_release_rx));

    let path_a = path.clone();
    let thread_a = thread::spawn(move || {
        let engine_a = engine_for(&fake_a);
        let mut ws_a = Workspace::open(path_a).unwrap();
        live_refresh(&mut ws_a, &engine_a, None)
    });
    a_entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();

    // B starts after A, sees issue 1 deleted (not_found), and commits first.
    let fake_b = FakeSource::default();
    fake_b.0.lock().unwrap().deleted.push(1);
    let engine_b = engine_for(&fake_b);
    let mut ws_b = Workspace::open(&path).unwrap();
    live_refresh(&mut ws_b, &engine_b, None);
    let b_source = ws_b.show_ticket("T-KQ1").unwrap().source.unwrap();
    assert_eq!(b_source.unavailable.as_ref().unwrap().code, "not_found");
    assert_eq!(b_source.discovery_matches, Some(false));
    drop(ws_b);

    // Release A so its older successful read arrives late.
    a_release_tx.send(()).unwrap();
    thread_a.join().unwrap();

    let mut reopened = Workspace::open(&path).unwrap();
    let after = reopened.show_ticket("T-KQ1").unwrap().source.unwrap();
    assert_eq!(after.unavailable.as_ref().unwrap().code, "not_found");
    assert_eq!(after.last_attempt_at, b_source.last_attempt_at);
    assert_eq!(after.discovery_matches, Some(false));
    assert_eq!(
        unavailable_history_entries(&reopened, "T-KQ1"),
        vec!["not_found"]
    );
    let taken = reopened.take_ownership("T-KQ1", None).unwrap();
    assert_eq!(
        taken.source.unwrap().ownership,
        ticketd_core::source::Ownership::Local
    );
}

#[test]
fn reverse_completion_order_records_warning_and_later_success_clears_it() {
    use std::{sync::mpsc, time::Duration};
    let mut f = Fixture::new();
    f.publish(issue(1, T0));
    live_refresh(&mut f.workspace, &f.engine, None);
    let path = f.dir.path().join("workspace.sqlite3");

    // A starts first (success with updated title) and finishes first.
    let fake_a = FakeSource::default();
    copy_remote_into(&f.fake, &fake_a);
    let mut updated_a = issue(1, T1);
    updated_a.title = "Issue 1 from A".into();
    fake_a.0.lock().unwrap().issues.insert(1, updated_a);
    let (a_entered_tx, a_entered_rx) = mpsc::channel();
    let (a_release_tx, a_release_rx) = mpsc::channel();
    fake_a.0.lock().unwrap().before_discovery = Some(wait_for_release(a_entered_tx, a_release_rx));

    let path_a = path.clone();
    let thread_a = thread::spawn(move || {
        let engine_a = engine_for(&fake_a);
        let mut ws_a = Workspace::open(path_a).unwrap();
        live_refresh(&mut ws_a, &engine_a, None)
    });
    a_entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();

    // B starts second (will report not_found) and finishes after A.
    let fake_b = FakeSource::default();
    fake_b.0.lock().unwrap().deleted.push(1);
    let (b_entered_tx, b_entered_rx) = mpsc::channel();
    let (b_release_tx, b_release_rx) = mpsc::channel();
    fake_b.0.lock().unwrap().before_discovery = Some(wait_for_release(b_entered_tx, b_release_rx));

    let path_b = path.clone();
    let thread_b = thread::spawn(move || {
        let engine_b = engine_for(&fake_b);
        let mut ws_b = Workspace::open(path_b).unwrap();
        live_refresh(&mut ws_b, &engine_b, None)
    });
    b_entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();

    // Release A first so A completes before B.
    a_release_tx.send(()).unwrap();
    thread_a.join().unwrap();
    let mid = Workspace::open(&path).unwrap();
    let mid_ticket = mid.show_ticket("T-KQ1").unwrap();
    assert_eq!(mid_ticket.title, "Issue 1 from A");
    assert!(mid_ticket.source.unwrap().unavailable.is_none());
    drop(mid);

    // Release B second so B records the warning cleanly.
    b_release_tx.send(()).unwrap();
    thread_b.join().unwrap();
    let after_b = Workspace::open(&path).unwrap();
    let b_ticket = after_b.show_ticket("T-KQ1").unwrap();
    assert_eq!(b_ticket.title, "Issue 1 from A");
    assert_eq!(
        b_ticket.source.unwrap().unavailable.as_ref().unwrap().code,
        "not_found"
    );
    drop(after_b);

    // C starts after B and succeeds, clearing the warning.
    let fake_c = FakeSource::default();
    copy_remote_into(&f.fake, &fake_c);
    let mut updated_c = issue(1, T2);
    updated_c.title = "Issue 1 from C".into();
    fake_c.0.lock().unwrap().issues.insert(1, updated_c);
    let engine_c = engine_for(&fake_c);
    let mut ws_c = Workspace::open(&path).unwrap();
    live_refresh(&mut ws_c, &engine_c, None);
    drop(ws_c);

    let after_c = Workspace::open(&path).unwrap();
    let c_ticket = after_c.show_ticket("T-KQ1").unwrap();
    assert_eq!(c_ticket.title, "Issue 1 from C");
    let c_source = c_ticket.source.unwrap();
    assert!(c_source.unavailable.is_none() && c_source.last_error.is_none());
}

#[test]
fn older_failed_refresh_changes_neither_newer_warning_nor_newer_success() {
    use std::{sync::mpsc, time::Duration};
    // Case 1: older failure (unavailable) arrives after newer warning (not_found).
    let mut f = Fixture::new();
    f.publish(issue(1, T0));
    live_refresh(&mut f.workspace, &f.engine, None);
    let path = f.dir.path().join("workspace.sqlite3");

    let fake_a = FakeSource::default();
    {
        let mut remote = fake_a.0.lock().unwrap();
        remote.outage = Some(Failure::UnavailableWith("older outage".into()));
    }
    let (a_entered_tx, a_entered_rx) = mpsc::channel();
    let (a_release_tx, a_release_rx) = mpsc::channel();
    fake_a.0.lock().unwrap().before_discovery = Some(wait_for_release(a_entered_tx, a_release_rx));

    let path_a = path.clone();
    let thread_a = thread::spawn(move || {
        let engine_a = engine_for(&fake_a);
        let mut ws_a = Workspace::open(path_a).unwrap();
        live_refresh(&mut ws_a, &engine_a, None)
    });
    a_entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();

    let fake_b = FakeSource::default();
    fake_b.0.lock().unwrap().deleted.push(1);
    let engine_b = engine_for(&fake_b);
    let mut ws_b = Workspace::open(&path).unwrap();
    live_refresh(&mut ws_b, &engine_b, None);
    let b_source = ws_b.show_ticket("T-KQ1").unwrap().source.unwrap();
    assert_eq!(b_source.unavailable.as_ref().unwrap().code, "not_found");
    drop(ws_b);

    a_release_tx.send(()).unwrap();
    let a_report = thread_a.join().unwrap();
    assert!(!a_report.failures.is_empty());

    let reopened = Workspace::open(&path).unwrap();
    let after = reopened.show_ticket("T-KQ1").unwrap().source.unwrap();
    assert_eq!(after.unavailable, b_source.unavailable);
    assert_eq!(after.last_error, b_source.last_error);
    assert_eq!(after.last_attempt_at, b_source.last_attempt_at);
    assert_eq!(
        unavailable_history_entries(&reopened, "T-KQ1"),
        vec!["not_found"]
    );
    drop(reopened);

    // Case 2: older failure (unavailable) arrives after newer success.
    let fake_c = FakeSource::default();
    fake_c.0.lock().unwrap().outage = Some(Failure::Unavailable);
    let (c_entered_tx, c_entered_rx) = mpsc::channel();
    let (c_release_tx, c_release_rx) = mpsc::channel();
    fake_c.0.lock().unwrap().before_discovery = Some(wait_for_release(c_entered_tx, c_release_rx));

    let path_c = path.clone();
    let thread_c = thread::spawn(move || {
        let engine_c = engine_for(&fake_c);
        let mut ws_c = Workspace::open(path_c).unwrap();
        live_refresh(&mut ws_c, &engine_c, None)
    });
    c_entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();

    let fake_d = FakeSource::default();
    copy_remote_into(&f.fake, &fake_d);
    let mut recovered = issue(1, T1);
    recovered.title = "Recovered".into();
    fake_d.0.lock().unwrap().issues.insert(1, recovered);
    let engine_d = engine_for(&fake_d);
    let mut ws_d = Workspace::open(&path).unwrap();
    live_refresh(&mut ws_d, &engine_d, None);
    let d_source = ws_d.show_ticket("T-KQ1").unwrap().source.unwrap();
    assert!(d_source.unavailable.is_none());
    drop(ws_d);

    c_release_tx.send(()).unwrap();
    let c_report = thread_c.join().unwrap();
    assert!(!c_report.failures.is_empty());

    let reopened = Workspace::open(&path).unwrap();
    let after = reopened.show_ticket("T-KQ1").unwrap().source.unwrap();
    assert!(after.unavailable.is_none() && after.last_error.is_none());
    assert_eq!(after.last_attempt_at, d_source.last_attempt_at);
    assert_eq!(after.last_refreshed_at, d_source.last_refreshed_at);
}

#[test]
fn scheduled_and_manual_refreshes_in_the_same_second_order_both_ways() {
    use std::{sync::mpsc, time::Duration};
    use ticketd_core::source::SystemClock;

    let policy = RefreshPolicy {
        interval_secs: 300,
        max_backoff_secs: 3600,
    };

    // Order 1: manual (Workspace::refresh_sources, live SQLite millis) records a warning,
    // then scheduled (RefreshCoordinator::tick with SystemClock) succeeds immediately after.
    {
        let mut f = Fixture::new();
        f.publish(issue(1, T0));
        live_refresh(&mut f.workspace, &f.engine, None);
        let path = f.dir.path().join("workspace.sqlite3");

        f.remote(|r| {
            r.matching.clear();
            r.deleted.push(1);
        });
        live_refresh(&mut f.workspace, &f.engine, None);
        assert_eq!(f.source(1).unavailable.as_ref().unwrap().code, "not_found");

        let fake_sched = FakeSource::default();
        let mut recovered = issue(1, T1);
        recovered.title = "Recovered by schedule".into();
        fake_sched.0.lock().unwrap().matching.push(1);
        fake_sched.0.lock().unwrap().issues.insert(1, recovered);
        let engine_sched = engine_for(&fake_sched);
        let coordinator = RefreshCoordinator::new(Arc::new(SystemClock), policy);
        let open = || Workspace::open(&path);
        ran(coordinator.tick(&engine_sched, &open).unwrap());

        let reopened = Workspace::open(&path).unwrap();
        let ticket = reopened.show_ticket("T-KQ1").unwrap();
        assert_eq!(ticket.title, "Recovered by schedule");
        assert!(ticket.source.unwrap().unavailable.is_none());
    }

    // Order 2: scheduled (tick with SystemClock) starts first and holds, manual runs second
    // and records not_found, then scheduled finishes late.
    {
        let mut f = Fixture::new();
        f.publish(issue(1, T0));
        live_refresh(&mut f.workspace, &f.engine, None);
        let path = f.dir.path().join("workspace.sqlite3");

        let fake_sched = FakeSource::default();
        copy_remote_into(&f.fake, &fake_sched);
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        fake_sched.0.lock().unwrap().after_discovery =
            Some(wait_for_release(entered_tx, release_rx));

        let path_sched = path.clone();
        let thread_sched = thread::spawn(move || {
            let engine_sched = engine_for(&fake_sched);
            let coordinator = RefreshCoordinator::new(Arc::new(SystemClock), policy);
            let open = || Workspace::open(&path_sched);
            ran(coordinator.tick(&engine_sched, &open).unwrap())
        });
        entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();

        let fake_manual = FakeSource::default();
        fake_manual.0.lock().unwrap().deleted.push(1);
        let engine_manual = engine_for(&fake_manual);
        let mut ws_manual = Workspace::open(&path).unwrap();
        live_refresh(&mut ws_manual, &engine_manual, None);
        drop(ws_manual);

        release_tx.send(()).unwrap();
        thread_sched.join().unwrap();

        let mut reopened = Workspace::open(&path).unwrap();
        assert_eq!(
            reopened
                .show_ticket("T-KQ1")
                .unwrap()
                .source
                .unwrap()
                .unavailable
                .as_ref()
                .unwrap()
                .code,
            "not_found"
        );
        reopened.take_ownership("T-KQ1", None).unwrap();
    }

    // Order 3: RefreshCoordinator::refresh_now (ticket-scoped, SystemClock) records not_found,
    // then scheduled tick (SystemClock) succeeds immediately after in the same second.
    {
        let mut f = Fixture::new();
        f.publish(issue(1, T0));
        live_refresh(&mut f.workspace, &f.engine, None);
        let path = f.dir.path().join("workspace.sqlite3");

        let coordinator = RefreshCoordinator::new(Arc::new(SystemClock), policy);
        let open = || Workspace::open(&path);

        let fake_manual = FakeSource::default();
        fake_manual.0.lock().unwrap().deleted.push(1);
        let engine_manual = engine_for(&fake_manual);
        coordinator
            .refresh_now(&engine_manual, &open, Some("T-KQ1"))
            .unwrap();
        assert_eq!(f.source(1).unavailable.as_ref().unwrap().code, "not_found");

        let fake_sched = FakeSource::default();
        let mut recovered = issue(1, T1);
        recovered.title = "Recovered after refresh_now".into();
        fake_sched.0.lock().unwrap().matching.push(1);
        fake_sched.0.lock().unwrap().issues.insert(1, recovered);
        let engine_sched = engine_for(&fake_sched);
        ran(coordinator.tick(&engine_sched, &open).unwrap());

        let reopened = Workspace::open(&path).unwrap();
        let ticket = reopened.show_ticket("T-KQ1").unwrap();
        assert_eq!(ticket.title, "Recovered after refresh_now");
        assert!(ticket.source.unwrap().unavailable.is_none());
    }
}

#[test]
fn late_multi_ticket_reply_preserves_warned_ticket_and_updates_untouched_ticket() {
    use std::{sync::mpsc, time::Duration};
    let mut f = Fixture::new();
    f.publish(issue(1, T0));
    f.publish(issue(2, T0));
    live_refresh(&mut f.workspace, &f.engine, None);
    let path = f.dir.path().join("workspace.sqlite3");

    let fake_a = FakeSource::default();
    {
        let mut remote = fake_a.0.lock().unwrap();
        remote.matching = vec![1, 2];
        let mut issue1 = issue(1, T1);
        issue1.title = "Issue 1 stale from A".into();
        let mut issue2 = issue(2, T1);
        issue2.title = "Issue 2 updated by A".into();
        issue2.body = "Body updated by A".into();
        remote.issues.insert(1, issue1);
        remote.issues.insert(2, issue2);
    }
    let (a_entered_tx, a_entered_rx) = mpsc::channel();
    let (a_release_tx, a_release_rx) = mpsc::channel();
    fake_a.0.lock().unwrap().after_discovery = Some(wait_for_release(a_entered_tx, a_release_rx));

    let path_a = path.clone();
    let thread_a = thread::spawn(move || {
        let engine_a = engine_for(&fake_a);
        let mut ws_a = Workspace::open(path_a).unwrap();
        live_refresh(&mut ws_a, &engine_a, None)
    });
    a_entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();

    // B refreshes only T-KQ1 and records not_found, leaving T-KQ2 untouched.
    let fake_b = FakeSource::default();
    fake_b.0.lock().unwrap().deleted.push(1);
    let engine_b = engine_for(&fake_b);
    let mut ws_b = Workspace::open(&path).unwrap();
    live_refresh(&mut ws_b, &engine_b, Some("T-KQ1"));
    drop(ws_b);

    a_release_tx.send(()).unwrap();
    thread_a.join().unwrap();

    let reopened = Workspace::open(&path).unwrap();
    let ticket1 = reopened.show_ticket("T-KQ1").unwrap();
    assert_eq!(ticket1.title, "Issue 1");
    assert_eq!(
        ticket1.source.unwrap().unavailable.as_ref().unwrap().code,
        "not_found"
    );
    let ticket2 = reopened.show_ticket("T-KQ2").unwrap();
    assert_eq!(ticket2.title, "Issue 2 updated by A");
    assert_eq!(ticket2.body, "Body updated by A");
    assert!(ticket2.source.unwrap().unavailable.is_none());
}

#[test]
fn repeated_unavailable_observations_write_one_history_entry_per_outage() {
    use std::{sync::mpsc, time::Duration};
    let mut f = Fixture::new();
    f.publish(issue(1, T0));
    live_refresh(&mut f.workspace, &f.engine, None);
    let path = f.dir.path().join("workspace.sqlite3");

    // Older run A will fail with unavailable, held until after B1 and B2 commit.
    let fake_a = FakeSource::default();
    fake_a.0.lock().unwrap().outage = Some(Failure::Unavailable);
    let (a_entered_tx, a_entered_rx) = mpsc::channel();
    let (a_release_tx, a_release_rx) = mpsc::channel();
    fake_a.0.lock().unwrap().before_discovery = Some(wait_for_release(a_entered_tx, a_release_rx));

    let path_a = path.clone();
    let thread_a = thread::spawn(move || {
        let engine_a = engine_for(&fake_a);
        let mut ws_a = Workspace::open(path_a).unwrap();
        live_refresh(&mut ws_a, &engine_a, None)
    });
    a_entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();

    // B1 starts the outage with not_found.
    let fake_b1 = FakeSource::default();
    fake_b1.0.lock().unwrap().deleted.push(1);
    let engine_b1 = engine_for(&fake_b1);
    let mut ws_b = Workspace::open(&path).unwrap();
    live_refresh(&mut ws_b, &engine_b1, None);
    let b1_source = ws_b.show_ticket("T-KQ1").unwrap().source.unwrap();
    assert_eq!(b1_source.unavailable.as_ref().unwrap().code, "not_found");

    // B2 observes unavailable during the same outage.
    let fake_b2 = FakeSource::default();
    fake_b2.0.lock().unwrap().outage = Some(Failure::Unavailable);
    let engine_b2 = engine_for(&fake_b2);
    live_refresh(&mut ws_b, &engine_b2, None);
    let b2_source = ws_b.show_ticket("T-KQ1").unwrap().source.unwrap();
    assert_eq!(b2_source.unavailable.as_ref().unwrap().code, "unavailable");
    assert_eq!(
        b2_source.unavailable.as_ref().unwrap().since,
        b1_source.unavailable.as_ref().unwrap().since
    );
    drop(ws_b);

    // Release older failed run A.
    a_release_tx.send(()).unwrap();
    thread_a.join().unwrap();

    let reopened = Workspace::open(&path).unwrap();
    let after = reopened.show_ticket("T-KQ1").unwrap().source.unwrap();
    assert_eq!(after.unavailable, b2_source.unavailable);
    assert_eq!(after.last_attempt_at, b2_source.last_attempt_at);
    assert_eq!(
        unavailable_history_entries(&reopened, "T-KQ1"),
        vec!["not_found"]
    );
}

#[test]
fn late_conversation_failure_does_not_overwrite_newer_refresh() {
    use std::{sync::mpsc, time::Duration};
    let mut f = Fixture::new();
    f.publish(issue(1, T0));
    live_refresh(&mut f.workspace, &f.engine, None);
    let path = f.dir.path().join("workspace.sqlite3");

    // Older run A reads issue 1, pauses before fetching its conversation, then fails
    // only the conversation read after newer run B has already succeeded cleanly.
    let fake_a = FakeSource::default();
    let (a_entered_tx, a_entered_rx) = mpsc::channel();
    let (a_release_tx, a_release_rx) = mpsc::channel();
    {
        let mut remote = fake_a.0.lock().unwrap();
        remote.matching = vec![1];
        remote.issues.insert(1, issue(1, T1));
        remote.conversation_outage = Some("stale comment failure".into());
        remote
            .before_conversation
            .insert(1, wait_for_release(a_entered_tx, a_release_rx));
    }

    let path_a = path.clone();
    let thread_a = thread::spawn(move || {
        let engine_a = engine_for(&fake_a);
        let mut ws_a = Workspace::open(path_a).unwrap();
        live_refresh(&mut ws_a, &engine_a, None)
    });
    a_entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();

    // Newer run B updates issue 1 and reads its conversation with no error.
    let fake_b = FakeSource::default();
    {
        let mut remote = fake_b.0.lock().unwrap();
        remote.matching = vec![1];
        let mut updated = issue(1, T2);
        updated.title = "Issue 1 refreshed by B".into();
        remote.issues.insert(1, updated);
    }
    let engine_b = engine_for(&fake_b);
    let mut ws_b = Workspace::open(&path).unwrap();
    live_refresh(&mut ws_b, &engine_b, None);
    assert!(
        ws_b.show_ticket("T-KQ1")
            .unwrap()
            .source
            .unwrap()
            .conversation_error
            .is_none()
    );
    drop(ws_b);

    a_release_tx.send(()).unwrap();
    thread_a.join().unwrap();

    let reopened = Workspace::open(&path).unwrap();
    let ticket = reopened.show_ticket("T-KQ1").unwrap();
    assert_eq!(ticket.title, "Issue 1 refreshed by B");
    assert!(ticket.source.unwrap().conversation_error.is_none());
}

#[test]
fn older_whole_source_success_in_same_millisecond_does_not_clear_newer_source_warning() {
    use std::{sync::mpsc, time::Duration};
    let mut f = Fixture::new();
    f.publish(issue(1, T0));
    f.refresh_at(T0);
    let path = f.dir.path().join("workspace.sqlite3");

    // Older run A starts at exact timestamp T1 and pauses before committing its success.
    let fake_a = FakeSource::default();
    let (a_entered_tx, a_entered_rx) = mpsc::channel();
    let (a_release_tx, a_release_rx) = mpsc::channel();
    {
        let mut remote = fake_a.0.lock().unwrap();
        remote.matching = vec![1];
        remote.issues.insert(1, issue(1, T1));
        remote.after_discovery = Some(wait_for_release(a_entered_tx, a_release_rx));
    }

    let path_a = path.clone();
    let thread_a = thread::spawn(move || {
        let engine_a = engine_for(&fake_a);
        let mut ws_a = Workspace::open(path_a).unwrap();
        ws_a.refresh_sources(
            &engine_a,
            &RefreshOptions {
                ticket: None,
                now: Some(T1.into()),
            },
        )
        .unwrap()
    });
    a_entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();

    // Newer run B starts in the exact same millisecond T1 and records a whole-source outage.
    let fake_b = FakeSource::default();
    fake_b.0.lock().unwrap().outage = Some(Failure::Unavailable);
    let engine_b = engine_for(&fake_b);
    let mut ws_b = Workspace::open(&path).unwrap();
    let report_b = ws_b
        .refresh_sources(
            &engine_b,
            &RefreshOptions {
                ticket: None,
                now: Some(T1.into()),
            },
        )
        .unwrap();
    assert!(!report_b.failures.is_empty());
    let before = ws_b.source_statuses().unwrap().remove(0);
    assert_eq!(before.health, SourceHealth::Unavailable);
    assert_eq!(before.error.as_ref().unwrap().code, "unavailable");
    drop(ws_b);

    // Older run A now commits late; it must not clear the connection-level warning.
    a_release_tx.send(()).unwrap();
    thread_a.join().unwrap();

    let reopened = Workspace::open(&path).unwrap();
    let after = reopened.source_statuses().unwrap().remove(0);
    assert_eq!(after.health, SourceHealth::Unavailable);
    assert_eq!(after.error.as_ref().unwrap().code, "unavailable");
    assert_eq!(after.last_attempt_at.as_deref(), Some(T1));
}
