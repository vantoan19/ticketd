use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::{Command, exit},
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
    connector_setup::{Account, PluginConnectorId, PluginConnectorStatus, SignIn},
    keys::{Key, Keychain, KeychainError, Keys},
    source::{PublicationError, PublishOptions, RefreshOptions, SourceError},
};

const KEY: &str = "private-first";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Fault {
    #[default]
    None,
    Locked,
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
    vanished_objects_fail: bool,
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
        if fault == Fault::Locked {
            return Err(KeychainError::Locked);
        }
        self.entries
            .lock()
            .unwrap()
            .insert(reference, value.to_vec());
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
            .ok_or(if self.vanished_objects_fail {
                KeychainError::Failed
            } else {
                KeychainError::Missing
            })
    }

    fn delete(&self, reference: Uuid) -> Result<(), KeychainError> {
        let fault = self.fault();
        if fault == Fault::Locked {
            return Err(KeychainError::Locked);
        }
        self.entries.lock().unwrap().remove(&reference);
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
        Self::with_keychain(MemoryKeychain::default())
    }

    fn with_keychain(keychain: MemoryKeychain) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let registry = ExtensionRegistry::new(folder.path().join("extensions"));
        registry.set_log_dir(&folder.path().join("logs"));
        install_fixture(&registry, &fixture_folder());
        let vault = Arc::new(keychain);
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

// Persist entry IDs independently of SQLite so startup can see which synthetic
// entries survived a subprocess death. The fixed test key only exists in memory.
struct ProcessKeychain {
    directory: PathBuf,
    stop_at: Option<String>,
}

impl ProcessKeychain {
    fn stop(&self, step: &str) {
        if self.stop_at.as_deref() == Some(step) {
            exit(79);
        }
    }

    fn references(&self) -> Vec<Uuid> {
        std::fs::read_dir(&self.directory)
            .unwrap()
            .map(|entry| {
                entry
                    .unwrap()
                    .file_name()
                    .to_str()
                    .unwrap()
                    .parse()
                    .unwrap()
            })
            .collect()
    }
}

fn file_keychain_error(error: std::io::Error) -> KeychainError {
    if error.kind() == std::io::ErrorKind::NotFound {
        KeychainError::Missing
    } else {
        KeychainError::Failed
    }
}

impl Keychain for ProcessKeychain {
    fn put(&self, reference: Uuid, value: &[u8]) -> Result<(), KeychainError> {
        self.stop("before-put");
        assert_eq!(value, KEY.as_bytes());
        std::fs::File::create_new(self.directory.join(reference.to_string()))
            .map_err(file_keychain_error)?;
        self.stop("after-put");
        Ok(())
    }

    fn read(&self, reference: Uuid) -> Result<Vec<u8>, KeychainError> {
        std::fs::File::open(self.directory.join(reference.to_string()))
            .map_err(file_keychain_error)?;
        Ok(KEY.as_bytes().to_vec())
    }

    fn delete(&self, reference: Uuid) -> Result<(), KeychainError> {
        self.stop("before-delete");
        std::fs::remove_file(self.directory.join(reference.to_string()))
            .map_err(file_keychain_error)?;
        self.stop("after-delete");
        Ok(())
    }
}

const CRASH_ROOT: &str = "TICKETD_KEYS_TEST_CRASH_ROOT";
const CRASH_STEP: &str = "TICKETD_KEYS_TEST_CRASH_STEP";

fn open_crash_fixture(root: &Path, keys: &Keys) -> (Workspace, Engine, ExtensionRegistry) {
    let registry = ExtensionRegistry::new(root.join("extensions"));
    let engine = registry.engine().unwrap().using_keys(keys.clone());
    let workspace =
        Workspace::open_with_keys(&root.join("workspace.sqlite3"), keys.clone()).unwrap();
    (workspace, engine, registry)
}

#[test]
fn subprocess_sign_in_interruption() {
    let Some(root) = std::env::var_os(CRASH_ROOT).map(PathBuf::from) else {
        return;
    };
    let step = std::env::var(CRASH_STEP).unwrap();
    let forget = step.strip_prefix("forget-");
    let keys = Keys::using(Arc::new(ProcessKeychain {
        directory: root.join("fake-keychain"),
        stop_at: Some(forget.unwrap_or(&step).into()),
    }));
    let (mut workspace, engine, _registry) = open_crash_fixture(&root, &keys);
    if forget.is_some() {
        workspace.remove_source_connection("scripted").unwrap();
    } else {
        workspace
            .update_source_credentials(&engine, "scripted", &secrets())
            .unwrap();
    }
    panic!("the subprocess did not exit at the requested boundary");
}

#[test]
fn interrupted_sign_in_keeps_the_working_key_and_reclaims_unused_entries() {
    for step in [
        "before-put",
        "after-put",
        "before-delete",
        "after-delete",
        "forget-before-delete",
        "forget-after-delete",
    ] {
        let fixture = Fixture::new();
        let root = fixture.folder.path();
        let directory = root.join("fake-keychain");
        std::fs::create_dir(&directory).unwrap();
        let vault = Arc::new(ProcessKeychain {
            directory,
            stop_at: None,
        });
        let keys = Keys::using(vault.clone());
        let (mut workspace, engine, registry) = open_crash_fixture(root, &keys);
        let mut config = configuration("credential_account");
        config.extend(secrets());
        let id = workspace
            .add_source_connection(&engine, "scripted", None, None, &config)
            .unwrap()
            .source
            .id;
        let previous = vault.references();
        drop(workspace);
        drop(engine);
        drop(registry);

        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                concat!(module_path!(), "::subprocess_sign_in_interruption")
                    .strip_prefix("ticketd_core::")
                    .unwrap(),
            ])
            .env(CRASH_ROOT, root)
            .env(CRASH_STEP, step)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(79), "{step}: {output:?}");

        let (mut workspace, engine, _registry) = open_crash_fixture(root, &keys);
        if step.starts_with("forget-") {
            assert!(workspace.saved_sources().unwrap().is_empty(), "{step}");
            assert!(vault.references().is_empty(), "{step}");
            continue;
        }
        assert_eq!(
            workspace
                .test_source_connection(&engine, &id)
                .unwrap()
                .account,
            "octo"
        );
        let kept = vault.references();
        assert_eq!(kept.len(), 1, "{step}");
        assert_eq!(kept != previous, step.ends_with("delete"), "{step}");
    }
}

#[tokio::test]
async fn restoring_a_safety_copy_keeps_the_current_key_and_pending_cleanup() {
    let fixture = Fixture::new();
    let mut workspace = fixture.open();
    let id = fixture.connect(&mut workspace);
    let old_reference = fixture.vault.references()[0];
    let connector_sign_in = SignIn {
        account: Account {
            id: "fixture-account".into(),
            name: "Riley Hart".into(),
            workspace_id: "fixture-workspace".into(),
            workspace: "Fixture Workspace".into(),
        },
        tools: Vec::new(),
    };
    let checked = workspace
        .begin_plugin_connector_sign_in(PluginConnectorId::Linear, "fixture-key".into())
        .unwrap()
        .check(
            "https://connector.example.invalid/mcp",
            &connector_sign_in,
            |sign_in, _| Box::pin(async { Ok(sign_in.clone()) }),
        )
        .await
        .unwrap();
    let connector = workspace
        .complete_plugin_connector_sign_in(checked)
        .unwrap();
    let pending = Uuid::new_v4().to_string();
    workspace
        .connection
        .execute("INSERT INTO keychain_leftovers VALUES (?1)", [&pending])
        .unwrap();
    let portable = fixture.folder.path().join("portable.sqlite3");
    workspace.backup(&portable).unwrap();
    {
        let copy = rusqlite::Connection::open(&portable).unwrap();
        for table in [
            "source_secret_references",
            "connector_sign_ins",
            "keychain_leftovers",
        ] {
            let count = copy
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                    row.get::<_, i64>(0)
                })
                .unwrap();
            assert_eq!(count, 0, "{table}");
        }
    }
    drop(workspace);

    let safety = Workspace::restore(fixture.path(), &portable)
        .unwrap()
        .unwrap();
    {
        let copy = rusqlite::Connection::open(&safety).unwrap();
        let saved = copy
            .query_row(
                "SELECT reference FROM source_secret_references",
                [],
                |row| row.get::<_, String>(0),
            )
            .unwrap();
        assert_eq!(saved, old_reference.to_string());
        let account = copy
            .query_row(
                "SELECT json_extract(plain, '$.sign_in.account.name')
                 FROM connector_sign_ins WHERE field = 'binding'",
                [],
                |row| row.get::<_, String>(0),
            )
            .unwrap();
        assert_eq!(account, "Riley Hart");
        let saved = copy
            .query_row("SELECT reference FROM keychain_leftovers", [], |row| {
                row.get::<_, String>(0)
            })
            .unwrap();
        assert_eq!(saved, pending);
    }
    let mut workspace = fixture.open();
    assert_eq!(workspace.linear_connector().unwrap(), connector);
    let engine = fixture.engine();
    workspace
        .update_source_credentials(&engine, &id, &secrets())
        .unwrap();
    let references = fixture.vault.references();
    assert_eq!(references.len(), 2);
    assert!(!references.contains(&old_reference));
    drop(workspace);
    Workspace::restore(fixture.path(), &safety).unwrap();
    let mut workspace = fixture.open();
    assert_eq!(workspace.linear_connector().unwrap(), connector);
    assert_eq!(
        workspace
            .test_source_connection(&engine, &id)
            .unwrap()
            .account,
        "octo"
    );

    fixture.vault.set_fault(Fault::Locked);
    workspace.remove_source_connection(&id).unwrap();
    workspace
        .disconnect_plugin_connector(PluginConnectorId::Linear)
        .unwrap();
    drop(workspace);
    Workspace::restore(fixture.path(), &safety).unwrap();
    fixture.vault.set_fault(Fault::None);
    let restored = fixture.open();
    assert!(restored.saved_sources().unwrap().is_empty());
    assert_eq!(
        restored.linear_connector().unwrap().status,
        PluginConnectorStatus::Disconnected
    );
    assert!(fixture.vault.references().is_empty());
}

#[test]
fn the_key_is_deleted_only_after_its_last_owner_is_removed() {
    for connector_stays in [true, false] {
        let fixture = Fixture::new();
        let mut workspace = fixture.open();
        let id = fixture.connect(&mut workspace);
        let reference = fixture.vault.references()[0];
        workspace
            .connection
            .execute(
                "INSERT INTO connector_sign_ins (connector, address, field, reference)
                 VALUES ('scripted', 'fixture', 'fixture_key', ?1)",
                [reference.to_string()],
            )
            .unwrap();
        if !connector_stays {
            workspace
                .connection
                .execute("DELETE FROM connector_sign_ins", [])
                .unwrap();
        }
        workspace.remove_source_connection(&id).unwrap();
        drop(workspace);
        assert!(fixture.open().saved_sources().unwrap().is_empty());
        assert_eq!(
            fixture.vault.references(),
            if connector_stays {
                vec![reference]
            } else {
                Vec::new()
            }
        );
    }
}

#[test]
fn a_committed_key_write_keeps_exclusive_access_until_the_source_is_read() {
    let fixture = Fixture::new();
    let mut workspace = fixture.open();
    let id = fixture.connect(&mut workspace);
    let reader = fixture.open();
    let lock_path = fixture
        .folder
        .path()
        .join("workspace.sqlite3.key-writer.lock");
    let contender = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(lock_path)
        .unwrap();
    for (name, keys) in [
        ("Changed without keys", BTreeMap::new()),
        (
            "Changed with keys",
            BTreeMap::from([("fixture_key".into(), Key::new(KEY.to_owned()))]),
        ),
    ] {
        let writer = fixture
            .keys
            .save(
                &workspace.connection,
                &id,
                keys,
                |_, error| SourceError::Unavailable(error.guidance().into()).into(),
                |db| {
                    db.execute(
                        "UPDATE source_connections SET name = ?2 WHERE id = ?1",
                        [&id, name],
                    )?;
                    Ok(())
                },
            )
            .unwrap();
        let blocked = fs2::FileExt::try_lock_exclusive(&contender).unwrap_err();
        assert_eq!(
            blocked.raw_os_error(),
            fs2::lock_contended_error().raw_os_error()
        );
        assert_eq!(reader.source_connection(&id).unwrap().name, name);
        drop(writer);
        fs2::FileExt::try_lock_exclusive(&contender).unwrap();
        fs2::FileExt::unlock(&contender).unwrap();
    }
}

#[test]
fn a_reader_rechecks_the_same_source_if_its_key_was_replaced_after_the_snapshot() {
    for vanished_objects_fail in [false, true] {
        recheck_replaced_key(vanished_objects_fail);
    }
}

fn recheck_replaced_key(vanished_objects_fail: bool) {
    let fixture = Fixture::with_keychain(MemoryKeychain {
        vanished_objects_fail,
        ..Default::default()
    });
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

#[test]
fn a_reader_with_an_empty_snapshot_can_use_a_newly_saved_key() {
    let fixture = Fixture::new();
    let package = fixture.folder.path().join("required");
    super::package_for(&package, "required-key");
    install_fixture(&fixture.registry, &package);
    let mut writer = fixture.open();
    let engine = fixture.engine();
    let id = writer
        .add_source_connection(&engine, "required-key", None, None, &configuration("valid"))
        .unwrap()
        .source
        .id;

    // An upgraded extension requires a credential that was previously optional.
    super::fixture_arguments(&package, serde_json::json!(["driver.mjs", "required-key"]));
    install_fixture(&fixture.registry, &package);
    let engine = fixture.engine();
    let reader = fixture.open();
    let snapshot = crate::source::configured_source(&reader.connection, &id)
        .unwrap()
        .unwrap();
    assert!(snapshot.credentials.is_empty());
    writer
        .update_source_credentials(&engine, &id, &secrets())
        .unwrap();
    let (_, checked) = snapshot.check(&engine).unwrap();
    assert_eq!(checked.connection.account, "octo");
}

#[test]
fn opening_cleans_other_pending_entries_when_one_entry_lock_cannot_open() {
    let fixture = Fixture::new();
    let workspace = fixture.open();
    let first = Uuid::from_u128(1);
    let second = Uuid::from_u128(2);
    for reference in [first, second] {
        fixture.vault.put(reference, KEY.as_bytes()).unwrap();
        workspace
            .connection
            .execute(
                "INSERT INTO keychain_leftovers VALUES (?1)",
                [reference.to_string()],
            )
            .unwrap();
    }
    drop(workspace);
    let lock = fixture
        .folder
        .path()
        .join("workspace.sqlite3.key-locks")
        .join(first.to_string());
    std::fs::create_dir_all(&lock).unwrap();

    drop(fixture.open());
    assert_eq!(fixture.vault.references(), [first]);
    std::fs::remove_dir(&lock).unwrap();
    drop(fixture.open());
    assert!(fixture.vault.references().is_empty());
}

#[test]
fn restore_refuses_to_replace_a_current_workspace_with_missing_key_tables() {
    for table in [
        "source_secret_references",
        "connector_sign_ins",
        "keychain_leftovers",
    ] {
        let fixture = Fixture::new();
        let mut workspace = fixture.open();
        let _id = fixture.connect(&mut workspace);
        let portable = fixture.folder.path().join("portable.sqlite3");
        workspace.backup(&portable).unwrap();
        let ticket = workspace.create_ticket("Created after the backup").unwrap();
        workspace
            .connection
            .execute(&format!("DROP TABLE {table}"), [])
            .unwrap();
        drop(workspace);

        let result = Workspace::restore(fixture.path(), &portable);
        assert!(matches!(result, Err(Error::Backup(message)) if
            message.contains("current Workspace") && message.contains("saved keys")));
        let db = rusqlite::Connection::open(fixture.path()).unwrap();
        assert!(
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM tickets WHERE id = ?1)",
                [&ticket.id],
                |row| row.get::<_, bool>(0)
            )
            .unwrap()
        );
    }
}

fn delayed_auth_refusal(
    fixture: &Fixture,
    workspace: &mut Workspace,
    method: &str,
) -> (String, Engine, std::net::TcpListener, PathBuf) {
    let hold = fixture.folder.path().join("reject-key");
    let package = fixture.folder.path().join("replacement");
    super::package_for(&package, "expiry-script");
    super::fixture_arguments(
        &package,
        serde_json::json!(["driver.mjs", "replace-key", method, hold]),
    );
    install_fixture(&fixture.registry, &package);
    let listener = super::fixture_listener();
    let mut config = configuration("credential_account");
    config.extend(secrets());
    config.insert(
        "port".into(),
        listener.local_addr().unwrap().port().to_string().into(),
    );
    let engine = fixture.engine();
    let id = workspace
        .add_source_connection(&engine, "expiry-script", None, None, &config)
        .unwrap()
        .source
        .id;
    (id, engine, listener, hold)
}

fn replace_while_tracker_refuses(
    fixture: &Fixture,
    listener: &std::net::TcpListener,
    hold: &Path,
    id: &str,
) {
    let reply = super::fixture_socket(listener, Duration::from_secs(10));
    std::fs::write(hold, "expired").unwrap();
    let registry = ExtensionRegistry::new(fixture.folder.path().join("extensions"));
    let writer_engine = registry.engine().unwrap().using_keys(fixture.keys.clone());
    fixture
        .open()
        .update_source_credentials(
            &writer_engine,
            id,
            &[("fixture_key".into(), "private-second".into())]
                .into_iter()
                .collect(),
        )
        .unwrap();
    reply.shutdown(std::net::Shutdown::Write).unwrap();
}

#[test]
fn refresh_rechecks_a_replaced_key_when_the_source_rejects_the_read_key() {
    for method in ["check_connection", "discover"] {
        let fixture = Fixture::new();
        let mut reader = fixture.open();
        let (id, engine, listener, hold) = delayed_auth_refusal(&fixture, &mut reader, method);
        std::fs::write(&hold, "hold").unwrap();

        let report = thread::scope(|scope| {
            let reading =
                scope.spawn(|| reader.refresh_connection(&engine, &id, &RefreshOptions::default()));
            replace_while_tracker_refuses(&fixture, &listener, &hold, &id);
            reading.join().unwrap().unwrap()
        });
        assert!(report.failures.is_empty(), "{method}: {report:?}");
        assert!(!report.imported.is_empty(), "{method}: {report:?}");
    }
}

#[test]
fn a_key_replaced_during_publication_does_not_replay_the_write() {
    let fixture = Fixture::new();
    let mut workspace = fixture.open();
    let (id, engine, listener, hold) = delayed_auth_refusal(&fixture, &mut workspace, "publish");
    let ticket = workspace.create_ticket("Once only").unwrap();
    std::fs::write(&hold, "hold").unwrap();

    let result = thread::scope(|scope| {
        let publishing = scope.spawn(|| {
            workspace.publish_ticket(
                &engine,
                &ticket.reference,
                &PublishOptions {
                    connection: Some(id.clone()),
                    destination: Some("o/r".into()),
                    ..Default::default()
                },
            )
        });
        replace_while_tracker_refuses(&fixture, &listener, &hold, &id);
        publishing.join().unwrap()
    });
    assert!(
        matches!(
            result,
            Err(Error::Publication(
                PublicationError::Failed { .. } | PublicationError::Unresolved { .. }
            )),
        ),
        "{result:?}"
    );
    assert!(
        workspace
            .show_ticket(&ticket.reference)
            .unwrap()
            .source
            .is_none()
    );
    assert_eq!(
        std::fs::read_to_string(hold.with_extension("requests")).unwrap(),
        "request\n"
    );
}

#[test]
fn testing_a_saved_connection_rechecks_a_replaced_key_after_auth_refusal() {
    let fixture = Fixture::new();
    let mut reader = fixture.open();
    let (id, engine, listener, hold) =
        delayed_auth_refusal(&fixture, &mut reader, "check_connection");
    std::fs::write(&hold, "hold").unwrap();

    let checked = thread::scope(|scope| {
        let reading = scope.spawn(|| reader.test_source_connection(&engine, &id));
        replace_while_tracker_refuses(&fixture, &listener, &hold, &id);
        reading.join().unwrap().unwrap()
    });
    assert_eq!(checked.account, "octo");
}
