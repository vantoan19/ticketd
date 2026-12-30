use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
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

    pub(super) fn has_retention(&self) -> bool {
        match self {
            Self::Readable(history) => history.entries.values().any(|stored| {
                stored.revision.entry.replaced_at.is_some()
                    || stored.revision.entry.expired_at.is_some()
            }),
            Self::Unreadable(value) => value
                .get("entries")
                .and_then(serde_json::Value::as_object)
                .is_some_and(|entries| {
                    entries.values().any(|stored| {
                        stored.get("revision").is_some_and(|revision| {
                            revision.get("replaced_at").is_some()
                                || revision.get("expired_at").is_some()
                        })
                    })
                }),
        }
    }
}

pub(super) struct LocalRevisionSummary {
    pub(super) id: String,
    pub(super) payload_id: String,
    pub(super) saved_at: Option<String>,
    pub(super) label: Option<String>,
    pub(super) replaced_at: Option<String>,
    pub(super) expired_at: Option<String>,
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

    /// Zero-clone check matching [`Self::publish`]: returns true when publishing
    /// this local history into `manifest` would make no change.
    pub(super) fn matches_manifest(&self, id: &str, manifest: &Manifest) -> bool {
        let Some(listed) = manifest.histories.get(id) else {
            return false;
        };
        let ManifestHistory::Readable(listed) = listed else {
            return true;
        };
        if !listed.usable() {
            return true;
        }
        let incumbent = &listed.entries[&listed.current];
        let contender = self.entries.get(&self.current).filter(|candidate| {
            candidate.object.is_some()
                && candidate.revision.entry.expired_at.is_none()
                && order(&candidate.revision) > order(&incumbent.revision)
                && !listed.entries.get(&self.current).is_some_and(|stored| {
                    order(&stored.revision) > order(&candidate.revision)
                        || (stored.revision.payload_id == candidate.revision.payload_id
                            && stored.revision.entry.expired_at.is_some())
                })
        });
        let (elected, payload) = match contender {
            Some(candidate) => (
                self.current.as_str(),
                candidate.revision.payload_id.as_str(),
            ),
            None => (
                listed.current.as_str(),
                incumbent.revision.payload_id.as_str(),
            ),
        };
        if listed.current != elected {
            return false;
        }
        for (entry_id, candidate) in &self.entries {
            let current = entry_id.as_str() == elected;
            if current && candidate.revision.payload_id.as_str() != payload {
                continue;
            }
            let Some(stored) = listed.entries.get(entry_id) else {
                return false;
            };
            if order(&candidate.revision) > order(&stored.revision) {
                return false;
            }
            if stored.revision.payload_id == candidate.revision.payload_id
                && would_merge_retention(stored, candidate, current)
            {
                return false;
            }
        }
        true
    }

    /// Sound read-only check: returns true if [`Self::apply`] could modify any
    /// row for `id` given the preloaded local attachment/revision/merge state.
    pub(super) fn needs_apply(
        &self,
        id: &str,
        locator: &str,
        version: Option<&str>,
        sha256: Option<&str>,
        local_revisions: Option<&[LocalRevisionSummary]>,
        active_frozen_revision: Option<&str>,
    ) -> bool {
        let current = if let Some(frozen) = active_frozen_revision {
            let Some(frozen) = self.entries.get(frozen) else {
                return false;
            };
            frozen
        } else {
            &self.entries[&self.current]
        };
        let Some(object) = current.object.as_ref() else {
            return true;
        };
        let Some(local_revs) = local_revisions.filter(|revs| !revs.is_empty()) else {
            return true;
        };
        for stored in self.entries.values() {
            let revision = &stored.revision;
            let Some(local) = local_revs.iter().find(|rev| rev.id == revision.entry.id) else {
                return true;
            };
            if order(revision) >= (local.saved_at.as_deref(), local.payload_id.as_str())
                && (local.payload_id != revision.payload_id
                    || (local.label.is_none() && revision.entry.label.is_some())
                    || (local.replaced_at.is_none() && revision.entry.replaced_at.is_some())
                    || (local.expired_at.is_none() && revision.entry.expired_at.is_some()))
            {
                return true;
            }
        }
        if current.revision.locator(id) != locator {
            return true;
        }
        if local_revs.iter().any(|rev| {
            if rev.id == current.revision.entry.id {
                rev.replaced_at.is_some() || rev.expired_at.is_some()
            } else {
                rev.replaced_at.is_none()
            }
        }) {
            return true;
        }
        version != Some(object.version.as_str()) || sha256 != Some(object.sha256.as_str())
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
        connection
            .prepare_cached(
                "INSERT INTO sync_attachments(id, sha256, version, state) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(id) DO UPDATE SET sha256 = excluded.sha256, version = excluded.version,
                    state = excluded.state, progress = 0, attempts = 0, failed = NULL
                 WHERE version IS NOT excluded.version OR sha256 IS NOT excluded.sha256 OR ?5",
            )?
            .execute(params![
                id,
                object.sha256,
                object.version,
                state,
                locator_changed
            ])?;
        Ok(())
    }
}

fn would_merge_retention(
    stored: &StoredRevision,
    candidate: &StoredRevision,
    current: bool,
) -> bool {
    let entry = &stored.revision.entry;
    let incoming = &candidate.revision.entry;
    if current {
        if entry.replaced_at.is_some() {
            return true;
        }
    } else if entry.replaced_at.is_none() && incoming.replaced_at.is_some() {
        return true;
    }
    if entry.label.is_none() && incoming.label.is_some() {
        return true;
    }
    if stored.object.is_none() && candidate.object.is_some() {
        return true;
    }
    if current || entry.label.is_some() {
        entry.expired_at.is_some()
    } else {
        entry.expired_at.is_none() && incoming.expired_at.is_some()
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

/// Bulk-loaded snapshot of local attachment metadata, revisions, Artifact-protected
/// payloads, and active merges for one attachment sync pass.
#[derive(Default)]
struct LocalAttachmentIndex {
    attachments: HashMap<String, crate::Attachment>,
    revisions: HashMap<String, Vec<Revision>>,
    protected_payloads: HashMap<String, HashSet<String>>,
    active_merges: HashMap<String, String>,
}

impl LocalAttachmentIndex {
    fn load(
        connection: &Connection,
        ids: &[&str],
        include_active_merges: bool,
    ) -> Result<Self, Error> {
        if ids.is_empty() {
            return Ok(Self::default());
        }
        let ids_json = serde_json::to_string(ids)?;
        let version: i64 = connection
            .prepare_cached("PRAGMA user_version")?
            .query_row([], |row| row.get(0))?;
        let columns = match version {
            54.. => "a.quarantined, a.added_at, a.purge_state",
            53 => "a.quarantined, a.added_at, 'retained'",
            _ => "0, NULL, 'retained'",
        };
        let uploaded_copy = if version >= 52 {
            "EXISTS(SELECT 1 FROM drive_upload_operations u WHERE u.attachment_id=a.id)"
        } else {
            "0"
        };
        let mut attachments_map = HashMap::with_capacity(ids.len());
        {
            let mut statement = connection.prepare_cached(&format!(
                "SELECT a.id, a.display_name, a.original_filename, a.size_bytes, a.locator, a.kind, {columns}, {uploaded_copy}
                 FROM json_each(?1) ids
                 JOIN attachments a ON a.id = ids.value"
            ))?;
            let mut rows = statement.query([&ids_json])?;
            while let Some(row) = rows.next()? {
                let file = attachments::attachment_row(row)?;
                attachments_map.insert(file.id.clone(), file);
            }
        }
        if attachments_map.is_empty() {
            return Ok(Self::default());
        }
        let mut revisions_map: HashMap<String, Vec<Revision>> =
            HashMap::with_capacity(attachments_map.len());
        {
            let mut statement = connection.prepare_cached(
                "SELECT r.id, r.payload_id, r.filename, r.size_bytes, r.first_saved_at, r.saved_at,
                        COALESCE(r.author, CASE WHEN r.id = r.attachment_id THEN
                            (SELECT actor FROM record_origins WHERE kind = 'attachment' AND record_id = r.attachment_id
                             ORDER BY created_at LIMIT 1) END),
                        r.label, r.replaced_at, r.expired_at, r.attachment_id
                 FROM json_each(?1) ids
                 JOIN attachment_revisions r ON r.attachment_id = ids.value
                 ORDER BY r.attachment_id, r.saved_at DESC, r.id DESC",
            )?;
            let mut rows = statement.query([&ids_json])?;
            while let Some(row) = rows.next()? {
                let attachment_id: String = row.get(10)?;
                let revision = attachment_revisions::revision_from_row(row)?;
                revisions_map
                    .entry(attachment_id)
                    .or_default()
                    .push(revision);
            }
        }
        let mut protected_payloads: HashMap<String, HashSet<String>> = HashMap::new();
        {
            let sql = concat!(
                "SELECT m.attachment_id, m.payload_id FROM json_each(?1) ids
                 JOIN artifact_members m ON m.attachment_id = ids.value
                 WHERE m.version_id NOT IN (",
                crate::artifacts::release::released_versions!(),
                ") UNION ALL
                 SELECT f.attachment_id, f.payload_id FROM json_each(?1) ids
                 JOIN artifact_attempt_files f ON f.attachment_id = ids.value"
            );
            if let Ok(mut statement) = connection.prepare_cached(sql) {
                let mut rows = statement.query([&ids_json])?;
                while let Some(row) = rows.next()? {
                    protected_payloads
                        .entry(row.get(0)?)
                        .or_default()
                        .insert(row.get(1)?);
                }
            }
        }
        let mut active_merges = HashMap::new();
        if include_active_merges {
            let mut statement = connection.prepare_cached(
                "SELECT m.source_id, m.previous_revision
                 FROM json_each(?1) ids
                 JOIN active_attachment_merges m ON m.source_id = ids.value",
            )?;
            let mut rows = statement.query([&ids_json])?;
            while let Some(row) = rows.next()? {
                active_merges.insert(row.get(0)?, row.get(1)?);
            }
        }
        Ok(Self {
            attachments: attachments_map,
            revisions: revisions_map,
            protected_payloads,
            active_merges,
        })
    }

    fn history_for(
        &self,
        connection: &Connection,
        file: &crate::Attachment,
    ) -> Result<Vec<Revision>, Error> {
        if file.kind != crate::AttachmentKind::LocalSnapshot {
            return Ok(Vec::new());
        }
        let Some(stored) = self.revisions.get(&file.id) else {
            return attachment_revisions::history(connection, file);
        };
        let mut revisions = stored.clone();
        let pinned = self.protected_payloads.get(&file.id);
        for revision in &mut revisions {
            revision.entry.pinned = pinned.is_some_and(|set| set.contains(&revision.payload_id));
            attachment_revisions::mark_current(revision, file);
        }
        revisions.sort_by_key(|revision| !revision.entry.current);
        Ok(revisions)
    }

    fn recorded_revision_snapshot(
        &self,
        workspace: &Workspace,
        id: &str,
        revision_id: &str,
    ) -> Result<Option<crate::Attachment>, Error> {
        let Some(file) = self.attachments.get(id) else {
            return Ok(None);
        };
        if file.kind != crate::AttachmentKind::LocalSnapshot {
            return Err(Error::NotFound(revision_id.to_owned()));
        }
        let Some(revisions) = self.revisions.get(id) else {
            if id == revision_id {
                return workspace.recorded_revision_snapshot(id, revision_id);
            }
            return Err(Error::NotFound(revision_id.to_owned()));
        };
        let Some(mut revision) = revisions
            .iter()
            .find(|revision| revision.entry.id == revision_id)
            .cloned()
        else {
            return Err(Error::NotFound(revision_id.to_owned()));
        };
        revision.entry.pinned = self
            .protected_payloads
            .get(id)
            .is_some_and(|set| set.contains(&revision.payload_id));
        attachment_revisions::mark_current(&mut revision, file);
        Ok(revision
            .available()
            .then(|| revision.snapshot(file.clone())))
    }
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
        let candidate_ids: Vec<String> = ids
            .into_iter()
            .filter(|id| {
                !previous
                    .histories
                    .get(id)
                    .is_some_and(|history| history.readable().is_none())
            })
            .collect();
        if candidate_ids.is_empty() {
            return Ok(BTreeMap::new());
        }
        let index = self.read(|workspace| {
            let id_refs: Vec<&str> = candidate_ids.iter().map(String::as_str).collect();
            LocalAttachmentIndex::load(&workspace.connection, &id_refs, true)
        })?;
        enum PlannedObject {
            Known(Option<Entry>),
            Pending,
        }
        struct FilePlan {
            id: String,
            current: String,
            revisions: Vec<(Revision, PlannedObject)>,
        }
        struct PendingRevisionUpload {
            file_id: String,
            file_display_name: String,
            file_added_at: Option<String>,
            revision: Revision,
            snapshot: crate::Attachment,
        }
        enum RevisionUploadOutcome {
            Stored(Entry),
            Unreadable(Error),
        }

        let mut plans = Vec::with_capacity(candidate_ids.len());
        let mut pending_uploads = Vec::new();
        let now = chrono::Utc::now();
        for id in candidate_ids {
            let file = match index.attachments.get(&id) {
                Some(file) => std::borrow::Cow::Borrowed(file),
                None => std::borrow::Cow::Owned(self.attachment(&id)?),
            };
            let mut history = index.history_for(&self.connection, &file)?;
            // Expiry may fall before this file's first sync and before local upkeep.
            for revision in &mut history {
                attachment_revisions::retention::apply_age_expiry(&mut revision.entry, now);
            }
            let previous_current = index.active_merges.get(&id).and_then(|previous_revision| {
                history
                    .iter()
                    .find(|revision| &revision.entry.id == previous_revision && !revision.expired())
            });
            let Some(current) =
                previous_current.or_else(|| history.iter().find(|revision| revision.entry.current))
            else {
                continue;
            };
            let current_id = current.entry.id.clone();
            let mut planned_revisions = Vec::with_capacity(history.len());
            for revision in history {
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
                let planned = match existing {
                    Some(object) => PlannedObject::Known(Some(object.clone())),
                    None if revision.expired()
                        || (listed_expired && revision.entry.label.is_none()) =>
                    {
                        PlannedObject::Known(None)
                    }
                    None => {
                        let snapshot = revision.snapshot(file.as_ref().clone());
                        pending_uploads.push(PendingRevisionUpload {
                            file_id: id.clone(),
                            file_display_name: file.display_name.clone(),
                            file_added_at: file.added_at.clone(),
                            revision: revision.clone(),
                            snapshot,
                        });
                        PlannedObject::Pending
                    }
                };
                planned_revisions.push((revision, planned));
            }
            plans.push(FilePlan {
                id,
                current: current_id,
                revisions: planned_revisions,
            });
        }

        let mut uploaded_entries: BTreeMap<(String, String), Entry> = BTreeMap::new();
        let mut unreadable_files: BTreeSet<String> = BTreeSet::new();
        if !pending_uploads.is_empty() {
            let root = self.attachment_directory()?;
            let mut pending = pending_uploads.into_iter();
            loop {
                let chunk: Vec<PendingRevisionUpload> = pending
                    .by_ref()
                    .take(super::super::engine::transfers::BATCH)
                    .collect();
                if chunk.is_empty() {
                    break;
                }
                super::super::engine::transfers::run_batch(
                    chunk,
                    |job| {
                        let mut source = match crate::attachment_previews::open_retained_snapshot_in(
                            &root,
                            &job.snapshot,
                        ) {
                            Ok((_, file)) => file,
                            Err(error) => {
                                return Ok(RevisionUploadOutcome::Unreadable(Error::Attachment(
                                    error.message,
                                )));
                            }
                        };
                        let key = RemoteKey::new(RemoteKind::Attachment, &job.revision.payload_id);
                        let mut computed = None;
                        let stored = match remote.write_with_digest(
                            folder,
                            &key,
                            &job.revision.entry.filename,
                            None,
                            &mut source,
                            None,
                            &mut computed,
                        ) {
                            Ok(stored) => stored,
                            Err(RemoteError::Other(msg))
                                if computed.is_none()
                                    && msg == "cannot read the content to upload" =>
                            {
                                return Ok(RevisionUploadOutcome::Unreadable(
                                    RemoteError::Other(msg).into(),
                                ));
                            }
                            Err(error) => return Err(error.into()),
                        };
                        let (sha256, size) = match computed {
                            Some(computed) => computed,
                            None => digest(&mut source)?,
                        };
                        Ok(RevisionUploadOutcome::Stored(Entry {
                            name: job.file_display_name.clone(),
                            filename: job.revision.entry.filename.clone(),
                            size,
                            sha256,
                            version: stored.version,
                            added_at: job.file_added_at.clone(),
                            other: BTreeMap::new(),
                        }))
                    },
                    |job, outcome| match outcome? {
                        RevisionUploadOutcome::Stored(entry) => {
                            uploaded_entries.insert((job.file_id, job.revision.entry.id), entry);
                            Ok(())
                        }
                        RevisionUploadOutcome::Unreadable(error) => {
                            if unreadable_files.insert(job.file_id.clone()) {
                                mark_upload_unreadable(&self.connection, &job.file_id)?;
                                self.report_unavailable_revision(
                                    &job.file_id,
                                    &job.revision,
                                    &error,
                                )?;
                            }
                            Ok(())
                        }
                    },
                )?;
            }
        }

        let mut histories = BTreeMap::new();
        for plan in plans {
            if unreadable_files.contains(&plan.id) {
                continue;
            }
            let mut entries = BTreeMap::new();
            for (revision, planned) in plan.revisions {
                let object = match planned {
                    PlannedObject::Known(object) => object,
                    PlannedObject::Pending => {
                        uploaded_entries.remove(&(plan.id.clone(), revision.entry.id.clone()))
                    }
                };
                entries.insert(
                    revision.entry.id.clone(),
                    StoredRevision { revision, object },
                );
            }
            histories.insert(
                plan.id,
                History {
                    current: plan.current,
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
        struct PendingRevisionDownload<'a> {
            id: &'a str,
            stored: &'a StoredRevision,
            object: &'a Entry,
            snapshot: crate::Attachment,
        }
        struct PendingAttachmentGroup<'a> {
            order: usize,
            jobs: Vec<PendingRevisionDownload<'a>>,
        }
        enum RevisionDownloadOutcome {
            Skipped,
            Staged(tempfile::TempDir),
            Unavailable(Error),
        }
        type CompletedGroup<'a> = (
            usize,
            Vec<(
                PendingRevisionDownload<'a>,
                Result<RevisionDownloadOutcome, Error>,
            )>,
        );

        let root = self.attachment_directory()?;
        let candidate_ids: Vec<&str> = manifest
            .histories
            .iter()
            .filter_map(|(id, listed)| {
                let history = listed.readable()?;
                history
                    .entries
                    .iter()
                    .any(|(revision_id, stored)| {
                        revision_id != &history.current
                            && stored.revision.entry.expired_at.is_none()
                    })
                    .then_some(id.as_str())
            })
            .collect();
        if candidate_ids.is_empty() {
            return Ok(());
        }
        let index = self.read(|workspace| {
            LocalAttachmentIndex::load(&workspace.connection, &candidate_ids, false)
        })?;
        let mut candidates: Vec<(usize, PendingRevisionDownload<'_>)> = Vec::new();
        let mut group_count = 0usize;
        for (id, listed) in &manifest.histories {
            let Some(history) = listed.readable() else {
                continue;
            };
            let group_index = group_count;
            let mut added = false;
            for (revision_id, stored) in &history.entries {
                if revision_id == &history.current || stored.revision.entry.expired_at.is_some() {
                    continue;
                }
                match self.prepare_historical_payload_metadata(id, stored, &index) {
                    Ok(Some((snapshot, object))) => {
                        candidates.push((
                            group_index,
                            PendingRevisionDownload {
                                id,
                                stored,
                                object,
                                snapshot,
                            },
                        ));
                        added = true;
                    }
                    Ok(None) | Err(Error::NotFound(_)) => {}
                    Err(error) if is_unavailable_revision_error(&error) => {
                        self.report_unavailable_revision(id, &stored.revision, &error)?;
                    }
                    Err(error) => return Err(error),
                }
            }
            if added {
                group_count += 1;
            }
        }
        if candidates.is_empty() {
            return Ok(());
        }
        let refs: Vec<&crate::Attachment> =
            candidates.iter().map(|(_, job)| &job.snapshot).collect();
        let inspected =
            crate::attachment_previews::inspect_retained_snapshots(&self.connection, &refs, true);
        let mut groups: Vec<PendingAttachmentGroup<'_>> = Vec::new();
        let mut current_group_key: Option<usize> = None;
        for ((group_index, job), outcome) in candidates.into_iter().zip(inspected) {
            if outcome.is_ok() {
                continue;
            }
            if current_group_key == Some(group_index)
                && let Some(group) = groups.last_mut()
            {
                group.jobs.push(job);
            } else {
                let order = groups.len();
                groups.push(PendingAttachmentGroup {
                    order,
                    jobs: vec![job],
                });
                current_group_key = Some(group_index);
            }
        }
        if groups.is_empty() {
            return Ok(());
        }
        fs::create_dir_all(&root)?;
        let mut needs_sync = false;
        let mut remaining = groups.into_iter();
        loop {
            let chunk: Vec<PendingAttachmentGroup<'_>> = remaining
                .by_ref()
                .take(super::super::engine::transfers::BATCH)
                .collect();
            if chunk.is_empty() {
                break;
            }
            let mut completed_groups: Vec<CompletedGroup<'_>> = Vec::with_capacity(chunk.len());
            super::super::engine::transfers::run_batch(
                chunk,
                |group| {
                    let mut results = Vec::with_capacity(group.jobs.len());
                    for (index, job) in group.jobs.iter().enumerate() {
                        // Re-check local payload validity before subsequent revisions of the same
                        // attachment so locally installed copies skip redundant remote downloads.
                        if index > 0
                            && local_payload_valid(
                                &root,
                                job.id,
                                &job.stored.revision.payload_id,
                                &job.snapshot.original_filename,
                                &job.object.sha256,
                                job.object.size,
                            )
                        {
                            results.push(Ok(RevisionDownloadOutcome::Skipped));
                            continue;
                        }
                        let outcome = match stage_historical_payload(
                            remote,
                            folder,
                            &root,
                            &job.stored.revision.payload_id,
                            &job.snapshot.original_filename,
                            job.object,
                        ) {
                            Ok(stage) => Ok(RevisionDownloadOutcome::Staged(stage)),
                            Err(error) if is_unavailable_revision_error(&error) => {
                                Ok(RevisionDownloadOutcome::Unavailable(error))
                            }
                            Err(error) => Err(error),
                        };
                        let stop = outcome.is_err();
                        results.push(outcome);
                        if stop {
                            break;
                        }
                    }
                    Ok(results)
                },
                |group, outcomes| {
                    let results: Vec<_> = group.jobs.into_iter().zip(outcomes?).collect();
                    completed_groups.push((group.order, results));
                    Ok(())
                },
            )?;
            completed_groups.sort_by_key(|(order, _)| *order);
            let mut completed: Vec<(
                PendingRevisionDownload<'_>,
                Result<RevisionDownloadOutcome, Error>,
            )> = completed_groups
                .into_iter()
                .flat_map(|(_, results)| results)
                .collect();
            let first_fatal_pos = completed
                .iter()
                .position(|(_, outcome)| outcome.is_err())
                .unwrap_or(completed.len());
            let mut fatal = if first_fatal_pos < completed.len() {
                completed
                    .split_off(first_fatal_pos)
                    .into_iter()
                    .next()
                    .and_then(|(_, outcome)| outcome.err())
            } else {
                None
            };
            let has_staged = completed
                .iter()
                .any(|(_, outcome)| matches!(outcome, Ok(RevisionDownloadOutcome::Staged(_))));
            let mut unavailable = Vec::new();
            if has_staged {
                // Nothing below may start upload recovery or take this lock again, and the lock
                // is never held across the transfers above.
                let _lock = match attachments::lock_uploads(&root) {
                    Ok(lock) => lock,
                    Err(error) => {
                        if needs_sync {
                            let _ = attachments::sync_directory(&root);
                        }
                        return Err(error);
                    }
                };
                for (job, outcome) in completed {
                    match outcome {
                        Ok(RevisionDownloadOutcome::Skipped) | Err(_) => {}
                        Ok(RevisionDownloadOutcome::Staged(stage)) => {
                            match self.install_staged_revision(
                                &root,
                                job.id,
                                job.stored,
                                &job.snapshot,
                                stage,
                            ) {
                                Ok(renamed) => needs_sync |= renamed,
                                Err(error) if is_unavailable_revision_error(&error) => {
                                    unavailable.push((job.id, &job.stored.revision, error));
                                }
                                Err(error) => {
                                    fatal = Some(error);
                                    break;
                                }
                            }
                        }
                        Ok(RevisionDownloadOutcome::Unavailable(error)) => {
                            unavailable.push((job.id, &job.stored.revision, error));
                        }
                    }
                }
            } else {
                for (job, outcome) in completed {
                    if let Ok(RevisionDownloadOutcome::Unavailable(error)) = outcome {
                        unavailable.push((job.id, &job.stored.revision, error));
                    }
                }
            }
            for (id, revision, error) in unavailable {
                if let Err(notice_error) = self.report_unavailable_revision(id, revision, &error) {
                    if needs_sync {
                        let _ = attachments::sync_directory(&root);
                    }
                    return Err(notice_error);
                }
            }
            if let Some(error) = fatal {
                if needs_sync {
                    let _ = attachments::sync_directory(&root);
                }
                return Err(error);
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

    fn prepare_historical_payload_metadata<'a>(
        &self,
        id: &str,
        stored: &'a StoredRevision,
        index: &LocalAttachmentIndex,
    ) -> Result<Option<(crate::Attachment, &'a Entry)>, Error> {
        let Some(snapshot) =
            index.recorded_revision_snapshot(self, id, &stored.revision.entry.id)?
        else {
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
        if snapshot.quarantined || snapshot.purge_state != crate::AttachmentPurgeState::Retained {
            return Ok(None);
        }
        Ok(Some((snapshot, object)))
    }

    fn prepare_historical_payload<'a>(
        &self,
        id: &str,
        stored: &'a StoredRevision,
    ) -> Result<Option<(crate::Attachment, &'a Entry)>, Error> {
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
            return Ok(None);
        }
        Ok(Some((snapshot, object)))
    }

    fn install_staged_revision(
        &self,
        root: &std::path::Path,
        id: &str,
        stored: &StoredRevision,
        snapshot: &crate::Attachment,
        stage: tempfile::TempDir,
    ) -> Result<bool, Error> {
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
            return Ok(true);
        }
        Ok(false)
    }

    fn fetch_historical_payload(
        &self,
        remote: &dyn RemoteStorage,
        folder: &str,
        id: &str,
        stored: &StoredRevision,
    ) -> Result<(), Error> {
        let root = self.attachment_directory()?;
        let Some((snapshot, object)) = self.prepare_historical_payload(id, stored)? else {
            return Ok(());
        };
        fs::create_dir_all(&root)?;
        let stage = stage_historical_payload(
            remote,
            folder,
            &root,
            &stored.revision.payload_id,
            &snapshot.original_filename,
            object,
        )?;
        // Nothing below may start upload recovery or take this lock again, and the lock is
        // never held across the transfer above.
        let _lock = attachments::lock_uploads(&root)?;
        if self.install_staged_revision(&root, id, stored, &snapshot, stage)? {
            attachments::sync_directory(&root)?;
        }
        Ok(())
    }
}

fn is_unavailable_revision_error(error: &Error) -> bool {
    matches!(
        error,
        Error::Attachment(_)
            | Error::Directory(_)
            | Error::Remote(RemoteError::NotFound | RemoteError::Other(_))
    )
}

fn local_payload_valid(
    root: &std::path::Path,
    id: &str,
    payload_id: &str,
    original_filename: &str,
    expected_sha256: &str,
    expected_size: u64,
) -> bool {
    let path = root
        .join(attachment_revisions::payload_directory(id, payload_id))
        .join("bytes")
        .join(original_filename);
    let Ok(mut file) = File::open(&path) else {
        return false;
    };
    let Ok(meta) = file.metadata() else {
        return false;
    };
    if !meta.is_file() || meta.len() != expected_size {
        return false;
    }
    use sha2::Digest as _;
    let mut hasher = sha2::Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        match std::io::Read::read(&mut file, &mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                total += read as u64;
                hasher.update(&buffer[..read]);
            }
            Err(_) => return false,
        }
    }
    total == expected_size && format!("{:x}", hasher.finalize()) == expected_sha256
}

fn stage_historical_payload(
    remote: &dyn RemoteStorage,
    folder: &str,
    root: &std::path::Path,
    payload_id: &str,
    original_filename: &str,
    object: &Entry,
) -> Result<tempfile::TempDir, Error> {
    let stage = tempfile::Builder::new()
        .prefix(".upload-")
        .tempdir_in(root)?;
    let bytes = stage.path().join("bytes");
    fs::create_dir(&bytes)?;
    let staged = bytes.join(original_filename);
    let key = RemoteKey::new(RemoteKind::Attachment, payload_id);
    let mut output = super::HashingWriter::new(File::create(&staged)?);
    remote.download(folder, &key, &object.version, &mut output)?;
    let (file, sha256, received) = output.finish()?;
    drop(file);
    if sha256 != object.sha256 || received != object.size {
        return Err(Error::Attachment(
            "The retrieved file revision failed its integrity check.".into(),
        ));
    }
    Ok(stage)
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
