#![allow(clippy::unwrap_used)] // Setup failures fail the test.

//! Structured phase-timing logs emitted during Workspace opens, upgrades, and sync passes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::support::sync_desks::desks;
use ticketd_core::{
    FORMAT_VERSION, Workspace,
    sync::remote::{RemoteError, RemoteOp},
};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Level, Metadata, Subscriber};

#[derive(Debug, Clone, PartialEq, Eq)]
enum RecordedValue {
    Bool(bool),
    I64(i64),
    U64(u64),
    Text(String),
}

#[derive(Debug, Clone)]
struct RecordedEvent {
    level: Level,
    target: String,
    message: String,
    fields: BTreeMap<String, RecordedValue>,
}

impl RecordedEvent {
    fn u64_field(&self, name: &str) -> Option<u64> {
        match self.fields.get(name) {
            Some(RecordedValue::U64(v)) => Some(*v),
            Some(RecordedValue::I64(v)) => u64::try_from(*v).ok(),
            _ => None,
        }
    }

    fn i64_field(&self, name: &str) -> Option<i64> {
        match self.fields.get(name) {
            Some(RecordedValue::I64(v)) => Some(*v),
            Some(RecordedValue::U64(v)) => i64::try_from(*v).ok(),
            _ => None,
        }
    }

    fn bool_field(&self, name: &str) -> Option<bool> {
        match self.fields.get(name) {
            Some(RecordedValue::Bool(v)) => Some(*v),
            _ => None,
        }
    }

    fn str_field(&self, name: &str) -> Option<&str> {
        match self.fields.get(name) {
            Some(RecordedValue::Text(v)) => Some(v.as_str()),
            _ => None,
        }
    }
}

struct FieldVisitor {
    message: String,
    fields: BTreeMap<String, RecordedValue>,
}

impl Visit for FieldVisitor {
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.fields
            .insert(field.name().to_owned(), RecordedValue::Bool(value));
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.fields
            .insert(field.name().to_owned(), RecordedValue::I64(value));
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.fields
            .insert(field.name().to_owned(), RecordedValue::U64(value));
    }

    fn record_u128(&mut self, field: &Field, value: u128) {
        if let Ok(value) = u64::try_from(value) {
            self.fields
                .insert(field.name().to_owned(), RecordedValue::U64(value));
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message = value.to_owned();
        } else {
            self.fields.insert(
                field.name().to_owned(),
                RecordedValue::Text(value.to_owned()),
            );
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let formatted = format!("{value:?}");
        if field.name() == "message" {
            self.message = formatted.trim_matches('"').to_owned();
        } else {
            self.fields
                .insert(field.name().to_owned(), RecordedValue::Text(formatted));
        }
    }
}

struct CaptureSubscriber {
    events: Arc<Mutex<Vec<RecordedEvent>>>,
}

impl Subscriber for CaptureSubscriber {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.target().starts_with("ticketd") && *metadata.level() <= Level::INFO
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let metadata = event.metadata();
        if !self.enabled(metadata) {
            return;
        }
        let mut visitor = FieldVisitor {
            message: String::new(),
            fields: BTreeMap::new(),
        };
        event.record(&mut visitor);
        self.events.lock().unwrap().push(RecordedEvent {
            level: *metadata.level(),
            target: metadata.target().to_owned(),
            message: visitor.message,
            fields: visitor.fields,
        });
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

fn capture_info_events(f: impl FnOnce()) -> Vec<RecordedEvent> {
    let events = Arc::new(Mutex::new(Vec::new()));
    let subscriber = CaptureSubscriber {
        events: Arc::clone(&events),
    };
    // Keep more than one live Dispatch while scoped so tracing-core's `JustOne`
    // fast path cannot evaluate a new callsite against an unrelated parallel test
    // thread's NoSubscriber and cache `Interest::never()`.
    let _keep_multi = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
    let dispatch = tracing::Dispatch::new(subscriber);
    tracing::dispatcher::with_default(&dispatch, f);
    events.lock().unwrap().clone()
}

fn fixture(version: i64) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/format")
        .join(format!("v{version}.sqlite3"))
}

fn unpack_fixture(path: &Path) {
    let connection = rusqlite::Connection::open(path).unwrap();
    let root = path.with_extension("sqlite3.attachments");
    let mut files = connection
        .prepare("SELECT path, data FROM ticketd_backup_files")
        .unwrap();
    for row in files
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
        })
        .unwrap()
    {
        let (name, data) = row.unwrap();
        std::fs::create_dir_all(root.join(&name).parent().unwrap()).unwrap();
        std::fs::write(root.join(name), data).unwrap();
    }
    drop(files);
    connection
        .execute_batch("DROP TABLE ticketd_backup_files; DROP TABLE ticketd_backup_container;")
        .unwrap();
}

// Clippy exempts #[test] functions from the panic lint, not their helpers.
#[allow(clippy::panic)]
fn find_event<'a>(events: &'a [RecordedEvent], message: &str) -> &'a RecordedEvent {
    events
        .iter()
        .find(|event| event.message == message)
        .unwrap_or_else(|| panic!("missing log event {message:?} in {events:#?}"))
}

#[test]
fn an_old_workspace_upgrade_logs_pre_backup_backup_migration_and_open_timings() {
    let dir = tempfile::tempdir().unwrap();
    let workspace_dir = dir.path().join("Quarterly-plan-for-jdoe");
    std::fs::create_dir_all(&workspace_dir).unwrap();
    let path = workspace_dir.join("workspace.sqlite3");
    std::fs::copy(fixture(55), &path).unwrap();
    unpack_fixture(&path);
    let files = workspace_dir.join("workspace.sqlite3.attachments/one");
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(files.join("alpha.bin"), vec![b'a'; 64 * 1024]).unwrap();

    let events = capture_info_events(|| {
        Workspace::open_observed(&path, &|_| {}).unwrap();
    });

    assert!(!events.is_empty());
    for event in &events {
        assert!(
            event.target.starts_with("ticketd_core"),
            "unexpected target {} in {event:?}",
            event.target
        );
        let debug = format!("{event:?}");
        assert!(
            !debug.contains("Quarterly-plan-for-jdoe"),
            "workspace path leaked in {debug}"
        );
        assert!(
            !debug.contains("workspace.sqlite3"),
            "workspace filename leaked in {debug}"
        );
    }

    let upgrade_started = find_event(&events, "workspace upgrade started");
    assert_eq!(upgrade_started.level, Level::INFO);
    assert_eq!(upgrade_started.i64_field("from_version"), Some(55));
    assert_eq!(
        upgrade_started.i64_field("to_version"),
        Some(FORMAT_VERSION)
    );

    let lock_waiting = find_event(&events, "pre-migration backup waiting for upload lock");
    assert_eq!(lock_waiting.level, Level::INFO);

    let lock_acquired = find_event(&events, "pre-migration backup acquired upload lock");
    assert_eq!(lock_acquired.level, Level::INFO);
    assert!(lock_acquired.u64_field("elapsed_ms").is_some());

    let inventory = find_event(&events, "pre-migration backup inventory finished");
    assert_eq!(inventory.level, Level::INFO);
    assert!(inventory.u64_field("elapsed_ms").is_some());
    assert!(inventory.u64_field("files").unwrap() >= 1);
    assert!(inventory.u64_field("retained_bytes").unwrap() >= 64 * 1024);
    assert!(inventory.u64_field("database_bytes").is_some());

    let snapshot = find_event(&events, "workspace backup snapshot saved");
    assert_eq!(snapshot.level, Level::INFO);
    assert_eq!(snapshot.str_field("packing"), Some("linked"));
    assert!(snapshot.u64_field("files").unwrap() >= 1);
    assert!(snapshot.u64_field("barrier_ms").is_some());
    assert!(snapshot.u64_field("copy_ms").is_some());
    assert!(snapshot.u64_field("pack_ms").is_some());
    assert!(snapshot.u64_field("publish_ms").is_some());
    assert!(snapshot.u64_field("elapsed_ms").is_some());

    let backup_finished = find_event(&events, "pre-migration backup finished");
    assert_eq!(backup_finished.level, Level::INFO);
    assert!(backup_finished.u64_field("elapsed_ms").is_some());
    assert!(backup_finished.u64_field("upload_lock_ms").is_some());
    assert!(backup_finished.u64_field("inventory_ms").is_some());

    let migration_started = find_event(&events, "workspace format migration started");
    assert_eq!(migration_started.level, Level::INFO);
    assert_eq!(migration_started.i64_field("from_version"), Some(55));
    assert_eq!(
        migration_started.i64_field("to_version"),
        Some(FORMAT_VERSION)
    );

    let migration_finished = find_event(&events, "workspace format migration finished");
    assert_eq!(migration_finished.level, Level::INFO);
    assert_eq!(migration_finished.i64_field("from_version"), Some(55));
    assert_eq!(
        migration_finished.i64_field("to_version"),
        Some(FORMAT_VERSION)
    );
    assert!(migration_finished.u64_field("steps").unwrap() > 0);
    assert!(migration_finished.u64_field("elapsed_ms").is_some());

    let opened = find_event(&events, "workspace opened");
    assert_eq!(opened.level, Level::INFO);
    assert_eq!(opened.bool_field("upgraded"), Some(true));
    assert_eq!(opened.bool_field("initialized"), Some(false));
    assert_eq!(opened.i64_field("from_version"), Some(55));
    assert_eq!(opened.i64_field("to_version"), Some(FORMAT_VERSION));
    assert!(opened.u64_field("elapsed_ms").is_some());
}

#[test]
fn waiting_for_a_migration_lock_logs_the_wait_duration_before_opening() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    Workspace::open(&path).unwrap();

    let mut lock_name = path.canonicalize().unwrap().into_os_string();
    lock_name.push(".lock");
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_name)
        .unwrap();
    fs2::FileExt::lock_exclusive(&lock).unwrap();

    let releaser = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(60));
        drop(lock);
    });

    let events = capture_info_events(|| {
        Workspace::open_observed(&path, &|_| {}).unwrap();
    });
    releaser.join().unwrap();

    find_event(&events, "workspace open waiting for migration lock");
    let wait_finished = find_event(&events, "workspace open migration lock wait finished");
    assert!(wait_finished.u64_field("elapsed_ms").unwrap() >= 20);
    let opened = find_event(&events, "workspace opened");
    assert!(opened.u64_field("migration_wait_ms").unwrap() >= 20);
    assert_eq!(opened.bool_field("upgraded"), Some(false));
}

#[test]
fn observed_first_start_logs_without_upgrade_while_unobserved_current_open_stays_quiet_at_info() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");

    let created_events = capture_info_events(|| {
        Workspace::open(&path).unwrap();
    });
    let created = find_event(&created_events, "workspace opened");
    assert_eq!(created.bool_field("initialized"), Some(true));
    assert_eq!(created.bool_field("upgraded"), Some(false));

    let observed_events = capture_info_events(|| {
        Workspace::open_observed(&path, &|_| {}).unwrap();
    });
    let observed = find_event(&observed_events, "workspace opened");
    assert_eq!(observed.bool_field("initialized"), Some(false));
    assert_eq!(observed.bool_field("upgraded"), Some(false));
    assert!(observed.u64_field("elapsed_ms").is_some());

    let warm_events = capture_info_events(|| {
        Workspace::open_existing(&path).unwrap();
    });
    assert!(
        warm_events.is_empty(),
        "ordinary current open should not emit info events: {warm_events:#?}"
    );
}

#[test]
fn first_sync_pass_logs_session_init_subphases_and_failure_without_sensitive_data() {
    let desks = desks();
    let mut workspace = desks.desk("Secret Desk Name");
    workspace.create_ticket("Secret Ticket Title").unwrap();
    workspace
        .sync_connect("conn-secret", "secret-user@example.com")
        .unwrap();
    workspace
        .sync_upload_workspace(&desks.remote, "Secret Folder Name")
        .unwrap();

    let first_events = capture_info_events(|| {
        workspace.sync_now(&desks.remote).unwrap();
    });
    for event in &first_events {
        assert!(event.target.starts_with("ticketd_core"));
        let debug = format!("{event:?}");
        for secret in [
            "Secret Desk Name",
            "Secret Ticket Title",
            "secret-user@example.com",
            "Secret Folder Name",
            "conn-secret",
        ] {
            assert!(!debug.contains(secret), "leaked {secret} in {debug}");
        }
    }

    let session_init = find_event(&first_events, "Workspace sync session initialized");
    assert!(session_init.u64_field("elapsed_ms").is_some());

    let started = find_event(&first_events, "Workspace sync run started");
    assert_eq!(started.bool_field("first_sync"), Some(true));
    assert_eq!(started.str_field("first_sync_direction"), Some("upload"));
    assert_eq!(started.bool_field("run_due"), Some(true));

    let finished = find_event(&first_events, "Workspace sync run finished");
    assert_eq!(finished.bool_field("first_sync"), Some(true));
    assert_eq!(finished.str_field("first_sync_direction"), Some("upload"));
    assert_eq!(finished.bool_field("run_due"), Some(true));
    assert!(finished.u64_field("records").is_some());
    assert!(finished.u64_field("synced").is_some());
    assert!(finished.u64_field("uploaded").unwrap() >= 1);
    assert!(finished.u64_field("list_ms").is_some());
    assert!(finished.u64_field("register_ms").is_some());
    assert!(finished.u64_field("attachment_records_ms").is_some());
    assert!(finished.u64_field("expire_revisions_ms").is_some());
    assert!(finished.u64_field("sync_records_ms").is_some());
    assert!(finished.u64_field("attachment_downloads_ms").is_some());
    assert!(finished.u64_field("elapsed_ms").is_some());

    // Second run does not repeat session initialization and marks first_sync false.
    let second_events = capture_info_events(|| {
        workspace.sync_now(&desks.remote).unwrap();
    });
    assert!(
        !second_events
            .iter()
            .any(|e| e.message == "Workspace sync session initialized"),
        "session init should happen once per process: {second_events:#?}"
    );
    let second_finished = find_event(&second_events, "Workspace sync run finished");
    assert_eq!(second_finished.bool_field("first_sync"), Some(false));
    assert_eq!(second_finished.str_field("first_sync_direction"), None);
    assert_eq!(second_finished.bool_field("run_due"), Some(false));

    // Failure path logs error_kind and elapsed_ms without raw error text.
    desks.remote.fail(RemoteOp::List, 1, RemoteError::Offline);
    let failed_events = capture_info_events(|| {
        let status = workspace.sync_now(&desks.remote).unwrap();
        assert!(status.recovery.is_some());
    });
    let failed = find_event(&failed_events, "Workspace sync run failed");
    assert_eq!(failed.level, Level::WARN);
    assert_eq!(failed.str_field("error_kind"), Some("offline"));
    assert!(failed.u64_field("elapsed_ms").is_some());
}
