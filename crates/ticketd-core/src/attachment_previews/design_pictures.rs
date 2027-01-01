//! The pictures of a Design's screens on this computer (ADR 0080).
//!
//! A picture is a cache: it can always be taken again, and it is never synced, backed
//! up or exported. The store stands beside the managed File folder, one folder per
//! version, so whichever process removes a File also removes the pictures that could
//! show it. A picture is kept only through the preview session that drew it, under the
//! writer lock that File removal holds, so one that finishes late is refused.

use std::{
    collections::VecDeque,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
    time::SystemTime,
};

use rusqlite::Connection;
use sha2::{Digest, Sha256};

use super::{ArtifactAttemptHtmlSession, ArtifactHtmlSession, reject_link};
use crate::{Error, FailureKind, Workspace, artifacts, attachments::attachment_directory};

/// What the store may hold. The pictures used longest ago go first.
const DESIGN_PICTURE_STORE_BYTES: u64 = 500 * 1024 * 1024;
const SUFFIX: &str = ".design-pictures";
/// What pictures that could not be written may take of memory until ticketd quits.
const UNKEPT_BYTES: usize = 64 * 1024 * 1024;

/// Pictures the disk did not take, so that they are not drawn again and again.
#[derive(Default)]
struct Unkept {
    /// By the path each would have, the oldest first.
    pictures: VecDeque<(PathBuf, Vec<u8>)>,
    /// The stores that could not be written to last, and why.
    failed: Vec<(PathBuf, FailureKind)>,
}

static UNKEPT: LazyLock<Mutex<Unkept>> = LazyLock::new(Mutex::default);

fn unkept() -> MutexGuard<'static, Unkept> {
    UNKEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Unkept {
    fn get(&self, path: &Path) -> Option<Vec<u8>> {
        self.pictures
            .iter()
            .find(|(held, _)| held == path)
            .map(|(_, picture)| picture.clone())
    }

    fn hold(&mut self, path: PathBuf, picture: &[u8]) {
        self.pictures.retain(|(held, _)| *held != path);
        self.pictures.push_back((path, picture.to_vec()));
        let mut total: usize = self.pictures.iter().map(|(_, each)| each.len()).sum();
        while total > UNKEPT_BYTES {
            let Some((_, oldest)) = self.pictures.pop_front() else {
                break;
            };
            total -= oldest.len();
        }
    }
}

/// Which picture of a version: a screen or state, how large and in which theme.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DesignPictureKey {
    /// The screen's or state's ID in the version's list of screens.
    pub screen: String,
    /// The size the page is laid out in, in CSS pixels.
    pub viewport: (u32, u32),
    /// The width of the picture in pixels.
    pub width: u32,
    pub dark: bool,
}

fn root_of(attachments: PathBuf) -> PathBuf {
    let mut path = attachments.into_os_string();
    path.push(SUFFIX);
    PathBuf::from(path)
}

/// 32 hex characters of the text's SHA-256: the store's paths stay within what
/// Windows takes.
fn digest(text: &str) -> String {
    let mut hex = format!("{:x}", Sha256::digest(text.as_bytes()));
    hex.truncate(32);
    hex
}

fn version_folder(connection: &Connection, version_id: &str) -> Result<PathBuf, Error> {
    Ok(root_of(attachment_directory(connection)?).join(digest(version_id)))
}

fn file_name(key: &DesignPictureKey) -> String {
    let (width, height) = key.viewport;
    let theme = if key.dark { "dark" } else { "light" };
    format!(
        "{}-{width}x{height}-{}-{theme}.png",
        digest(&key.screen),
        key.width
    )
}

fn discard(folder: &Path) {
    unkept()
        .pictures
        .retain(|(held, _)| !held.starts_with(folder));
    // Never follow a link out of the store.
    if reject_link(folder).is_err() {
        return;
    }
    if let Err(error) = fs::remove_dir_all(folder)
        && error.kind() != ErrorKind::NotFound
    {
        tracing::warn!(error_kind = ?error.kind(), "could not delete Design pictures");
    }
}

/// Deletes the pictures of every version that holds the File.
pub(crate) fn forget_file(connection: &Connection, file_id: &str) -> Result<(), Error> {
    let root = root_of(attachment_directory(connection)?);
    if !root.exists() {
        return Ok(());
    }
    let mut statement =
        connection.prepare("SELECT version_id FROM artifact_members WHERE attachment_id = ?1")?;
    let versions = statement.query_map([file_id], |row| row.get::<_, String>(0))?;
    for version in versions {
        discard(&root.join(digest(&version?)));
    }
    Ok(())
}

/// Deletes the pictures of these versions, as when their contents are released.
pub(crate) fn forget_versions<'a>(
    connection: &Connection,
    versions: impl IntoIterator<Item = &'a String>,
) {
    for version in versions {
        match version_folder(connection, version) {
            Ok(folder) => discard(&folder),
            Err(error) => {
                tracing::warn!(
                    error_kind = error.kind().code(),
                    "could not reach Design pictures"
                );
            }
        }
    }
}

/// A replaced Workspace keeps none of the pictures of the one before it.
pub(crate) fn clear_after_restore(workspace: &Path) {
    discard(&root_of(crate::backup_archive::attachment_root(workspace)));
}

impl Workspace {
    /// The kept picture, if there is one and every File it could show is still here.
    pub fn design_picture(
        &self,
        artifact_id: &str,
        version_id: &str,
        key: &DesignPictureKey,
    ) -> Result<Option<Vec<u8>>, Error> {
        let version = self.artifact(artifact_id, Some(version_id))?.version;
        let folder = version_folder(&self.connection, &version.id)?;
        let path = folder.join(self.picture_file(&version.id, key)?);
        let held = unkept().get(&path);
        if held.is_none() && !path.exists() {
            return Ok(None);
        }
        // A removal this computer only heard of is caught here.
        let removed = artifacts::release::ensure_retained(&self.connection, &version.id)
            .and_then(|()| {
                version
                    .members
                    .iter()
                    // A Design shows what it has left; `picture_file` names the rest.
                    .filter(|member| !self.file_removed(&member.file_id))
                    .try_for_each(|member| self.member_target(member).map(drop))
            })
            .is_err();
        if removed {
            discard(&folder);
            return Ok(None);
        }
        if held.is_some() {
            return Ok(held);
        }
        reject_link(&path).map_err(|failure| Error::Attachment(failure.message))?;
        let picture = match fs::read(&path) {
            Ok(picture) => picture,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        // The time of the last use decides what goes first.
        if let Ok(file) = fs::File::options().write(true).open(&path) {
            let _ = file.set_modified(SystemTime::now());
        }
        Ok(Some(picture))
    }
}

impl Workspace {
    /// A picture's file name. It says which Files of the version were removed when it
    /// was drawn, so one that shows a File since removed is never found again, however
    /// this computer learned of the removal.
    fn picture_file(&self, version_id: &str, key: &DesignPictureKey) -> Result<String, Error> {
        let mut statement = self.connection.prepare_cached(
            "SELECT attachment_id FROM artifact_members WHERE version_id = ?1 ORDER BY 1",
        )?;
        let gone: String = statement
            .query_map([version_id], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .filter(|id| self.file_removed(id))
            .collect();
        let name = file_name(key);
        Ok(if gone.is_empty() {
            name
        } else {
            format!("{}-{name}", digest(&gone))
        })
    }
}

impl Workspace {
    /// Why the last picture drawn here could not be written, as a sentence for the
    /// person. None while pictures are being kept.
    pub fn design_pictures_not_kept(&self) -> Result<Option<&'static str>, Error> {
        let root = root_of(attachment_directory(&self.connection)?);
        Ok(unkept()
            .failed
            .iter()
            .find(|(store, _)| *store == root)
            .map(|(_, why)| match why {
                FailureKind::DiskFull => "ticketd can't keep pictures: the disk is full.",
                _ => "ticketd can't keep pictures on this computer.",
            }))
    }
}

impl ArtifactHtmlSession {
    /// Keeps a picture drawn from this session's pages. `false` when a File the
    /// session reads was removed or its version released since it was opened, or one
    /// could not be read when a page asked for it.
    pub fn keep_picture(
        &self,
        workspace: &Workspace,
        key: &DesignPictureKey,
        png: &[u8],
    ) -> Result<bool, Error> {
        let folder = {
            let _guard = crate::write_scope::begin_immediate(&workspace.connection)?;
            if self.lost_a_file() || self.ensure_unchanged(workspace).is_err() {
                return Ok(false);
            }
            let folder = version_folder(&workspace.connection, self.version_id())?;
            let path = folder.join(workspace.picture_file(self.version_id(), key)?);
            let written = fs::create_dir_all(&folder)
                .map_err(Error::from)
                .and_then(|()| write_whole(&path, png));
            let root = root_of(attachment_directory(&workspace.connection)?);
            let mut unkept = unkept();
            unkept.failed.retain(|(store, _)| *store != root);
            if let Err(error) = written {
                unkept.failed.push((root, error.kind()));
                unkept.hold(path, png);
                return Err(error);
            }
            unkept.pictures.retain(|(held, _)| *held != path);
            folder
        };
        if let Some(root) = folder.parent() {
            prune(root, DESIGN_PICTURE_STORE_BYTES);
        }
        Ok(true)
    }

    /// Writes a picture drawn from this session's pages where an Agent asked for it,
    /// outside the store. `false`, with nothing written, as [`Self::keep_picture`].
    pub fn hand_over_picture(
        &self,
        workspace: &Workspace,
        path: &Path,
        png: &[u8],
    ) -> Result<bool, Error> {
        let _guard = crate::write_scope::begin_immediate(&workspace.connection)?;
        if self.ensure_unchanged(workspace).is_err() {
            return Ok(false);
        }
        write_whole(path, png)?;
        Ok(true)
    }
}

impl ArtifactAttemptHtmlSession {
    /// Runs `keep` while the attempt and every File it shows are still here, under the
    /// writer lock that File removal takes. `None`, with nothing run, once they are not.
    pub fn while_unchanged<T>(
        &self,
        workspace: &Workspace,
        keep: impl FnOnce() -> T,
    ) -> Result<Option<T>, Error> {
        let _guard = crate::write_scope::begin_immediate(&workspace.connection)?;
        Ok(self.ensure_unchanged(workspace).is_ok().then(keep))
    }

    /// The same for unfinished work, whose pictures are never kept in the store.
    pub fn hand_over_picture(
        &self,
        workspace: &Workspace,
        path: &Path,
        png: &[u8],
    ) -> Result<bool, Error> {
        let _guard = crate::write_scope::begin_immediate(&workspace.connection)?;
        if self.ensure_unchanged(workspace).is_err() {
            return Ok(false);
        }
        write_whole(path, png)?;
        Ok(true)
    }
}

/// Puts the whole picture at `path` or nothing.
fn write_whole(path: &Path, png: &[u8]) -> Result<(), Error> {
    let folder = path
        .parent()
        .ok_or_else(|| Error::Artifact("a picture needs a folder".into()))?;
    let mut partial = tempfile::NamedTempFile::new_in(folder)?;
    std::io::Write::write_all(&mut partial, png)?;
    partial
        .persist(path)
        .map_err(|error| Error::from(error.error))?;
    Ok(())
}

/// Deletes the pictures used longest ago until the store is within `limit`.
fn prune(root: &Path, limit: u64) {
    let entries = |folder: &Path| {
        fs::read_dir(folder)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
    };
    let mut pictures: Vec<(SystemTime, u64, PathBuf)> = entries(root)
        .flat_map(|folder| entries(&folder.path()).collect::<Vec<_>>())
        .filter_map(|entry| {
            let data = entry.metadata().ok().filter(fs::Metadata::is_file)?;
            Some((data.modified().ok()?, data.len(), entry.path()))
        })
        .collect();
    let mut total: u64 = pictures.iter().map(|(_, size, _)| size).sum();
    if total <= limit {
        return;
    }
    pictures.sort();
    for (_, size, path) in pictures {
        // Some room is left, so the next picture does not prune again.
        if total <= limit / 10 * 9 {
            break;
        }
        if fs::remove_file(path).is_ok() {
            total -= size;
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::{fs, time::Duration, time::SystemTime};

    use super::prune;

    #[test]
    fn a_full_store_drops_what_was_used_longest_ago() {
        let root = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        for (version, name, age) in [("a", "old", 300), ("b", "used", 10), ("a", "new", 1)] {
            let folder = root.path().join(version);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join(name), [0; 40]).unwrap();
            fs::File::options()
                .write(true)
                .open(folder.join(name))
                .unwrap()
                .set_modified(now - Duration::from_secs(age))
                .unwrap();
        }
        prune(root.path(), 100);
        assert!(!root.path().join("a/old").exists());
        assert!(root.path().join("b/used").exists());
        assert!(root.path().join("a/new").exists());
    }
}
