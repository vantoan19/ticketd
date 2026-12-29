use std::{
    collections::BTreeMap,
    fs::{self, File},
};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::{
    Entry, MANIFEST, MANIFEST_FORMAT, Manifest, RemoteError, RemoteKey, RemoteKind, RemoteStorage,
    SyncNoticeKind, digest, mark_upload_unreadable, notify, usable,
};
use crate::{
    Error, Workspace,
    attachment_revisions::{self, Revision, merge},
    attachments,
    sync::setup::read_shared,
};

// Preserve unreadable records when publishing unrelated changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum ManifestHistory {
    Readable(History),
    Unreadable(serde_json::Value),
}

impl ManifestHistory {
    pub(super) fn readable(&self) -> Option<&History> {
        match self {
            Self::Readable(history) if history.usable() => Some(history),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct History {
    current: String,
    pub(super) entries: BTreeMap<String, StoredRevision>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct StoredRevision {
    revision: Revision,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) object: Option<Entry>,
}

fn order(revision: &Revision) -> (Option<&str>, &str) {
    (revision.entry.saved_at.as_deref(), &revision.payload_id)
}

impl History {
    /// The original receipt is absent if an offline file first synced after v1 expired.
    pub(super) fn index_entry(&self, id: &str) -> Option<&Entry> {
        self.entries
            .get(id)
            .and_then(|stored| stored.object.as_ref())
            .or_else(|| self.entries.get(&self.current)?.object.as_ref())
    }

    pub(super) fn publish(&self, id: &str, manifest: &mut Manifest) -> bool {
        use std::collections::btree_map::Entry as Slot;
        let listed = match manifest.histories.entry(id.to_owned()) {
            Slot::Vacant(slot) => {
                slot.insert(ManifestHistory::Readable(self.clone()));
                return true;
            }
            Slot::Occupied(slot) => slot.into_mut(),
        };
        let ManifestHistory::Readable(listed) = listed else {
            return false;
        };
        if !listed.usable() {
            return false;
        }
        // Elect the current payload before applying historical metadata. A peer with a
        // slow clock can retire the shared head locally without replacing it remotely.
        let incumbent = &listed.entries[&listed.current];
        let contender = self.entries.get(&self.current).filter(|candidate| {
            candidate.object.is_some()
                && candidate.revision.entry.expired_at.is_none()
                && order(&candidate.revision) > order(&incumbent.revision)
                && !listed.entries.get(&self.current).is_some_and(|stored| {
                    // The elected identity must still resolve to this exact live payload
                    // after merging coalesced saves for the same revision.
                    order(&stored.revision) > order(&candidate.revision)
                        || (stored.revision.payload_id == candidate.revision.payload_id
                            && stored.revision.entry.expired_at.is_some())
                })
        });
        let (elected, payload) = match contender {
            Some(candidate) => (&self.current, &candidate.revision.payload_id),
            None => (&listed.current, &incumbent.revision.payload_id),
        };
        let elected = elected.clone();
        let payload = payload.clone();
        let mut changed = listed.current != elected;
        for (id, candidate) in &self.entries {
            let current = id == &elected;
            if current && candidate.revision.payload_id != payload {
                continue;
            }
            match listed.entries.entry(id.clone()) {
                Slot::Vacant(slot) => {
                    let mut stored = candidate.clone();
                    merge_retention(&mut stored, candidate, current);
                    slot.insert(stored);
                    changed = true;
                }
                Slot::Occupied(mut slot) => {
                    let stored = slot.get_mut();
                    if order(&candidate.revision) > order(&stored.revision) {
                        *stored = candidate.clone();
                        merge_retention(stored, candidate, current);
                        changed = true;
                    } else if stored.revision.payload_id == candidate.revision.payload_id {
                        changed |= merge_retention(stored, candidate, current);
                    }
                }
            }
        }
        listed.current = elected;
        changed
    }

    pub(super) fn stored_payloads(&self) -> impl Iterator<Item = &str> {
        self.entries
            .values()
            .filter(|stored| stored.object.is_some())
            .map(|stored| stored.revision.payload_id.as_str())
    }

    pub(super) fn has_kept_payload(&self, revision: &str) -> bool {
        self.entries
            .get(revision)
            .is_some_and(|stored| stored.object.is_some() && stored.revision.entry.label.is_some())
    }

    fn usable(&self) -> bool {
        self.entries.get(&self.current).is_some_and(|current| {
            current.object.is_some() && current.revision.entry.expired_at.is_none()
        }) && self.entries.iter().all(|(id, stored)| {
            let revision = &stored.revision;
            crate::sync_files::is_guid(id)
                && id == &revision.entry.id
                && crate::sync_files::is_guid(&revision.payload_id)
                && attachments::valid_filename(&revision.entry.filename)
                && i64::try_from(revision.entry.size_bytes).is_ok()
                && stored.object.as_ref().map_or_else(
                    || revision.entry.expired_at.is_some() && revision.entry.label.is_none(),
                    |object| {
                        usable(&revision.payload_id, object)
                            && revision.entry.filename == object.filename
                            && revision.entry.size_bytes == object.size
                            && !object.version.is_empty()
                    },
                )
        })
    }

    pub(super) fn apply(&self, connection: &Connection, id: &str) -> Result<(), Error> {
        let attachment = attachments::read_attachment(connection, id)?;
        // Quarantine owns the local locator until restore or purge completes.
        if attachment.kind != crate::AttachmentKind::LocalSnapshot
            || attachment.quarantined
            || attachment.purge_state != crate::AttachmentPurgeState::Retained
        {
            return Ok(());
        }
        let local = attachment_revisions::history(connection, &attachment)?;
        let merged = merge::active(connection, id)?;
        let current = if let Some(merged) = &merged {
            let Some(frozen) = self.entries.get(&merged.frozen_revision) else {
                return Ok(());
            };
            frozen
        } else {
            &self.entries[&self.current]
        };
        let object = current
            .object
            .as_ref()
            .ok_or_else(|| Error::Sync("The shared current file is missing its receipt.".into()))?;
        let current_local = local.iter().find(|revision| revision.entry.current);
        for stored in self.entries.values() {
            let revision = &stored.revision;
            if local
                .iter()
                .find(|local| local.entry.id == revision.entry.id)
                .is_none_or(|local| order(revision) >= order(local))
            {
                revision.store(connection, id)?;
            }
        }
        let current_is_frozen = current_local
            .map(|local| merge::is_frozen(connection, id, &local.entry.id))
            .transpose()?
            .unwrap_or(false);
        if merged.is_none()
            && !current_is_frozen
            && current_local.is_some_and(|local| order(local) > order(&current.revision))
        {
            attachment_revisions::retention::backfill_replacements(connection, &attachment)?;
            return Ok(());
        }
        let previous_locator = attachment.locator.clone();
        let snapshot = current.revision.snapshot(attachment);
        let locator_changed = snapshot.locator != previous_locator;
        if locator_changed {
            attachment_revisions::set_current(connection, &snapshot)?;
        }
        attachment_revisions::retention::clear_current(connection, id, &current.revision.entry.id)?;
        attachment_revisions::retention::backfill_replacements(connection, &snapshot)?;
        // The upsert below only changes the row for a new version or checksum, or a moved
        // locator. Checking the file costs several file system calls, all inside the write
        // transaction, so a settled file is not opened.
        let settled: bool = connection
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM sync_attachments WHERE id = ?1 AND version IS ?2 AND sha256 IS ?3)",
            )?
            .query_row(params![id, object.version, object.sha256], |row| row.get(0))?;
        if settled && !locator_changed {
            return Ok(());
        }
        let state = if attachments::validate_attachment_bytes(connection, &snapshot).is_ok() {
            "downloaded"
        } else {
            "not_downloaded"
        };
        connection.execute(
            "INSERT INTO sync_attachments(id, sha256, version, state) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET sha256 = excluded.sha256, version = excluded.version,
                state = excluded.state, progress = 0, attempts = 0, failed = NULL
             WHERE version IS NOT excluded.version OR sha256 IS NOT excluded.sha256 OR ?5",
            params![id, object.sha256, object.version, state, locator_changed],
        )?;
        Ok(())
    }
}

/// Retiring a payload updates the receipt's metadata without changing its save order.
fn merge_retention(stored: &mut StoredRevision, candidate: &StoredRevision, current: bool) -> bool {
    let mut changed = false;
    let entry = &mut stored.revision.entry;
    let incoming = &candidate.revision.entry;
    if current {
        changed |= entry.replaced_at.take().is_some();
    } else if entry.replaced_at.is_none() && incoming.replaced_at.is_some() {
        entry.replaced_at.clone_from(&incoming.replaced_at);
        changed = true;
    }
    if entry.label.is_none() && incoming.label.is_some() {
        entry.label.clone_from(&incoming.label);
        changed = true;
    }
    if stored.object.is_none() && candidate.object.is_some() {
        stored.object.clone_from(&candidate.object);
        changed = true;
    }
    if current || entry.label.is_some() {
        changed |= entry.expired_at.take().is_some();
    } else if entry.expired_at.is_none() && incoming.expired_at.is_some() {
        entry.expired_at.clone_from(&incoming.expired_at);
        changed = true;
    }
    changed
}

impl Workspace {
    pub(super) fn upload_attachment_histories(
        &mut self,
        remote: &dyn RemoteStorage,
        folder: &str,
        listed: Option<&str>,
        known_manifest: Option<&Manifest>,
    ) -> Result<BTreeMap<String, History>, Error> {
        let mut statement = self.connection.prepare_cached(
            "SELECT DISTINCT a.id FROM attachment_revisions r JOIN attachments a ON a.id = r.attachment_id
             WHERE (r.payload_id != a.id OR r.label IS NOT NULL) AND a.kind = 'local_snapshot'
               AND a.quarantined = 0 AND a.purge_state = 'retained'",
        )?;
        let ids = statement
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        if ids.is_empty() {
            return Ok(BTreeMap::new());
        }
        let fetched_manifest;
        let previous: &Manifest = match known_manifest {
            Some(manifest) => manifest,
            None => {
                fetched_manifest =
                    self.shared_file(remote, folder, MANIFEST, listed, &mut |_| false)?;
                &fetched_manifest
            }
        };
        let mut histories = BTreeMap::new();
        'files: for id in ids {
            let listed = previous.histories.get(&id);
            if listed.is_some_and(|history| history.readable().is_none()) {
                continue;
            }

            let file = self.attachment(&id)?;
            let mut history = attachment_revisions::history(&self.connection, &file)?;
            let now = chrono::Utc::now();
            // Expiry may fall before this file's first sync and before local upkeep.
            for revision in &mut history {
                attachment_revisions::retention::apply_age_expiry(&mut revision.entry, now);
            }
            let merged = merge::active(&self.connection, &id)?;
            let previous_current = merged.as_ref().and_then(|merge| {
                history.iter().find(|revision| {
                    revision.entry.id == merge.previous_revision && !revision.expired()
                })
            });
            let Some(current) =
                previous_current.or_else(|| history.iter().find(|revision| revision.entry.current))
            else {
                continue;
            };
            let mut entries = BTreeMap::new();
            for revision in &history {
                let listed_revision = previous
                    .histories
                    .get(&id)
                    .and_then(ManifestHistory::readable)
                    .and_then(|history| history.entries.get(&revision.entry.id))
                    .filter(|stored| stored.revision.payload_id == revision.payload_id);
                let existing = match listed_revision {
                    Some(stored) => stored.object.as_ref(),
                    None if revision.payload_id == id => previous.attachments.get(&id),
                    None => None,
                };
                let listed_expired = listed_revision
                    .is_some_and(|stored| stored.revision.entry.expired_at.is_some());
                let object = match existing {
                    Some(object) => Some(object.clone()),
                    None if revision.expired()
                        || (listed_expired && revision.entry.label.is_none()) =>
                    {
                        None
                    }
                    None => {
                        let snapshot = revision.snapshot(file.clone());
                        let source =
                            attachments::validate_attachment_bytes(&self.connection, &snapshot)
                                .and_then(|path| Ok(File::open(path)?))
                                .and_then(|mut file| {
                                    let (sha256, size) = digest(&mut file)?;
                                    Ok((file, sha256, size))
                                });
                        let (mut source, sha256, size) = match source {
                            Ok(source) => source,
                            Err(error) => {
                                mark_upload_unreadable(&self.connection, &id)?;
                                self.report_unavailable_revision(&id, revision, &error)?;
                                continue 'files;
                            }
                        };
                        let key = RemoteKey::new(RemoteKind::Attachment, &revision.payload_id);
                        let stored = remote.write(
                            folder,
                            &key,
                            &revision.entry.filename,
                            None,
                            &mut source,
                        )?;
                        Some(Entry {
                            name: file.display_name.clone(),
                            filename: revision.entry.filename.clone(),
                            size,
                            sha256,
                            version: stored.version,
                            added_at: file.added_at.clone(),
                            other: BTreeMap::new(),
                        })
                    }
                };
                entries.insert(
                    revision.entry.id.clone(),
                    StoredRevision {
                        revision: revision.clone(),
                        object,
                    },
                );
            }
            histories.insert(
                id,
                History {
                    current: current.entry.id.clone(),
                    entries,
                },
            );
        }
        Ok(histories)
    }

    pub(super) fn cached_attachment_manifest(&self) -> Result<Manifest, Error> {
        let content: Option<String> = self
            .connection
            .query_row(
                "SELECT content FROM sync_files WHERE kind = 'devices' AND id = ?1",
                [MANIFEST],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
        content.map_or_else(
            || Ok(Manifest::default()),
            |content| read_shared(content.as_bytes(), MANIFEST_FORMAT),
        )
    }

    /// Fetch an older payload on demand using the managed Workspace storage.
    pub fn download_attachment_revision(
        &self,
        remote: &dyn RemoteStorage,
        id: &str,
        revision_id: &str,
    ) -> Result<(), Error> {
        if self.attachment_revision_path(id, revision_id).is_ok() {
            return Ok(());
        }
        let folder: Option<String> =
            self.connection
                .query_row("SELECT folder FROM sync_state", [], |row| row.get(0))?;
        let folder = folder.ok_or_else(|| {
            Error::Sync("This Workspace is not connected to a sync folder.".into())
        })?;
        let manifest = self.cached_attachment_manifest()?;
        let stored = manifest
            .histories
            .get(id)
            .and_then(ManifestHistory::readable)
            .and_then(|history| history.entries.get(revision_id))
            .filter(|stored| stored.revision.entry.expired_at.is_none())
            .ok_or_else(|| Error::Attachment("This revision's bytes are unavailable.".into()))?;
        self.fetch_historical_payload(remote, &folder, id, stored)
    }

    pub(super) fn download_attachment_histories(
        &self,
        remote: &dyn RemoteStorage,
        folder: &str,
        manifest: &Manifest,
    ) -> Result<(), Error> {
        if manifest.histories.is_empty() {
            return Ok(());
        }
        let root = self.attachment_directory()?;
        let mut root_created = false;
        let mut needs_sync = false;
        for (id, listed) in &manifest.histories {
            let Some(history) = listed.readable() else {
                continue;
            };
            for (revision_id, stored) in &history.entries {
                if revision_id == &history.current || stored.revision.entry.expired_at.is_some() {
                    continue;
                }
                match self.fetch_historical_payload_deferred(
                    remote,
                    folder,
                    &root,
                    &mut root_created,
                    id,
                    stored,
                    false,
                ) {
                    Ok(renamed) => {
                        needs_sync |= renamed;
                    }
                    Err(Error::NotFound(_)) => {}
                    Err(
                        error @ (Error::Attachment(_)
                        | Error::Directory(_)
                        | Error::Remote(RemoteError::NotFound | RemoteError::Other(_))),
                    ) => {
                        self.report_unavailable_revision(id, &stored.revision, &error)?;
                    }
                    Err(error) => {
                        if needs_sync {
                            let _ = attachments::sync_directory(&root);
                        }
                        return Err(error);
                    }
                }
            }
        }
        if needs_sync {
            attachments::sync_directory(&root)?;
        }
        Ok(())
    }

    fn report_unavailable_revision(
        &self,
        id: &str,
        revision: &Revision,
        error: &Error,
    ) -> Result<(), Error> {
        notify(
            &self.connection,
            &format!("attachment-revision:{id}:{}", revision.payload_id),
            &SyncNoticeKind::UnreadableFile {
                path: format!("attachments/{}", revision.entry.filename),
                reason: error.to_string(),
            },
        )
    }

    fn fetch_historical_payload(
        &self,
        remote: &dyn RemoteStorage,
        folder: &str,
        id: &str,
        stored: &StoredRevision,
    ) -> Result<(), Error> {
        let root = self.attachment_directory()?;
        let mut root_created = false;
        self.fetch_historical_payload_deferred(
            remote,
            folder,
            &root,
            &mut root_created,
            id,
            stored,
            true,
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn fetch_historical_payload_deferred(
        &self,
        remote: &dyn RemoteStorage,
        folder: &str,
        root: &std::path::Path,
        root_created: &mut bool,
        id: &str,
        stored: &StoredRevision,
        sync_now: bool,
    ) -> Result<bool, Error> {
        let Some(snapshot) = self.recorded_revision_snapshot(id, &stored.revision.entry.id)? else {
            // Report why there is nothing to fetch: the File is gone, or the revision expired.
            attachments::read_attachment(&self.connection, id)?;
            return Err(attachment_revisions::expired_revision());
        };
        let object = stored
            .object
            .as_ref()
            .ok_or_else(|| Error::Attachment("This revision's bytes are unavailable.".into()))?;
        if snapshot.locator != stored.revision.locator(id) {
            return Err(Error::Attachment(
                "The file changed while its revision was being fetched.".into(),
            ));
        }
        if snapshot.quarantined
            || snapshot.purge_state != crate::AttachmentPurgeState::Retained
            || attachments::validate_attachment_bytes(&self.connection, &snapshot).is_ok()
        {
            return Ok(false);
        }
        if !*root_created {
            fs::create_dir_all(root)?;
            *root_created = true;
        }
        let stage = tempfile::Builder::new()
            .prefix(".upload-")
            .tempdir_in(root)?;
        let bytes = stage.path().join("bytes");
        fs::create_dir(&bytes)?;
        let staged = bytes.join(&snapshot.original_filename);
        let key = RemoteKey::new(RemoteKind::Attachment, &stored.revision.payload_id);
        let mut output = super::HashingWriter::new(File::create(&staged)?);
        remote.download(folder, &key, &object.version, &mut output)?;
        let (file, sha256, received) = output.finish()?;
        drop(file);
        if (sha256, received) != (object.sha256.clone(), object.size) {
            return Err(Error::Attachment(
                "The retrieved file revision failed its integrity check.".into(),
            ));
        }
        // Nothing below may start upload recovery or take this lock again, and the lock is
        // never held across the transfer above.
        let _lock = attachments::lock_uploads(root)?;
        let latest = match self.recorded_revision_snapshot(id, &stored.revision.entry.id) {
            Ok(Some(latest)) => latest,
            // The File is gone, or the revision expired or is gone, while downloading.
            Ok(None) | Err(Error::NotFound(_)) => return Ok(false),
            Err(error) => return Err(error),
        };
        if latest.locator != snapshot.locator
            || latest.quarantined
            || latest.purge_state != crate::AttachmentPurgeState::Retained
        {
            return Ok(false);
        }
        if attachments::validate_attachment_bytes(&self.connection, &latest).is_err() {
            let target = root.join(attachment_revisions::payload_directory(
                id,
                &stored.revision.payload_id,
            ));
            fs::rename(stage.path(), target)?;
            if sync_now {
                attachments::sync_directory(root)?;
                return Ok(false);
            }
            return Ok(true);
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_one_client_refuses_to_read_a_versioned_manifest_for_write() {
        let bytes = br#"{"format":2,"attachments":{},"histories":{}}"#;
        assert!(
            matches!(read_shared::<Manifest>(bytes, 1), Err(Error::Sync(message)) if message.contains("newer ticketd"))
        );
        assert!(read_shared::<Manifest>(bytes, MANIFEST_FORMAT).is_ok());
    }

    #[test]
    fn format_two_client_refuses_to_read_a_manifest_with_expiry_for_write() {
        let bytes = br#"{"format":3,"attachments":{},"histories":{}}"#;
        assert!(
            matches!(read_shared::<Manifest>(bytes, super::super::HISTORY_FORMAT), Err(Error::Sync(message)) if message.contains("newer ticketd"))
        );
        assert!(read_shared::<Manifest>(bytes, MANIFEST_FORMAT).is_ok());
    }

    /// Every desktop puts its entries back into a damaged manifest, so damage must not stop runs.
    #[test]
    fn a_damaged_manifest_reads_as_empty_and_a_malformed_one_stops_the_run() {
        let damaged = b"{\"format\":4,\"attachments\":{\"a\":{\"name\":\"\xff\"}}}";
        let read = read_shared::<Manifest>(damaged, MANIFEST_FORMAT).unwrap();
        assert!(read.attachments.is_empty());

        let malformed = br#"{"format":4,"attachments":5}"#;
        assert!(
            matches!(read_shared::<Manifest>(malformed, MANIFEST_FORMAT), Err(Error::Sync(message)) if message.contains("invalid versioned data"))
        );
    }

    #[test]
    fn an_older_coalesced_payload_cannot_elect_its_newer_expired_generation() {
        const FILE: &str = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
        const INCUMBENT: &str = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";
        const COALESCED: &str = "cccccccc-cccc-cccc-cccc-cccccccccccc";
        const EXPIRED_PAYLOAD: &str = "dddddddd-dddd-dddd-dddd-dddddddddddd";
        let receipt = |id: &str, payload: &str, saved_at: &str, expired: bool| {
            let object = (!expired).then(|| Entry {
                name: "File".into(),
                filename: "file.txt".into(),
                size: 1,
                sha256: "a".repeat(64),
                version: "remote".into(),
                added_at: None,
                other: BTreeMap::new(),
            });
            StoredRevision {
                revision: Revision {
                    payload_id: payload.into(),
                    entry: crate::AttachmentRevision {
                        id: id.into(),
                        filename: "file.txt".into(),
                        size_bytes: 1,
                        first_saved_at: Some(saved_at.into()),
                        saved_at: Some(saved_at.into()),
                        replaced_at: None,
                        expired_at: expired.then(|| "2026-12-01T00:00:00Z".into()),
                        author: None,
                        label: None,
                        current: !expired,
                        merged_source: None,
                        pinned: false,
                    },
                },
                object,
            }
        };
        let mut manifest = Manifest::default();
        manifest.histories.insert(
            FILE.into(),
            ManifestHistory::Readable(History {
                current: INCUMBENT.into(),
                entries: BTreeMap::from([
                    (
                        INCUMBENT.into(),
                        receipt(INCUMBENT, INCUMBENT, "2026-10-01T00:00:00Z", false),
                    ),
                    (
                        COALESCED.into(),
                        receipt(COALESCED, EXPIRED_PAYLOAD, "2026-10-15T00:00:00Z", true),
                    ),
                ]),
            }),
        );
        let incoming = History {
            current: COALESCED.into(),
            entries: BTreeMap::from([(
                COALESCED.into(),
                receipt(COALESCED, COALESCED, "2026-10-10T00:00:00Z", false),
            )]),
        };

        assert!(!incoming.publish(FILE, &mut manifest));
        let resolved = manifest
            .histories
            .get(FILE)
            .and_then(ManifestHistory::readable);
        assert_eq!(
            resolved.map(|history| history.current.as_str()),
            Some(INCUMBENT)
        );
        assert_eq!(
            resolved
                .and_then(|history| history.entries.get(COALESCED))
                .map(|stored| stored.revision.payload_id.as_str()),
            Some(EXPIRED_PAYLOAD)
        );
    }
}
