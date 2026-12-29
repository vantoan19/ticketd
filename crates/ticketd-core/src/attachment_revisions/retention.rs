use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::Path,
};

use chrono::{DateTime, Duration, SecondsFormat, Utc};
use rusqlite::{Connection, params};

use super::{AttachmentRevision, history, payload_directory};
use crate::{
    Attachment, AttachmentKind, AttachmentPurgeState, Error, Workspace, attachment_cleanup,
    attachments, write_scope,
};

const RETENTION_DAYS: i64 = 30;
const AUTOMATIC_LIMIT: usize = 100;

pub(super) fn age_expiry(
    revision: &AttachmentRevision,
    now: DateTime<Utc>,
) -> Option<DateTime<Utc>> {
    if revision.current || revision.label.is_some() || revision.pinned {
        return None;
    }
    DateTime::parse_from_rfc3339(revision.replaced_at.as_deref()?)
        .ok()?
        .to_utc()
        .checked_add_signed(Duration::days(RETENTION_DAYS))
        .filter(|deadline| *deadline <= now)
}

pub(crate) fn apply_age_expiry(revision: &mut AttachmentRevision, now: DateTime<Utc>) {
    if revision.expired_at.is_none()
        && let Some(deadline) = age_expiry(revision, now)
    {
        revision.expired_at = Some(deadline.to_rfc3339_opts(SecondsFormat::Millis, true));
    }
}

pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "ALTER TABLE attachment_revisions ADD COLUMN replaced_at TEXT;
         ALTER TABLE attachment_revisions ADD COLUMN expired_at TEXT;",
    )?;
    for id in versioned_attachments(connection)? {
        let file = attachments::read_attachment(connection, &id)?;
        backfill_replacements(connection, &file)?;
    }
    Ok(())
}

fn versioned_attachments(connection: &Connection) -> Result<Vec<String>, Error> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT attachment_id FROM attachment_revisions WHERE id != attachment_id",
    )?;
    Ok(statement
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

pub(crate) fn record_replacement(
    connection: &Connection,
    attachment_id: &str,
    displaced: &str,
    replaced_at: &str,
) -> Result<(), Error> {
    connection.execute(
        "UPDATE attachment_revisions SET replaced_at = ?3
         WHERE attachment_id = ?1 AND id = ?2 AND replaced_at IS NULL",
        params![attachment_id, displaced, replaced_at],
    )?;
    Ok(())
}

pub(crate) fn clear_current(
    connection: &Connection,
    attachment_id: &str,
    revision_id: &str,
) -> Result<(), Error> {
    connection
        .prepare_cached(
            "UPDATE attachment_revisions SET replaced_at = NULL, expired_at = NULL
             WHERE attachment_id = ?1 AND id = ?2 AND (replaced_at IS NOT NULL OR expired_at IS NOT NULL)",
        )?
        .execute(params![attachment_id, revision_id])?;
    Ok(())
}

// Older clients recorded the beginning of each save window. A later save coalesced
// into the successor must not extend the preceding revision's retention.
pub(crate) fn backfill_replacements(
    connection: &Connection,
    file: &Attachment,
) -> Result<(), Error> {
    let revisions: Vec<_> = history(connection, file)?
        .into_iter()
        .filter(|revision| {
            // A separately kept copy was never the current payload.
            revision.entry.current
                || revision.entry.label.is_none()
                || revision.entry.replaced_at.is_some()
        })
        .collect();
    for pair in revisions.windows(2) {
        let [successor, older] = pair else { continue };
        if older.entry.replaced_at.is_none()
            && !older.entry.current
            && let Some(at) = &successor.entry.first_saved_at
        {
            record_replacement(connection, &file.id, &older.entry.id, at)?;
        }
    }
    Ok(())
}

pub(crate) fn mark_file(
    connection: &Connection,
    file: &Attachment,
    now: DateTime<Utc>,
) -> Result<(), Error> {
    if file.purge_state != AttachmentPurgeState::Retained {
        return Ok(());
    }
    let expired_at = now.to_rfc3339_opts(SecondsFormat::Millis, true);
    let automatic = history(connection, file)?.into_iter().filter(|revision| {
        !revision.entry.current
            && revision.entry.label.is_none()
            && !revision.entry.pinned
            && !revision.expired()
    });
    let mut preview_expired = false;
    for (index, revision) in automatic.enumerate() {
        if age_expiry(&revision.entry, now).is_some() || index >= AUTOMATIC_LIMIT {
            let updated = connection.execute(
                "UPDATE attachment_revisions SET expired_at = ?3
                 WHERE attachment_id = ?1 AND id = ?2 AND expired_at IS NULL",
                params![file.id, revision.entry.id, expired_at],
            )?;
            preview_expired |= updated != 0
                && crate::attachment_previews::is_live_html_name(&revision.entry.filename);
        }
    }
    if preview_expired {
        crate::attachment_previews::authorization::drain_delivery(connection)?;
    }
    Ok(())
}

fn collect_expired_snapshots(tx: &Connection, id: &str) -> Result<Vec<Attachment>, Error> {
    let file = attachments::read_attachment(tx, id)?;
    if file.purge_state != AttachmentPurgeState::Retained {
        return Ok(Vec::new());
    }
    let revisions = history(tx, &file)?;
    let live: BTreeSet<_> = revisions
        .iter()
        .filter(|revision| !revision.expired())
        .map(|revision| revision.locator(id))
        .collect();
    Ok(revisions
        .iter()
        .filter(|revision| revision.expired())
        .map(|revision| revision.snapshot(file.clone()))
        .filter(|snapshot| snapshot.locator != file.locator && !live.contains(&snapshot.locator))
        .collect())
}

fn unlink_expired_snapshots(root: &Path, snapshots: &[Attachment]) {
    for snapshot in snapshots {
        for location in ["bytes", "quarantine"] {
            if let Err(error) = attachment_cleanup::remove_payload(root, snapshot, location) {
                tracing::warn!(%error, "Could not reclaim an expired file revision");
            }
        }
    }
}

/// The caller holds the upload lock. Committed expiry records make unlinking retryable.
pub(crate) fn reclaim_file(connection: &Connection, root: &Path, id: &str) {
    match collect_expired_snapshots(connection, id) {
        Ok(snapshots) => unlink_expired_snapshots(root, &snapshots),
        Err(error) => tracing::warn!(%error, "Could not check expired file revisions for cleanup"),
    }
}

pub(crate) fn retained_bytes_for(
    connection: &Connection,
    files: &[Attachment],
) -> Result<HashMap<String, u64>, Error> {
    let mut result = HashMap::new();
    let eligible: HashMap<&str, &Attachment> = files
        .iter()
        .filter(|file| {
            file.kind == AttachmentKind::LocalSnapshot
                && file.purge_state == AttachmentPurgeState::Retained
        })
        .map(|file| (file.id.as_str(), file))
        .collect();
    if eligible.is_empty() {
        return Ok(result);
    }
    let ids = serde_json::to_string(&eligible.keys().copied().collect::<Vec<_>>())?;
    let mut statement = connection.prepare_cached(
        "SELECT attachment_id, payload_id, filename, size_bytes
         FROM attachment_revisions
         WHERE attachment_id IN (SELECT value FROM json_each(?1))",
    )?;
    let mut rows = statement.query([&ids])?;
    let mut seen_locators = HashSet::<(String, String)>::new();
    let mut candidates: Vec<(String, u64, Attachment)> = Vec::new();
    while let Some(row) = rows.next()? {
        let attachment_id: String = row.get(0)?;
        let Some(&file) = eligible.get(attachment_id.as_str()) else {
            continue;
        };
        let payload_id: String = row.get(1)?;
        let filename: String = row.get(2)?;
        let size_bytes: u64 = row.get(3)?;
        let locator = format!(
            "{}/bytes/{filename}",
            payload_directory(&file.id, &payload_id)
        );
        if locator == file.locator {
            continue;
        }
        if seen_locators.insert((attachment_id.clone(), locator.clone())) {
            let mut snapshot = file.clone();
            snapshot.locator = locator;
            snapshot.original_filename = filename;
            snapshot.size_bytes = Some(size_bytes);
            candidates.push((attachment_id, size_bytes, snapshot));
        }
    }
    drop(rows);
    drop(statement);
    if candidates.is_empty() {
        return Ok(result);
    }
    let refs: Vec<&Attachment> = candidates.iter().map(|(_, _, snapshot)| snapshot).collect();
    let inspected = crate::attachment_previews::inspect_retained_snapshots(connection, &refs, true);
    for ((attachment_id, size_bytes, _), outcome) in candidates.into_iter().zip(inspected) {
        if outcome.is_ok() {
            let entry = result.entry(attachment_id).or_insert(0);
            *entry = entry.saturating_add(size_bytes);
        }
    }
    Ok(result)
}

pub(crate) fn retained_bytes(connection: &Connection, file: &Attachment) -> Result<u64, Error> {
    let mut seen = BTreeSet::from([file.locator.clone()]);
    let mut bytes = 0_u64;
    // Include overdue bytes until they have actually been reclaimed.
    for revision in history(connection, file)?
        .into_iter()
        .filter(|revision| !revision.entry.current)
    {
        let snapshot = revision.snapshot(file.clone());
        if seen.insert(snapshot.locator.clone())
            && attachments::validate_attachment_bytes(connection, &snapshot).is_ok()
        {
            bytes = bytes.saturating_add(revision.entry.size_bytes);
        }
    }
    Ok(bytes)
}

impl Workspace {
    /// Record expiry and reclaim eligible local bytes for one attachment or the whole Workspace.
    pub fn expire_attachment_revisions(
        &self,
        attachment_id: Option<&str>,
        now: Option<&str>,
    ) -> Result<(), Error> {
        let ids = match attachment_id {
            Some(id) => {
                let versioned: bool = self.connection.query_row(
                    "SELECT EXISTS(SELECT 1 FROM attachment_revisions WHERE attachment_id = ?1 AND id != attachment_id)",
                    [id],
                    |row| row.get(0),
                )?;
                if !versioned {
                    return Ok(());
                }
                vec![id.to_owned()]
            }
            None => versioned_attachments(&self.connection)?,
        };
        if ids.is_empty() {
            return Ok(());
        }
        let now = crate::source::clock(&self.connection, now)?;
        let now = DateTime::parse_from_rfc3339(&now)
            .map_err(|error| {
                Error::Attachment(format!("Invalid revision retention time: {error}"))
            })?
            .to_utc();
        let root = self.attachment_directory()?;
        let _lock = self.attachment_backup_lock()?;
        let snapshots = write_scope::run(&self.connection, |tx| {
            let mut expired = Vec::new();
            for id in &ids {
                let file = attachments::read_attachment(tx, id)?;
                mark_file(tx, &file, now)?;
                expired.extend(collect_expired_snapshots(tx, id)?);
            }
            Ok(expired)
        })?;
        unlink_expired_snapshots(&root, &snapshots);
        Ok(())
    }
}
