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

fn marker_path(connection: &Connection, id: &str, kept: bool) -> Result<PathBuf, Error> {
    let id = Uuid::parse_str(id).map_err(|_| Error::Attachment("Invalid File ID.".into()))?;
    let directory = sibling(attachment_directory(connection)?, ".preview-revocations");
    Ok(directory.join(if kept {
        format!("{id}.kept")
    } else {
        id.to_string()
    }))
}

fn gate_path(connection: &Connection) -> Result<PathBuf, Error> {
    Ok(sibling(
        attachment_directory(connection)?,
        ".preview-delivery",
    ))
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

fn open_gate(connection: &Connection, create: bool) -> Result<Option<File>, Error> {
    let path = gate_path(connection)?;
    match checked_metadata(&path)? {
        Some(metadata) if metadata.is_file() => {
            Ok(Some(OpenOptions::new().read(true).write(true).open(path)?))
        }
        Some(_) => Err(Error::Attachment(
            "The HTML preview delivery lock is damaged. Repair it and reopen the preview.".into(),
        )),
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

/// Both lifecycle writes and delivery enter under SQLite's writer lock. Delivery
/// takes the shared gate before dropping SQLite, so a lifecycle transaction can
/// drain the current nonblocking send and then change the target.
pub(super) fn delivery_lock(connection: &Connection) -> Result<Option<File>, Error> {
    let Some(gate) = open_gate(connection, false)? else {
        return Ok(None);
    };
    FileExt::lock_shared(&gate)?;
    Ok(Some(gate))
}

/// The Workspace writer lock stops new sends. Wait for a send that already
/// entered the gate before publishing an expiry of an individual revision.
pub(crate) fn drain_delivery(connection: &Connection) -> Result<(), Error> {
    if let Some(gate) = open_gate(connection, false)? {
        FileExt::lock_exclusive(&gate)?;
    }
    Ok(())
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
    connection: &Connection,
    gate: &File,
    id: &str,
    kept: bool,
) -> Result<Option<Generation>, Error> {
    let workspace = read_token(gate)?;
    let target = current_marker(&marker_path(connection, id, kept)?)?;
    Ok(target.map(|target| Generation { workspace, target }))
}

/// The caller holds SQLite's writer lock. This also serializes gate creation,
/// and other processes can only hold the gate while finishing a ready send.
pub(super) fn acquire(connection: &Connection, id: &str, kept: bool) -> Result<Generation, Error> {
    let gate = open_gate(connection, true)?
        .ok_or_else(|| Error::Attachment("Missing HTML preview delivery lock.".into()))?;
    FileExt::lock_exclusive(&gate)?;
    let workspace = read_token(&gate)?;
    let marker = marker_path(connection, id, kept)?;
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

/// The caller holds SQLite's writer lock. The separate gate fences socket
/// delivery, and generation changes remain effective after a later Undo.
/// If the marker directory is damaged, invalidate every existing preview using
/// the gate token. File moves and recovery can then proceed without that store.
pub(crate) fn revoke(connection: &Connection, id: &str, include_kept: bool) -> Result<(), Error> {
    super::design_pictures::forget_file(connection, id)?;
    let Some(gate) = open_gate(connection, false)? else {
        return Ok(());
    };
    FileExt::lock_exclusive(&gate)?;
    let result = remove_marker(&marker_path(connection, id, false)?).and_then(|()| {
        if include_kept {
            remove_marker(&marker_path(connection, id, true)?)?;
        }
        Ok(())
    });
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

/// A replaced Workspace already has a new generation. Its exclusive Workspace
/// lock also lets restore remove device-local authorization bookkeeping.
pub(crate) fn clear_after_restore(workspace: &Path) {
    super::design_pictures::clear_after_restore(workspace);
    let root = crate::backup_archive::attachment_root(workspace);
    let markers = sibling(root.clone(), ".preview-revocations");
    if matches!(checked_directory(&markers), Ok(true)) {
        let _ = fs::remove_dir_all(markers);
    }
    let gate = sibling(root, ".preview-delivery");
    if matches!(checked_metadata(&gate), Ok(Some(metadata)) if metadata.is_file()) {
        let _ = fs::remove_file(gate);
    }
}
