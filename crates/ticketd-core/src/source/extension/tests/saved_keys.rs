use std::{
    collections::BTreeMap,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

use uuid::Uuid;

use super::{
    ConfigValues, Engine, ExtensionRegistry, configuration, fixture_folder, install_fixture,
};
use crate::{
    Error, SyncKind, Workspace,
    keys::{Keychain, KeychainError, Keys},
    source::{PublishOptions, RefreshOptions, SourceError},
};

const KEY: &str = "private-first";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Fault {
    #[default]
    None,
    Locked,
    BeforePut,
    AfterPut,
    BeforeDelete,
    AfterDelete,
}

struct ReadPause {
    entered: mpsc::Sender<()>,
    resume: mpsc::Receiver<()>,
}

#[derive(Default)]
struct MemoryKeychain {
    entries: Mutex<BTreeMap<Uuid, Vec<u8>>>,
    fault: Mutex<Fault>,
    read_pause: Mutex<Option<ReadPause>>,
}

impl MemoryKeychain {
    fn set_fault(&self, fault: Fault) {
        *self.fault.lock().unwrap() = fault;
    }

    fn fault(&self) -> Fault {
        *self.fault.lock().unwrap()
    }

    fn references(&self) -> Vec<Uuid> {
        self.entries.lock().unwrap().keys().copied().collect()
    }
}

impl Keychain for MemoryKeychain {
    fn put(&self, reference: Uuid, value: &[u8]) -> Result<(), KeychainError> {
        let fault = self.fault();
        assert!(
            fault != Fault::BeforePut,
            "interrupted before writing the entry"
        );
        if fault == Fault::Locked {
            return Err(KeychainError::Locked);
        }
        self.entries
            .lock()
            .unwrap()
            .insert(reference, value.to_vec());
        assert!(
            fault != Fault::AfterPut,
            "interrupted after writing the entry"
        );
        Ok(())
    }

    fn read(&self, reference: Uuid) -> Result<Vec<u8>, KeychainError> {
        let pause = self.read_pause.lock().unwrap().take();
        if let Some(pause) = pause {
            pause.entered.send(()).unwrap();
            pause.resume.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        if self.fault() == Fault::Locked {
            return Err(KeychainError::Locked);
        }
        self.entries
            .lock()
            .unwrap()
            .get(&reference)
            .cloned()
            .ok_or(KeychainError::Missing)
    }

    fn delete(&self, reference: Uuid) -> Result<(), KeychainError> {
        let fault = self.fault();
        assert!(
            fault != Fault::BeforeDelete,
            "interrupted after committing the reference switch"
        );
        if fault == Fault::Locked {
            return Err(KeychainError::Locked);
        }
        self.entries.lock().unwrap().remove(&reference);
        assert!(
            fault != Fault::AfterDelete,
            "interrupted before clearing the cleanup marker"
        );
        Ok(())
    }
}

struct Fixture {
    folder: tempfile::TempDir,
    registry: ExtensionRegistry,
    vault: Arc<MemoryKeychain>,
    keys: Keys,
}

impl Fixture {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let registry = ExtensionRegistry::new(folder.path().join("extensions"));
        registry.set_log_dir(&folder.path().join("logs"));
        install_fixture(&registry, &fixture_folder());
        let vault = Arc::new(MemoryKeychain::default());
        let keys = Keys::using(vault.clone());
        Self {
            folder,
            registry,
            vault,
            keys,
        }
    }

    fn path(&self) -> std::path::PathBuf {
        self.folder.path().join("workspace.sqlite3")
    }

    fn open(&self) -> Workspace {
        Workspace::open_with_keys(&self.path(), self.keys.clone()).unwrap()
    }

    fn engine(&self) -> Engine {
        self.registry
            .engine()
            .unwrap()
            .using_keys(self.keys.clone())
    }

    fn connect(&self, workspace: &mut Workspace) -> String {
        let mut config = configuration("credential_account");
        config.extend(secrets());
        workspace
            .add_source_connection(&self.engine(), "scripted", None, None, &config)
            .unwrap()
            .source
            .id
    }
}

fn secrets() -> ConfigValues {
    [("fixture_key".into(), KEY.into())].into_iter().collect()
}

#[test]
fn a_saved_source_refreshes_and_publishes_after_reopening_without_exposing_its_key() {
    let fixture = Fixture::new();
    let mut workspace = fixture.open();
    let id = fixture.connect(&mut workspace);
    drop(workspace);

    let mut workspace = fixture.open();
    let engine = fixture.engine();
    let refresh = workspace
        .refresh_sources(&engine, &RefreshOptions::default())
        .unwrap();
    assert!(refresh.failures.is_empty(), "{refresh:?}");
    assert!(!refresh.imported.is_empty());
    let ticket = workspace
        .create_ticket("Publish from saved sign-in")
        .unwrap();
    let published = workspace
        .publish_ticket(
            &engine,
            &ticket.reference,
            &PublishOptions {
                connection: Some(id.clone()),
                destination: Some("o/r".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(published.ticket.source.unwrap().id, "33");

    let backup = fixture.folder.path().join("portable.sqlite3");
    workspace.backup(&backup).unwrap();
    let exported = workspace.export().unwrap().to_string();
    let synced = workspace
        .export_sync_record(SyncKind::Ticket, &ticket.id)
        .unwrap()
        .to_markdown();
    assert!(!exported.contains(KEY));
    assert!(!synced.contains(KEY));
    let bytes = std::fs::read(backup).unwrap();
    assert!(
        !bytes
            .windows(KEY.len())
            .any(|bytes| bytes == KEY.as_bytes())
    );

    let mut echo = workspace.source_connection(&id).unwrap().config;
    echo.insert("mode".into(), "secret_error".into());
    let refused = workspace
        .check_source_connection(&engine, "scripted", Some(&id), &echo)
        .unwrap_err()
        .to_string();
    assert!(refused.contains("tracker refused [redacted]"), "{refused}");
    assert!(!refused.contains(KEY));
    echo.insert("mode".into(), "secret_result".into());
    let refused = workspace
        .check_source_connection(&engine, "scripted", Some(&id), &echo)
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("source extension returned a credential"),
        "{refused}"
    );
    let logs = std::fs::read_dir(fixture.folder.path().join("logs/sources"))
        .unwrap()
        .map(|entry| std::fs::read_to_string(entry.unwrap().path()).unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(logs.contains("fragment [redacted]"), "{logs}");
    assert!(!logs.contains(KEY));
    let encoded = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, KEY);
    assert!(!logs.contains(&encoded));
}

#[test]
fn a_locked_keychain_requests_access_and_removal_retries_on_the_next_open() {
    let fixture = Fixture::new();
    let mut workspace = fixture.open();
    let id = fixture.connect(&mut workspace);
    let before = workspace.source_statuses().unwrap();
    fixture.vault.set_fault(Fault::Locked);
    let engine = fixture.engine();
    let error = workspace.test_source_connection(&engine, &id).unwrap_err();
    assert!(matches!(
        error,
        Error::Source(SourceError::Unavailable(message))
            if message.contains("Unlock the operating system keychain")
    ));
    assert_eq!(workspace.source_statuses().unwrap(), before);
    assert!(
        workspace
            .update_source_credentials(&engine, &id, &secrets())
            .is_err()
    );
    workspace.remove_source_connection(&id).unwrap();
    assert!(workspace.saved_sources().unwrap().is_empty());
    drop(workspace);

    let locked = fixture.open();
    assert!(locked.saved_sources().unwrap().is_empty());
    assert_eq!(fixture.vault.references().len(), 1);
    drop(locked);
    fixture.vault.set_fault(Fault::None);
    assert!(fixture.open().saved_sources().unwrap().is_empty());
    assert!(fixture.vault.references().is_empty());
}

#[test]
fn interrupted_sign_in_keeps_the_working_key_and_reclaims_unused_entries() {
    for fault in [
        Fault::BeforePut,
        Fault::AfterPut,
        Fault::BeforeDelete,
        Fault::AfterDelete,
    ] {
        let fixture = Fixture::new();
        let mut workspace = fixture.open();
        let id = fixture.connect(&mut workspace);
        let previous = fixture.vault.references();
        fixture.vault.set_fault(fault);
        let engine = fixture.engine();
        let interrupted = catch_unwind(AssertUnwindSafe(|| {
            let _result = workspace.update_source_credentials(&engine, &id, &secrets());
        }));
        assert!(interrupted.is_err());
        drop(workspace);

        fixture.vault.set_fault(Fault::None);
        let mut workspace = fixture.open();
        assert_eq!(
            workspace
                .test_source_connection(&engine, &id)
                .unwrap()
                .account,
            "octo"
        );
        let kept = fixture.vault.references();
        assert_eq!(kept.len(), 1);
        if matches!(fault, Fault::BeforeDelete | Fault::AfterDelete) {
            assert_ne!(kept, previous);
        } else {
            assert_eq!(kept, previous);
        }
    }
}

#[test]
fn restoring_a_safety_copy_keeps_the_current_key_and_pending_cleanup() {
    let fixture = Fixture::new();
    let mut workspace = fixture.open();
    let id = fixture.connect(&mut workspace);
    let portable = fixture.folder.path().join("portable.sqlite3");
    workspace.backup(&portable).unwrap();
    drop(workspace);

    let safety = Workspace::restore(&fixture.path(), &portable)
        .unwrap()
        .unwrap();
    let mut workspace = fixture.open();
    let engine = fixture.engine();
    workspace
        .update_source_credentials(&engine, &id, &secrets())
        .unwrap();
    assert_eq!(fixture.vault.references().len(), 1);
    drop(workspace);
    Workspace::restore(&fixture.path(), &safety).unwrap();
    let mut workspace = fixture.open();
    assert_eq!(
        workspace
            .test_source_connection(&engine, &id)
            .unwrap()
            .account,
        "octo"
    );

    fixture.vault.set_fault(Fault::Locked);
    workspace.remove_source_connection(&id).unwrap();
    drop(workspace);
    Workspace::restore(&fixture.path(), &safety).unwrap();
    fixture.vault.set_fault(Fault::None);
    assert!(fixture.open().saved_sources().unwrap().is_empty());
    assert!(fixture.vault.references().is_empty());
}

#[test]
fn removing_a_ticket_source_keeps_a_key_still_used_by_a_connector() {
    let fixture = Fixture::new();
    let mut workspace = fixture.open();
    let id = fixture.connect(&mut workspace);
    let reference = fixture.vault.references()[0];
    // Set up a connector that already shares the source's entry.
    workspace
        .connection
        .execute(
            "INSERT INTO connector_sign_ins (connector, address, field, reference)
         VALUES ('scripted', 'fixture', 'fixture_key', ?1)",
            [reference.to_string()],
        )
        .unwrap();
    workspace.remove_source_connection(&id).unwrap();
    drop(workspace);
    assert!(fixture.open().saved_sources().unwrap().is_empty());
    assert_eq!(fixture.vault.references(), [reference]);
}

#[test]
fn a_reader_rechecks_the_same_source_if_its_key_was_replaced_after_the_snapshot() {
    let fixture = Fixture::new();
    let mut reader = fixture.open();
    let id = fixture.connect(&mut reader);
    let engine = fixture.engine();
    let mut writer = fixture.open();
    let (entered, waiting) = mpsc::channel();
    let (resume, paused) = mpsc::channel();
    *fixture.vault.read_pause.lock().unwrap() = Some(ReadPause {
        entered,
        resume: paused,
    });
    let account = thread::scope(|scope| {
        let account = scope.spawn(|| reader.test_source_connection(&engine, &id));
        waiting.recv_timeout(Duration::from_secs(10)).unwrap();
        writer
            .update_source_credentials(&engine, &id, &secrets())
            .unwrap();
        resume.send(()).unwrap();
        account.join().unwrap().unwrap().account
    });
    assert_eq!(account, "octo");
    assert_eq!(fixture.vault.references().len(), 1);
}
