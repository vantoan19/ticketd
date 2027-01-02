use std::{
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Seek, Write},
    path::{Path, PathBuf},
};

use fs2::FileExt;
use rusqlite::Connection;
use uuid::Uuid;

use crate::{Error, attachments::attachment_directory};

use super::reject_link;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Generation {
    workspace: Uuid,
    target: Uuid,
}

fn sibling(root: PathBuf, suffix: &str) -> PathBuf {
    let mut path = root.into_os_string();
    path.push(suffix);
    PathBuf::from(path)
}

/// One thing a preview's authorization depends on. Removing its marker ends every
/// preview that acquired it.
#[derive(Clone, Copy)]
pub(super) enum Marker<'a> {
    /// A File's current payload.
    Current,
    /// A payload kept by a revision or an Artifact version.
    Kept,
    /// One payload an Artifact version holds, until its revision expires.
    Payload(&'a str),
}

fn invalid_id() -> Error {
    Error::Attachment("Invalid File ID.".into())
}

/// `root` is the Workspace's managed attachment directory, as every path below.
fn marker_path(root: &Path, id: &str, marker: Marker<'_>) -> Result<PathBuf, Error> {
    let id = Uuid::parse_str(id).map_err(|_| invalid_id())?;
    let name = match marker {
        Marker::Current => id.to_string(),
        Marker::Kept => format!("{id}.kept"),
        Marker::Payload(payload) => {
            format!(
                "{id}.{}",
                Uuid::parse_str(payload).map_err(|_| invalid_id())?
            )
        }
    };
    Ok(sibling(root.to_owned(), ".preview-revocations").join(name))
}

fn gate_path(root: &Path) -> PathBuf {
    sibling(root.to_owned(), ".preview-delivery")
}

fn checked_metadata(path: &Path) -> Result<Option<fs::Metadata>, Error> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            reject_link(path).map_err(|failure| Error::Attachment(failure.message))?;
            Ok(Some(metadata))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn checked_directory(path: &Path) -> Result<bool, Error> {
    match checked_metadata(path)? {
        Some(metadata) if metadata.is_dir() => Ok(true),
        Some(_) => Err(Error::Attachment(
            "The HTML preview authorization directory is damaged. Repair it and reopen the preview."
                .into(),
        )),
        None => Ok(false),
    }
}

fn directory(marker: &Path) -> Result<&Path, Error> {
    marker
        .parent()
        .ok_or_else(|| Error::Attachment("Invalid preview storage.".into()))
}

fn read_token(mut file: &File) -> Result<Uuid, Error> {
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() != 16 {
        return Err(Error::Attachment(
            "The HTML preview authorization record is damaged. Repair it and reopen the preview."
                .into(),
        ));
    }
    let mut bytes = [0; 16];
    file.rewind()?;
    file.read_exact(&mut bytes)?;
    Ok(Uuid::from_bytes(bytes))
}

fn write_token(mut file: &File) -> Result<Uuid, Error> {
    let token = Uuid::new_v4();
    file.rewind()?;
    file.write_all(token.as_bytes())?;
    file.set_len(16)?;
    Ok(token)
}

fn open_gate(root: &Path, create: bool) -> Result<Option<File>, Error> {
    let path = gate_path(root);
    match checked_metadata(&path)? {
        Some(metadata) if metadata.is_file() => {
            Ok(Some(OpenOptions::new().read(true).write(true).open(path)?))
        }
        Some(_) => Err(damaged_lock()),
        None if !create => Ok(None),
        None => {
            let gate = OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(path)?;
            write_token(&gate)?;
            gate.sync_all()?;
            Ok(Some(gate))
        }
    }
}

fn damaged_lock() -> Error {
    Error::Attachment(
        "The HTML preview delivery lock is damaged. Repair it and reopen the preview.".into(),
    )
}

/// Everyone takes this before the gate and lets go once inside. Sends share the gate and
/// overlap without end, so whoever wants it alone holds this to stop new ones.
fn turnstile(root: &Path) -> Result<File, Error> {
    let path = sibling(root.to_owned(), ".preview-entry");
    if checked_metadata(&path)?.is_some_and(|metadata| !metadata.is_file()) {
        return Err(damaged_lock());
    }
    let turnstile = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    FileExt::lock_exclusive(&turnstile)?;
    Ok(turnstile)
}

/// The gate for one nonblocking send, without the database. A change to a File drains
/// the sends inside it before it finishes. `None` where no preview was ever authorized.
pub(super) fn delivery_lock(root: &Path) -> Result<Option<File>, Error> {
    if checked_metadata(&gate_path(root))?.is_none() {
        return Ok(None);
    }
    let _turnstile = turnstile(root)?;
    let Some(gate) = open_gate(root, false)? else {
        return Ok(None);
    };
    FileExt::lock_shared(&gate)?;
    Ok(Some(gate))
}

/// The gate alone, with no send inside it, until both files are dropped.
fn alone(root: &Path, create: bool) -> Result<Option<(File, File)>, Error> {
    if !create && checked_metadata(&gate_path(root))?.is_none() {
        return Ok(None);
    }
    let turnstile = turnstile(root)?;
    let Some(gate) = open_gate(root, create)? else {
        return Ok(None);
    };
    FileExt::lock_exclusive(&gate)?;
    Ok(Some((turnstile, gate)))
}

fn current_marker(marker: &Path) -> Result<Option<Uuid>, Error> {
    if !checked_directory(directory(marker)?)? {
        return Ok(None);
    }
    match checked_metadata(marker)? {
        Some(metadata) if metadata.is_file() => Ok(Some(read_token(&File::open(marker)?)?)),
        Some(_) => Err(Error::Attachment(
            "The HTML preview authorization record is damaged. Repair it and reopen the preview."
                .into(),
        )),
        None => Ok(None),
    }
}

pub(super) fn current(
    root: &Path,
    gate: &File,
    id: &str,
    marker: Marker<'_>,
) -> Result<Option<Generation>, Error> {
    let workspace = read_token(gate)?;
    let target = current_marker(&marker_path(root, id, marker)?)?;
    Ok(target.map(|target| Generation { workspace, target }))
}

/// The caller holds SQLite's writer lock. This also serializes gate creation,
/// and other processes can only hold the gate while finishing a ready send.
pub(super) fn acquire(root: &Path, id: &str, marker: Marker<'_>) -> Result<Generation, Error> {
    let (_turnstile, gate) = alone(root, true)?
        .ok_or_else(|| Error::Attachment("Missing HTML preview delivery lock.".into()))?;
    let workspace = read_token(&gate)?;
    let marker = marker_path(root, id, marker)?;
    let target = if let Some(token) = current_marker(&marker)? {
        token
    } else {
        let directory = directory(&marker)?;
        fs::create_dir_all(directory)?;
        reject_link(directory).map_err(|failure| Error::Attachment(failure.message))?;
        let token = Uuid::new_v4();
        let mut staging = tempfile::NamedTempFile::new_in(directory)?;
        staging.write_all(token.as_bytes())?;
        staging.persist(marker).map_err(|error| error.error)?;
        token
    };
    Ok(Generation { workspace, target })
}

fn remove_marker(marker: &Path) -> Result<(), Error> {
    if checked_directory(directory(marker)?)? {
        match fs::remove_file(marker) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

/// Drain the sends under way and remove these markers. If the marker directory is
/// damaged, invalidate every existing preview using the gate token. File moves and
/// recovery can then proceed without that store.
fn fence<'a>(
    connection: &Connection,
    markers: impl FnOnce() -> Result<Vec<(String, Marker<'a>)>, Error>,
) -> Result<(), Error> {
    let root = attachment_directory(connection)?;
    let Some((_turnstile, gate)) = alone(&root, false)? else {
        return Ok(());
    };
    let markers = markers()?;
    let result = markers
        .iter()
        .try_for_each(|(id, marker)| remove_marker(&marker_path(&root, id, *marker)?));
    if let Err(error) = result {
        write_token(&gate)?;
        gate.sync_all()?;
        tracing::warn!(
            error_kind = error.kind().code(),
            error = %error,
            "html preview marker store unavailable"
        );
    }
    Ok(())
}

/// The caller holds SQLite's writer lock, which keeps a new preview from acquiring the
/// marker again before the change commits. Generation changes remain effective after
/// a later Undo.
pub(crate) fn revoke(connection: &Connection, id: &str, include_kept: bool) -> Result<(), Error> {
    super::design_pictures::forget_file(connection, id)?;
    fence(connection, || {
        let mut markers = vec![(id.to_owned(), Marker::Current)];
        if include_kept {
            markers.push((id.to_owned(), Marker::Kept));
        }
        Ok(markers)
    })
}

/// The caller holds SQLite's writer lock and has marked these `(File, revision)` pairs
/// expired. Ends the previews of their payloads before the change finishes.
pub(crate) fn expire(connection: &Connection, revisions: &[(String, String)]) -> Result<(), Error> {
    let mut payloads = Vec::with_capacity(revisions.len());
    let mut statement = connection.prepare_cached(
        "SELECT payload_id FROM attachment_revisions WHERE attachment_id = ?1 AND id = ?2",
    )?;
    for (id, revision) in revisions {
        let payload: String =
            statement.query_row(rusqlite::params![id, revision], |row| row.get(0))?;
        payloads.push((id, payload));
    }
    fence(connection, || {
        Ok(payloads
            .iter()
            .map(|(id, payload)| ((*id).clone(), Marker::Payload(payload)))
            .collect())
    })
}

/// A replaced Workspace already has a new generation. Drain the sends under way, then
/// remove the device-local authorization bookkeeping.
pub(crate) fn clear_after_restore(workspace: &Path) {
    super::design_pictures::clear_after_restore(workspace);
    let root = crate::backup_archive::attachment_root(workspace);
    // A send holds the gate only while it writes without waiting. If the lock cannot be
    // taken the files go all the same, which also ends every preview.
    let _alone = alone(&root, false);
    let markers = sibling(root.clone(), ".preview-revocations");
    if matches!(checked_directory(&markers), Ok(true)) {
        let _ = fs::remove_dir_all(markers);
    }
    let gate = gate_path(&root);
    if matches!(checked_metadata(&gate), Ok(Some(metadata)) if metadata.is_file()) {
        let _ = fs::remove_file(gate);
    }
}
