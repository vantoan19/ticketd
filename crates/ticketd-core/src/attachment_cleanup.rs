use std::{
    fs,
    path::{Path, PathBuf},
};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::{
    Attachment, AttachmentKind, AttachmentPurgeState, AttachmentUsage, Error, Workspace,
    attachment_previews::{RetainedLocation, authorization, inspect_retained_snapshots},
    attachments,
};

#[derive(Debug, Serialize)]
pub struct AttachmentCleanupReview {
    pub attachment: Attachment,
    pub eligible: bool,
    pub purge_eligible: bool,
    pub remove_eligible: bool,
    pub reason: String,
    pub usage: AttachmentUsage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteAttachmentRemoval {
    pub id: String,
    pub display_name: String,
    pub open_url: String,
    pub message: String,
}

pub(crate) fn migrate(tx: &Connection) -> Result<(), Error> {
    tx.execute_batch("ALTER TABLE attachments ADD COLUMN quarantined INTEGER NOT NULL DEFAULT 0 CHECK(quarantined IN (0,1) AND (quarantined=0 OR kind='local_snapshot')); ALTER TABLE attachments ADD COLUMN added_at TEXT;")?;
    Ok(())
}

pub(crate) fn migrate_purge(tx: &Connection) -> Result<(), Error> {
    tx.execute_batch("ALTER TABLE attachments ADD COLUMN purge_state TEXT NOT NULL DEFAULT 'retained' CHECK(purge_state IN ('retained','pending','purged') AND (purge_state='retained' OR (kind='local_snapshot' AND quarantined=1)));")?;
    Ok(())
}

pub(crate) fn purge_unavailable(file: &Attachment) -> String {
    match file.purge_state {
        AttachmentPurgeState::Pending => "Permanent purge is pending; local bytes are unavailable. Retry the explicit purge to finish, or deliberately restore an older complete backup to a separate workspace.".into(),
        AttachmentPurgeState::Purged => "Local bytes were permanently purged. Restore an older complete backup to a separate workspace, or choose a replacement for this reference.".into(),
        AttachmentPurgeState::Retained => String::new(),
    }
}

struct ReviewStatus {
    review: AttachmentCleanupReview,
    in_quarantine: bool,
}

fn review(tx: &Connection, id: &str) -> Result<AttachmentCleanupReview, Error> {
    Ok(review_status(tx, id)?.review)
}

fn review_status(tx: &Connection, id: &str) -> Result<ReviewStatus, Error> {
    let attachment = attachments::read_attachment(tx, id)?;
    let usage = crate::attachment_retention::read_usage_for(tx, &attachment)?;
    let validated = (attachment.kind == AttachmentKind::LocalSnapshot
        && attachment.purge_state == AttachmentPurgeState::Retained)
        .then(|| {
            inspect_retained_snapshots(tx, &[&attachment], true)
                .into_iter()
                .next()
                .unwrap_or(Ok(RetainedLocation::Bytes))
                .map_err(|failure| Error::Attachment(failure.message))
        });
    Ok(review_status_with(attachment, usage, validated))
}

fn review_status_with(
    attachment: Attachment,
    usage: AttachmentUsage,
    validated: Option<Result<RetainedLocation, Error>>,
) -> ReviewStatus {
    let in_quarantine =
        attachment.quarantined && matches!(validated, Some(Ok(RetainedLocation::Quarantine)));
    let (eligible, reason) = if attachment.kind != AttachmentKind::LocalSnapshot {
        (
            false,
            "External reference · No local storage to reclaim. Remote files are never deleted."
                .into(),
        )
    } else if attachment.purge_state != AttachmentPurgeState::Retained {
        (false, purge_unavailable(&attachment))
    } else if usage.legacy_drafts_pending {
        (
            false,
            "Protected · Review recoverable drafts in all profiles first.".into(),
        )
    } else if !usage.protections.is_empty() {
        (
            false,
            "Protected by saved references, recoverable drafts, Undo or Trash.".into(),
        )
    } else if let Some(Err(error)) = &validated {
        (false, error.to_string())
    } else if attachment.quarantined && in_quarantine {
        (
            false,
            "Quarantined · Restore to reuse, or explicitly purge permanently.".into(),
        )
    } else if attachment.quarantined {
        (
            true,
            "Quarantine move is incomplete · Run quarantine again to move stored bytes into quarantine."
                .into(),
        )
    } else {
        (
            true,
            "Unused local snapshot · Eligible for reversible quarantine.".into(),
        )
    };
    let purge_eligible = attachment.kind == AttachmentKind::LocalSnapshot
        && (attachment.purge_state == AttachmentPurgeState::Pending
            || (in_quarantine
                && attachment.purge_state == AttachmentPurgeState::Retained
                && usage.eligible
                && validated.as_ref().is_some_and(Result::is_ok)));
    ReviewStatus {
        review: AttachmentCleanupReview {
            remove_eligible: attachment.kind == AttachmentKind::ExternalReference && usage.eligible,
            attachment,
            eligible,
            purge_eligible,
            reason,
            usage,
        },
        in_quarantine,
    }
}

impl Workspace {
    /// Record-only cleanup: no provider or credential capability is involved.
    pub fn remove_remote_attachment(&mut self, id: &str) -> Result<RemoteAttachmentRemoval, Error> {
        crate::write_scope::run(&self.connection, |tx| {
            let current = review(tx, id)?;
            if current.attachment.kind != AttachmentKind::ExternalReference {
                return Err(Error::Attachment("Remove from ticketd is for remote records. Use reversible quarantine for local snapshots.".into()));
            }
            if !current.remove_eligible {
                return Err(Error::Attachment("Protected by saved references, recoverable drafts, Undo, Trash or unreviewed legacy drafts; review usage before removing from ticketd.".into()));
            }
            let metadata: String = tx.query_row(
                "SELECT metadata FROM drive_references WHERE attachment_id=?1",
                [id],
                |row| row.get(0),
            )?;
            let metadata: crate::drive::DriveMetadata = serde_json::from_str(&metadata)?;
            crate::drive::validate_metadata(&metadata.id, &metadata)?;
            let result = RemoteAttachmentRemoval {
            id: id.into(),
            display_name: current.attachment.display_name,
            open_url: metadata.web_url,
            message: "Removed from ticketd. The file remains in Drive, including copies uploaded by ticketd; no provider storage was reclaimed. Choose it again in the Google Drive picker to re-add it.".into(),
        };
            tx.execute("DELETE FROM drive_references WHERE attachment_id=?1", [id])?;
            tx.execute("DELETE FROM attachments WHERE id=?1", [id])?;
            tx.execute("UPDATE drive_upload_operations SET operation=json_set(operation,'$.record_removed',json('true')) WHERE attachment_id=?1", [id])?;
            Ok(result)
        })
    }

    /// The identity itself makes retries idempotent. Never run inside a replay transaction:
    /// intent must commit before irreversible I/O, and completion only after deletion.
    pub fn purge_attachment(&mut self, id: &str) -> Result<Attachment, Error> {
        let _files = self.attachment_backup_lock()?;
        let file = crate::write_scope::run(&self.connection, |tx| {
            let file = attachments::read_attachment(tx, id)?;
            if file.kind != AttachmentKind::LocalSnapshot {
                return Err(Error::Attachment(
                "Only quarantined local snapshots can be purged. Remote files are never deleted."
                    .into(),
            ));
            }
            if file.purge_state == AttachmentPurgeState::Retained {
                // A synced merge cannot interrupt a purge whose intent has already committed.
                crate::attachment_revisions::merge::ensure_unmerged(tx, id)?;
                let usage = crate::attachment_retention::read_usage(tx, id)?;
                if !usage.eligible {
                    return Err(Error::Attachment("Protected by saved references, recoverable drafts, Undo, Trash or unreviewed legacy drafts; review usage before purging.".into()));
                }
                if !file.quarantined {
                    return Err(Error::Attachment(
                        "Move this local snapshot to quarantine before permanent purge.".into(),
                    ));
                }
                let source = attachments::validate_attachment_bytes(tx, &file)?;
                let root = attachments::attachment_directory(tx)?.canonicalize()?;
                if source != root.join(quarantine_locator(&file.locator)) {
                    return Err(Error::Attachment(
                    "Quarantine move is incomplete. Restore this attachment, then quarantine it again before permanent purge."
                        .into(),
                ));
                }
                authorization::revoke(tx, id, true)?;
                tx.execute(
                    "UPDATE attachments SET purge_state='pending' WHERE id=?1",
                    [id],
                )?;
            }
            Ok(file)
        })?;
        if file.purge_state == AttachmentPurgeState::Purged {
            return Ok(file);
        }

        // No writer transaction during filesystem I/O. Committed pending state makes
        // concurrent canonical/draft restoration refuse these bytes without lock inversion.
        self.delete_purged_bytes(&file).map_err(|error| Error::Attachment(format!("Permanent purge is pending, not confirmed: {error}. Retry explicit purge for '{id}' after repairing managed storage; do not restore individual bytes.")))?;
        let purged = crate::write_scope::run(&self.connection, |tx| {
            tx.execute("UPDATE attachments SET purge_state='purged' WHERE id=?1", [id])?;
            attachments::read_attachment(tx, id)
        }).map_err(|error: Error| Error::Attachment(format!("Permanent purge is pending: bytes were removed but completion was not recorded: {error}. Retry explicit purge for '{id}' to confirm completion.")))?;
        Ok(purged)
    }

    fn delete_purged_bytes(&mut self, file: &Attachment) -> Result<(), Error> {
        let root = self.attachment_directory()?;
        let directory = crate::attachment_revisions::managed_directory(file).ok_or_else(|| {
            Error::Attachment(
                "Invalid managed snapshot locator; preserve files and repair metadata.".into(),
            )
        })?;
        for path in [
            root.clone(),
            root.join(directory),
            root.join(directory).join("quarantine"),
        ] {
            crate::attachment_previews::reject_link(&path)
                .map_err(|error| Error::Attachment(error.message))?;
        }
        match fs::symlink_metadata(root.join(&file.locator)) {
            Ok(_) => {
                return Err(Error::Attachment(
                    "Active bytes exist; preserve them and review managed storage before retrying."
                        .into(),
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        remove_payload(&root, file, "quarantine")?;
        let history = crate::attachment_revisions::history(&self.connection, file)?;
        for revision in history
            .into_iter()
            .filter(|revision| !revision.entry.current)
        {
            let snapshot = revision.snapshot(file.clone());
            remove_payload(&root, &snapshot, "bytes")?;
            remove_payload(&root, &snapshot, "quarantine")?;
        }
        Ok(())
    }

    pub fn attachment_cleanup_reviews(
        &self,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<AttachmentCleanupReview>, Error> {
        self.recover_uploads()?;
        let tx = crate::read_scope::begin_snapshot(&self.connection)?;
        let mut statement = tx.prepare_cached(&format!(
            "SELECT {} FROM attachments a ORDER BY a.rowid DESC LIMIT ?1 OFFSET ?2",
            attachments::ATTACHMENT_COLUMNS
        ))?;
        let attachments = statement
            .query_map(
                rusqlite::params![limit.min(1000), offset],
                attachments::attachment_row,
            )?
            .collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        let mut usages = crate::attachment_retention::read_usages_for(&tx, &attachments)?;
        let to_inspect: Vec<(usize, &Attachment)> = attachments
            .iter()
            .enumerate()
            .filter(|(_, attachment)| {
                attachment.kind == AttachmentKind::LocalSnapshot
                    && attachment.purge_state == AttachmentPurgeState::Retained
            })
            .collect();
        let refs: Vec<&Attachment> = to_inspect
            .iter()
            .map(|(_, attachment)| *attachment)
            .collect();
        let inspected = inspect_retained_snapshots(&tx, &refs, true);
        let mut validated: Vec<Option<Result<RetainedLocation, Error>>> =
            (0..attachments.len()).map(|_| None).collect();
        for ((index, _), result) in to_inspect.into_iter().zip(inspected) {
            validated[index] = Some(result.map_err(|failure| Error::Attachment(failure.message)));
        }
        let results = attachments
            .into_iter()
            .zip(validated)
            .map(|(attachment, validated)| {
                let usage = usages.remove(&attachment.id).ok_or_else(|| {
                    Error::Attachment(format!(
                        "missing usage summary for attachment '{}'",
                        attachment.id
                    ))
                })?;
                Ok(review_status_with(attachment, usage, validated).review)
            })
            .collect::<Result<_, Error>>()?;
        tx.commit()?;
        Ok(results)
    }

    pub fn attachment_cleanup_review(&self, id: &str) -> Result<AttachmentCleanupReview, Error> {
        self.recover_uploads()?;
        let tx = crate::read_scope::begin_snapshot(&self.connection)?;
        let result = review(&tx, id)?;
        tx.commit()?;
        Ok(result)
    }

    /// Explicit and idempotent. Previously displayed eligibility is never authority.
    pub fn quarantine_attachment(&mut self, id: &str) -> Result<Attachment, Error> {
        let _files = self.attachment_backup_lock()?;
        self.quarantine_attachment_locked(id)
    }

    pub(crate) fn quarantine_attachment_locked(&mut self, id: &str) -> Result<Attachment, Error> {
        crate::write_scope::run(&self.connection, |tx| {
            crate::attachment_revisions::merge::ensure_unmerged(tx, id)?;
            let ReviewStatus {
                review: current,
                in_quarantine,
            } = review_status(tx, id)?;
            if current.attachment.purge_state == AttachmentPurgeState::Purged {
                return Err(Error::Attachment(purge_unavailable(&current.attachment)));
            }
            if current.attachment.quarantined && in_quarantine {
                return Ok(current.attachment);
            }
            if !current.eligible {
                return Err(Error::Attachment(current.reason));
            }
            move_bytes(tx, &current.attachment, true)?;
            tx.execute("UPDATE attachments SET quarantined=1 WHERE id=?1", [id])?;
            let file = attachments::read_attachment(tx, id)?;
            Ok(file)
        })
    }

    pub fn restore_attachment(&mut self, id: &str) -> Result<Attachment, Error> {
        let _files = self.attachment_backup_lock()?;
        self.restore_attachment_locked(id)
    }

    pub(crate) fn restore_attachment_locked(&mut self, id: &str) -> Result<Attachment, Error> {
        crate::write_scope::run(&self.connection, |tx| {
            let file = attachments::read_attachment(tx, id)?;
            if file.kind != AttachmentKind::LocalSnapshot {
                return Err(Error::Attachment("External references have no local bytes to restore. Remote files remain unchanged.".into()));
            }
            restore_reference(tx, id)?;
            attachments::validate_attachment_bytes(tx, &file)?;
            let file = attachments::read_attachment(tx, id)?;
            Ok(file)
        })
    }
}

pub(crate) fn remove_payload(root: &Path, file: &Attachment, location: &str) -> Result<(), Error> {
    let directory = crate::attachment_revisions::managed_directory(file).ok_or_else(|| {
        Error::Attachment(
            "Invalid managed snapshot locator; preserve files and repair metadata.".into(),
        )
    })?;
    let folder = root.join(directory).join(location);
    let path = folder.join(&file.original_filename);
    match fs::symlink_metadata(&path) {
        Ok(metadata) => {
            for component in [
                root.to_owned(),
                root.join(directory),
                folder.clone(),
                path.clone(),
            ] {
                crate::attachment_previews::reject_link(&component)
                    .map_err(|error| Error::Attachment(error.message))?;
            }
            if !metadata.is_file() || Some(metadata.len()) != file.size_bytes {
                return Err(Error::Attachment("Stored bytes are not the expected regular file; preserve them and review storage.".into()));
            }
            fs::remove_file(path)?;
            crate::backup_archive::sync_directory(&folder)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// Reconciles a replayed `RestoreAttachment` request when the database already
/// committed `quarantined = 0` but the post-commit byte move previously failed.
pub(crate) fn reconcile_replayed_restore(tx: &Connection, id: &str) -> Result<(), Error> {
    match attachments::read_attachment(tx, id) {
        Ok(current)
            if current.purge_state == AttachmentPurgeState::Retained && !current.quarantined =>
        {
            restore_reference(tx, id)
        }
        Ok(_) | Err(Error::NotFound(_)) => Ok(()),
        Err(error) => Err(error),
    }
}

/// The caller already holds the SQLite writer lock. Never acquire the upload lock here.
/// Validates the restore, revokes live HTML/ZIP preview authorizations under the writer
/// lock (ADR 0052), and flips `quarantined = 0` inside the transaction, while deferring
/// the filesystem rename until the outermost write commits so a later rollback never leaves
/// a quarantined attachment's bytes sitting in active storage.
pub(crate) fn restore_reference(tx: &Connection, id: &str) -> Result<(), Error> {
    let file = attachments::read_attachment(tx, id)?;
    if file.purge_state != AttachmentPurgeState::Retained {
        return Err(Error::Attachment(purge_unavailable(&file)));
    }
    if file.kind != AttachmentKind::LocalSnapshot {
        return Ok(());
    }
    let root = attachments::attachment_directory(tx)?;
    let quarantined_bytes = root.join(quarantine_locator(&file.locator)).try_exists()?;
    let needs_restore =
        file.quarantined || (!root.join(&file.locator).try_exists()? && quarantined_bytes);
    if needs_restore {
        prepare_move_bytes(tx, &file, false)?;
        authorization::revoke(tx, &file.id, true)?;
        tx.execute("UPDATE attachments SET quarantined=0 WHERE id=?1", [id])?;
        crate::write_scope::defer_attachment_restore(tx, file)?;
    }
    Ok(())
}

pub(crate) fn execute_deferred_restores(
    connection: &Connection,
    files: Vec<Attachment>,
) -> Result<(), Error> {
    let mut failures = Vec::new();
    for file in files {
        if let Err(error) = move_bytes(connection, &file, false) {
            failures.push(format!("'{}': {error}", file.id));
        }
    }
    if failures.is_empty() {
        return Ok(());
    }
    Err(Error::Attachment(format!(
        "The workspace change was saved, but moving restored attachment bytes out of quarantine failed ({}). Retry restoring the attachment after checking managed storage.",
        failures.join("; ")
    )))
}

pub(crate) fn quarantine_locator(locator: &str) -> String {
    locator.replacen("/bytes/", "/quarantine/", 1)
}

struct PreparedMove {
    source: PathBuf,
    destination: PathBuf,
    parent: PathBuf,
}

fn prepare_move_bytes(
    tx: &Connection,
    file: &Attachment,
    quarantine: bool,
) -> Result<Option<PreparedMove>, Error> {
    if file.kind != AttachmentKind::LocalSnapshot {
        return Err(Error::Attachment(
            "Only local snapshots have reclaimable bytes.".into(),
        ));
    }
    // The checked handle resolver accepts either retained location after a failed DB commit.
    let source = attachments::validate_attachment_bytes(tx, file)?;
    let root = attachments::attachment_directory(tx)?;
    let relative = if quarantine {
        quarantine_locator(&file.locator)
    } else {
        file.locator.clone()
    };
    let destination = root.canonicalize()?.join(relative);
    let parent = destination
        .parent()
        .ok_or_else(|| Error::Attachment("invalid managed destination".into()))?
        .to_path_buf();
    if fs::symlink_metadata(&parent).is_ok() {
        crate::attachment_previews::reject_link(&parent)
            .map_err(|error| Error::Attachment(error.message))?;
    }
    if fs::symlink_metadata(&destination).is_ok() {
        crate::attachment_previews::reject_link(&destination)
            .map_err(|error| Error::Attachment(error.message))?;
    }
    if source == destination {
        return Ok(None);
    }
    if destination.try_exists()? {
        return Err(Error::Attachment("Both retained byte locations exist; preserve both files and review storage before retrying.".into()));
    }
    Ok(Some(PreparedMove {
        source,
        destination,
        parent,
    }))
}

fn move_bytes(tx: &Connection, file: &Attachment, quarantine: bool) -> Result<(), Error> {
    let Some(PreparedMove {
        source,
        destination,
        parent,
    }) = prepare_move_bytes(tx, file, quarantine)?
    else {
        return if quarantine {
            authorization::revoke(tx, &file.id, true)
        } else {
            Ok(())
        };
    };
    fs::create_dir_all(&parent)?;
    // Reject redirections created between planning and creating the directory.
    crate::attachment_previews::reject_link(&parent)
        .map_err(|error| Error::Attachment(error.message))?;
    if quarantine {
        // A later restore can put these exact bytes back at the same path. Revoke
        // under SQLite's writer lock before the move; restores revoke in `restore_reference`.
        authorization::revoke(tx, &file.id, true)?;
    }
    fs::rename(&source, &destination)?;
    crate::backup_archive::sync_directory(&parent)?;
    if let Some(source_parent) = source.parent() {
        crate::backup_archive::sync_directory(source_parent)?;
    }
    Ok(())
}
