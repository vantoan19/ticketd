use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

use rusqlite::Connection;
use uuid::Uuid;

use crate::{Attachment, Error, attachments::attachment_directory};

use super::{is_html_name, is_zip_name, reject_link};

/// The marker is local to the Workspace and outside the directory scanned for
/// uploads and backups. There is one marker per File that has opened an HTML preview.
fn marker_path(connection: &Connection, id: &str) -> Result<PathBuf, Error> {
    let id = Uuid::parse_str(id).map_err(|_| Error::Attachment("Invalid File ID.".into()))?;
    Ok(marker_directory(attachment_directory(connection)?).join(id.to_string()))
}

fn marker_directory(attachment_root: PathBuf) -> PathBuf {
    let mut directory = attachment_root.into_os_string();
    directory.push(".preview-revocations");
    PathBuf::from(directory)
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
            "Invalid HTML preview authorization directory.".into(),
        )),
        None => Ok(false),
    }
}

fn existing_marker(connection: &Connection, id: &str) -> Result<Option<PathBuf>, Error> {
    let marker = marker_path(connection, id)?;
    let directory = marker
        .parent()
        .ok_or_else(|| Error::Attachment("Invalid preview storage.".into()))?;
    Ok((checked_directory(directory)? && checked_metadata(&marker)?.is_some()).then_some(marker))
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
    if !checked_directory(directory)? {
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

/// A damaged marker store is only relevant to Files with an HTML preview to revoke.
pub(crate) fn revoke_for_move(connection: &Connection, file: &Attachment) -> Result<(), Error> {
    let Err(error) = revoke(connection, &file.id) else {
        return Ok(());
    };
    let has_html = is_html_name(&file.original_filename)
        || is_zip_name(&file.original_filename)
        || connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM attachment_revisions
              WHERE attachment_id = ?1 AND (
                  lower(filename) LIKE '%.zip' OR lower(filename) LIKE '%.html'
                  OR lower(filename) LIKE '%.htm'))",
            [&file.id],
            |row| row.get::<_, bool>(0),
        )?;
    if has_html { Err(error) } else { Ok(()) }
}

/// The Workspace's replacement generation already revokes outstanding previews.
/// Under its exclusive restore lock, drop the old device-local markers as well.
pub(crate) fn clear_after_restore(workspace: &Path) {
    let directory = marker_directory(crate::backup_archive::attachment_root(workspace));
    if matches!(checked_directory(&directory), Ok(true)) {
        let _ = fs::remove_dir_all(directory);
    }
}
