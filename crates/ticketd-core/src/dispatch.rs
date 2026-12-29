//! Orders a first transport write with changes to its saved authority.

use std::{
    fs::{File, OpenOptions},
    path::Path,
    time::{Duration, Instant},
};

use rusqlite::Connection;

use crate::Error;

fn lock(db: &Connection) -> Result<File, Error> {
    let path = db
        .path()
        .filter(|path| !path.is_empty())
        .ok_or_else(|| Error::NotFound("the Workspace path for connector dispatch".into()))?;
    let mut path = crate::workspace_lock::resolve(Path::new(path))?.into_os_string();
    path.push(".dispatch.lock");
    Ok(OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?)
}

/// Validate and commit before invoking the synchronous effect. The lease
/// continues to order permission changes while the SQLite writer is free.
pub(crate) fn with_current<T>(
    db: &Connection,
    validate: impl FnOnce(&Connection) -> Result<bool, Error>,
    effect: impl FnOnce() -> T,
) -> Result<Option<T>, Error> {
    let tx = crate::write_scope::begin_immediate(db)?;
    if !validate(&tx)? {
        return Ok(None);
    }
    let lease = lock(&tx)?;
    fs2::FileExt::try_lock_shared(&lease)?;
    tx.commit()?;
    let result = effect();
    drop(lease);
    Ok(Some(result))
}

/// Must follow acquisition of SQLite's writer in an authority mutation. Once
/// the preceding dispatch is finished, no new dispatcher can enter until this
/// transaction commits, so the exclusive lease can immediately be released.
pub(crate) fn before_authority_change(db: &Connection) -> Result<(), Error> {
    if db.is_autocommit() {
        return Err(Error::Chat("Connector authority must be changed in a write transaction.".into()));
    }
    let lock = lock(db)?;
    let until = Instant::now() + Duration::from_millis(100);
    loop {
        match fs2::FileExt::try_lock_exclusive(&lock) {
            Ok(()) => return Ok(()),
            Err(error) if error.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
                if Instant::now() >= until {
                    return Err(rusqlite::Error::SqliteFailure(
                        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                        Some("A connector is dispatching. Try again.".into()),
                    )
                    .into());
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(error) => return Err(error.into()),
        }
    }
}
