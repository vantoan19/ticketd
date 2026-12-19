use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

use rusqlite::Connection;
use uuid::Uuid;

use crate::{Error, attachments::attachment_directory};

use super::reject_link;

/// The marker is local to the Workspace and outside the directory scanned for
/// uploads and backups. There is one marker per File that has opened a ZIP.
fn marker_path(connection: &Connection, id: &str) -> Result<PathBuf, Error> {
    let id = Uuid::parse_str(id).map_err(|_| Error::Attachment("Invalid File ID.".into()))?;
    Ok(marker_directory(attachment_directory(connection)?).join(id.to_string()))
}

fn marker_directory(attachment_root: PathBuf) -> PathBuf {
    let mut directory = attachment_root.into_os_string();
    directory.push(".preview-revocations");
    PathBuf::from(directory)
}

fn checked_existing(path: &Path) -> Result<bool, Error> {
    match fs::symlink_metadata(path) {
        Ok(_) => {
            reject_link(path).map_err(|failure| Error::Attachment(failure.message))?;
            Ok(true)
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn existing_marker(connection: &Connection, id: &str) -> Result<Option<PathBuf>, Error> {
    let marker = marker_path(connection, id)?;
    let directory = marker
        .parent()
        .ok_or_else(|| Error::Attachment("Invalid preview storage.".into()))?;
    Ok((checked_existing(directory)? && checked_existing(&marker)?).then_some(marker))
}

pub(super) fn current(connection: &Connection, id: &str) -> Result<Option<Uuid>, Error> {
    let Some(marker) = existing_marker(connection, id)? else {
        return Ok(None);
    };
    let mut file = File::open(marker)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() != 16 {
        return Err(Error::Attachment(
            "Invalid HTML preview authorization record.".into(),
        ));
    }
    let mut bytes = [0; 16];
    file.read_exact(&mut bytes)?;
    Ok(Some(Uuid::from_bytes(bytes)))
}

/// The caller holds the SQLite writer lock, as does the File's revocation path.
pub(super) fn acquire(connection: &Connection, id: &str) -> Result<Uuid, Error> {
    if let Some(generation) = current(connection, id)? {
        return Ok(generation);
    }
    let marker = marker_path(connection, id)?;
    let directory = marker
        .parent()
        .ok_or_else(|| Error::Attachment("Invalid preview storage.".into()))?;
    if !checked_existing(directory)? {
        fs::create_dir_all(directory)?;
        reject_link(directory).map_err(|failure| Error::Attachment(failure.message))?;
    }
    let generation = Uuid::new_v4();
    let mut staging = tempfile::NamedTempFile::new_in(directory)?;
    staging.write_all(generation.as_bytes())?;
    staging.persist(marker).map_err(|error| error.error)?;
    Ok(generation)
}

pub(crate) fn revoke(connection: &Connection, id: &str) -> Result<(), Error> {
    if let Some(marker) = existing_marker(connection, id)? {
        fs::remove_file(marker)?;
    }
    Ok(())
}

/// The Workspace's replacement generation already revokes outstanding previews.
/// Under its exclusive restore lock, drop the old device-local markers as well.
pub(crate) fn clear_after_restore(workspace: &Path) {
    let directory = marker_directory(crate::backup_archive::attachment_root(workspace));
    if matches!(checked_existing(&directory), Ok(true)) {
        let _ = fs::remove_dir_all(directory);
    }
}
