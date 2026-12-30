//! Device-local keys. The platform credential store never sees Workspace data.

#[cfg(not(test))]
mod keychain;
mod redaction;
mod rows;
#[cfg(any(target_os = "windows", test))]
mod windows;

pub use redaction::{RedactedStream, Redactions};
pub(crate) use rows::{
    References, STORAGE, forget_backup_rows, migrate_source_references, retain, validate_current,
};

use std::{
    collections::{BTreeMap, HashMap},
    fs::{File, OpenOptions},
    path::Path,
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};

use rusqlite::Connection;
use uuid::{Uuid, Version};

use crate::Error;

/// A key can only be exposed explicitly at the point of use.
pub struct Key(String);

impl Key {
    pub(crate) fn new(value: String) -> Self {
        Self(value)
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

#[derive(Debug)]
pub(crate) enum KeychainError {
    Missing,
    Locked,
    #[cfg(any(target_os = "linux", test))]
    Unavailable,
    Failed,
}

impl KeychainError {
    pub(crate) fn guidance(&self) -> &'static str {
        match self {
            Self::Missing => "the saved credential is missing",
            Self::Locked => {
                "Unlock the operating system keychain or allow ticketd to access it, then try again"
            }
            #[cfg(any(target_os = "linux", test))]
            Self::Unavailable => "Start the operating system keychain, then try again",
            Self::Failed => "Could not use the operating system keychain. Try again",
        }
    }
}

pub(crate) trait Keychain: Send + Sync {
    fn put(&self, reference: Uuid, value: &[u8]) -> Result<(), KeychainError>;
    fn read(&self, reference: Uuid) -> Result<Vec<u8>, KeychainError>;
    fn delete(&self, reference: Uuid) -> Result<(), KeychainError>;
}

#[derive(Clone)]
pub(crate) struct Keys {
    keychain: Arc<dyn Keychain>,
}

static SESSION: LazyLock<Mutex<HashMap<Uuid, String>>> = LazyLock::new(Mutex::default);

impl Default for Keys {
    fn default() -> Self {
        static KEEPER: LazyLock<Keys> = LazyLock::new(|| Keys {
            #[cfg(not(test))]
            keychain: Arc::new(keychain::Platform),
            #[cfg(test)]
            keychain: Arc::new(SessionOnly),
        });
        KEEPER.clone()
    }
}

#[cfg(feature = "test-connector-keys")]
impl Keys {
    pub(crate) fn memory() -> Self {
        #[derive(Default)]
        struct Memory(Mutex<HashMap<Uuid, Vec<u8>>>);

        impl Keychain for Memory {
            fn put(&self, id: Uuid, key: &[u8]) -> Result<(), KeychainError> {
                self.0
                    .lock()
                    .map_err(|_| KeychainError::Failed)?
                    .insert(id, key.into());
                Ok(())
            }

            fn read(&self, id: Uuid) -> Result<Vec<u8>, KeychainError> {
                self.0
                    .lock()
                    .map_err(|_| KeychainError::Failed)?
                    .get(&id)
                    .cloned()
                    .ok_or(KeychainError::Missing)
            }

            fn delete(&self, id: Uuid) -> Result<(), KeychainError> {
                self.0
                    .lock()
                    .map_err(|_| KeychainError::Failed)?
                    .remove(&id);
                Ok(())
            }
        }

        Self {
            keychain: Arc::new(Memory::default()),
        }
    }
}

#[cfg(test)]
struct SessionOnly;

#[cfg(test)]
impl Keychain for SessionOnly {
    fn put(&self, _: Uuid, _: &[u8]) -> Result<(), KeychainError> {
        Err(KeychainError::Unavailable)
    }

    fn read(&self, _: Uuid) -> Result<Vec<u8>, KeychainError> {
        Err(KeychainError::Missing)
    }

    fn delete(&self, _: Uuid) -> Result<(), KeychainError> {
        Ok(())
    }
}

#[cfg(test)]
impl Keys {
    pub(crate) fn using(keychain: Arc<dyn Keychain>) -> Self {
        Self { keychain }
    }
}

impl Keys {
    pub(crate) fn read(&self, reference: Uuid) -> Result<String, KeychainError> {
        if reference.get_version() == Some(Version::Custom) {
            return SESSION
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .get(&reference)
                .cloned()
                .ok_or(KeychainError::Missing);
        }
        self.keychain
            .read(reference)
            .and_then(|bytes| String::from_utf8(bytes).map_err(|_| KeychainError::Failed))
    }

    pub(crate) fn session_fields(references: &References) -> Vec<String> {
        let values = SESSION.lock().unwrap_or_else(|error| error.into_inner());
        references
            .iter()
            .filter(|(_, reference)| values.contains_key(reference))
            .map(|(field, _)| field.clone())
            .collect()
    }

    pub(crate) fn source_references(db: &Connection, id: &str) -> Result<References, Error> {
        rows::source_references(db, id)
    }

    pub(crate) fn link_source_references(
        db: &Connection,
        id: &str,
        references: &References,
    ) -> Result<(), Error> {
        rows::save_source_references(db, id, references)
    }

    // The revision check and the reference switch share a transaction. Staging
    // uses a separate committed write, so recovery can see every attempted put.
    pub(crate) fn save(
        &self,
        db: &Connection,
        id: &str,
        values: BTreeMap<String, Key>,
        on_error: impl Fn(&str, KeychainError) -> Error,
        also: impl FnOnce(&Connection) -> Result<(), Error>,
    ) -> Result<KeyLock, Error> {
        self.save_with(db, values, on_error, |tx, staged| {
            let old = rows::source_references(tx, id)?;
            also(tx)?;
            rows::save_source_references(tx, id, staged)?;
            Ok(staged
                .keys()
                .filter_map(|field| old.get(field).copied())
                .collect())
        })
    }

    pub(crate) fn save_with(
        &self,
        db: &Connection,
        values: BTreeMap<String, Key>,
        on_error: impl Fn(&str, KeychainError) -> Error,
        switch: impl FnOnce(&Connection, &References) -> Result<Vec<Uuid>, Error>,
    ) -> Result<KeyLock, Error> {
        // The caller holds this guard through its post-commit read.
        let writer = lock_writer(db)?;
        if values.is_empty() {
            crate::write_scope::run(db, |tx| rows::mark(tx, switch(tx, &References::new())?))?;
            return Ok(writer);
        }
        let pending: References = values
            .keys()
            .map(|field| (field.clone(), Uuid::new_v4()))
            .collect();
        crate::write_scope::run(db, |tx| rows::mark(tx, pending.values().copied()))?;

        let mut staged = References::new();
        let outcome = (|| {
            for (field, value) in values {
                let reference = pending[&field];
                match self.keychain.put(reference, value.expose().as_bytes()) {
                    Ok(()) => {
                        staged.insert(field, reference);
                    }
                    #[cfg(any(target_os = "linux", test))]
                    Err(KeychainError::Unavailable) => {
                        // A v8 reference can only resolve in this process's memory.
                        let memory =
                            uuid::Builder::from_custom_bytes(*reference.as_bytes()).into_uuid();
                        SESSION
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .insert(memory, value.0);
                        staged.insert(field, memory);
                    }
                    Err(error) => return Err(on_error(&field, error)),
                }
            }
            crate::write_scope::run(db, |tx| {
                let displaced = switch(tx, &staged)?;
                rows::clear(tx, pending.values().copied())?;
                rows::mark(tx, displaced)?;
                Ok(())
            })
        })();
        if outcome.is_err() {
            let mut values = SESSION.lock().unwrap_or_else(|error| error.into_inner());
            for reference in staged.values() {
                if reference.get_version() == Some(Version::Custom) {
                    values.remove(reference);
                }
            }
        }
        self.clean_pending(db);
        outcome.map(|()| writer)
    }

    pub(crate) fn forget<R>(
        &self,
        db: &Connection,
        id: &str,
        also: impl FnOnce(&Connection) -> Result<R, Error>,
    ) -> Result<R, Error> {
        self.forget_with(db, |tx| {
            let old = rows::source_references(tx, id)?;
            Ok((also(tx)?, old.into_values().collect()))
        })
    }

    pub(crate) fn forget_with<R>(
        &self,
        db: &Connection,
        unlink: impl FnOnce(&Connection) -> Result<(R, Vec<Uuid>), Error>,
    ) -> Result<R, Error> {
        let _writer = lock_writer(db)?;
        let result = self.unlink_with(db, unlink)?;
        self.clean_pending(db);
        Ok(result)
    }

    /// The caller holds the Workspace writer lock. Cleanup must run after
    /// releasing any entry lock it took to prepare the unlink.
    pub(crate) fn unlink_with<R>(
        &self,
        db: &Connection,
        unlink: impl FnOnce(&Connection) -> Result<(R, Vec<Uuid>), Error>,
    ) -> Result<R, Error> {
        crate::write_scope::run(db, |tx| {
            let (result, references) = unlink(tx)?;
            rows::mark(tx, references)?;
            Ok(result)
        })
    }

    pub(crate) fn tidy(&self, db: &Connection) -> Result<(), Error> {
        if rows::has_pending(db)? {
            let _writer = lock_writer(db)?;
            self.clean_pending(db);
        }
        Ok(())
    }

    pub(crate) fn clean_pending(&self, db: &Connection) {
        self.clean_pending_for_disconnect(db, None);
    }

    /// Caller holds the key writer lock, and the unlink transaction has committed.
    /// Capture the final value and delete it under one entry lock. A renewal
    /// already in flight can still replace the grant after the local unlink.
    pub(crate) fn clean_pending_for_disconnect(
        &self,
        db: &Connection,
        capture: Option<Uuid>,
    ) -> Option<Key> {
        let mut removed = None;
        if let Err(error) = self.try_clean_pending(db, capture, &mut removed) {
            tracing::warn!(
                error_kind = error.kind().code(),
                "could not finish cleaning up pending keychain entries"
            );
        }
        removed
    }

    fn try_clean_pending(
        &self,
        db: &Connection,
        capture: Option<Uuid>,
        removed: &mut Option<Key>,
    ) -> Result<(), Error> {
        for reference in rows::pending(db)? {
            let capturing = capture == Some(reference);
            let timeout = if capturing {
                BROWSER_ENTRY_WAIT
            } else {
                Duration::from_secs(2)
            };
            let _entry = match lock_entry(&workspace_path(db)?, reference, timeout) {
                Ok(entry) => entry,
                Err(error) => {
                    tracing::warn!(
                        error_kind = error.kind().code(),
                        "could not lock a pending keychain entry"
                    );
                    continue;
                }
            };
            if !rows::is_referenced(db, reference)? {
                if capturing {
                    *removed = self.read(reference).ok().map(Key::new);
                }
                if !matches!(self.delete(reference), Ok(()) | Err(KeychainError::Missing)) {
                    continue;
                }
            }
            crate::write_scope::run(db, |tx| rows::clear(tx, [reference]))?;
        }
        Ok(())
    }

    pub(crate) fn replace(&self, reference: Uuid, value: String) -> Result<(), KeychainError> {
        if reference.get_version() == Some(Version::Custom) {
            let mut values = SESSION.lock().unwrap_or_else(|error| error.into_inner());
            *values.get_mut(&reference).ok_or(KeychainError::Missing)? = value;
            Ok(())
        } else {
            self.keychain.put(reference, value.as_bytes())
        }
    }

    pub(crate) fn delete(&self, reference: Uuid) -> Result<(), KeychainError> {
        if reference.get_version() == Some(Version::Custom) {
            SESSION
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .remove(&reference);
            Ok(())
        } else {
            self.keychain.delete(reference)
        }
    }
}

// Allow a bounded grant exchange and its keychain replacement to finish.
pub(crate) const BROWSER_ENTRY_WAIT: Duration = Duration::from_secs(20);

pub(crate) fn lock_entry(
    workspace: &Path,
    reference: Uuid,
    timeout: Duration,
) -> Result<KeyLock, Error> {
    let mut name = workspace.as_os_str().to_os_string();
    name.push(".key-locks");
    let root = std::path::PathBuf::from(name);
    std::fs::create_dir_all(&root)?;
    lock(&root.join(reference.to_string()), timeout)
}

fn workspace_path(db: &Connection) -> Result<std::path::PathBuf, Error> {
    let path = db
        .path()
        .filter(|path| !path.is_empty())
        .ok_or_else(|| Error::NotFound("the Workspace path for its key store".into()))?;
    crate::workspace_lock::resolve(Path::new(path))
}

pub(crate) fn lock_writer(db: &Connection) -> Result<KeyLock, Error> {
    let mut path = workspace_path(db)?.into_os_string();
    path.push(".key-writer.lock");
    lock(Path::new(&path), Duration::from_secs(2))
}

#[derive(Debug)]
pub(crate) struct KeyLock(File);

impl Drop for KeyLock {
    fn drop(&mut self) {
        // Another thread can fork while this lock is held. Closing our copy
        // alone leaves the lock held until the child reaches exec.
        let _ = fs2::FileExt::unlock(&self.0);
    }
}

fn lock(path: &Path, timeout: Duration) -> Result<KeyLock, Error> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    let start = Instant::now();
    loop {
        match fs2::FileExt::try_lock_exclusive(&file) {
            Ok(()) => return Ok(KeyLock(file)),
            Err(error) if error.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
                if start.elapsed() >= timeout {
                    return Err(crate::source::SourceError::Unavailable(
                        "Another ticketd is updating saved keys. Try again".into(),
                    )
                    .into());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => return Err(error.into()),
        }
    }
}

#[cfg(all(test, unix))]
#[test]
fn a_key_lock_ends_with_its_owner_even_while_a_child_holds_the_file() -> Result<(), Error> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("writer.lock");
    let writer = lock(&path, Duration::ZERO)?;
    let inherited = writer.0.try_clone()?;
    let contender = OpenOptions::new().read(true).write(true).open(&path)?;
    assert!(matches!(
        fs2::FileExt::try_lock_exclusive(&contender),
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock
    ));
    drop(writer);
    fs2::FileExt::try_lock_exclusive(&contender)?;
    drop(inherited);
    Ok(())
}
