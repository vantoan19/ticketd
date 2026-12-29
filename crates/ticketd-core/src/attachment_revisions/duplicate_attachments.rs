use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use rusqlite::Connection;
use serde::Serialize;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{active_file, merge};
use crate::{Attachment, Error, Workspace, attachments};

#[derive(Serialize)]
pub struct DuplicateAttachmentCandidate {
    pub attachment: Attachment,
    pub owner_label: String,
    pub available: bool,
}

#[derive(Serialize)]
pub struct DuplicateAttachmentGroup {
    pub key: String,
    pub snapshot: String,
    pub filename: String,
    pub files: Vec<DuplicateAttachmentCandidate>,
    pub ticket_count: usize,
    pub plan_count: usize,
}

#[derive(Default)]
struct Candidates {
    files: Vec<DuplicateAttachmentCandidate>,
    ids: BTreeSet<String>,
    owner_links: BTreeSet<(String, Option<String>)>,
}

fn duplicate_attachment_groups_unchecked(
    connection: &Connection,
) -> Result<Vec<DuplicateAttachmentGroup>, Error> {
    let mut statement = connection.prepare(&format!(
        "WITH ticket_files AS (
             SELECT ta.attachment_id, t.id AS ticket_id, t.reference, t.plan_id
             FROM ticket_attachments ta JOIN tickets t ON t.id=ta.ticket_id
             WHERE t.trashed=0
         ), owners AS (
             SELECT attachment_id, 0 AS scope, ticket_id AS scope_id,
                    reference AS owner_label, ticket_id
             FROM ticket_files
             UNION ALL
             SELECT tf.attachment_id, 1, p.id, tf.reference, tf.ticket_id
             FROM ticket_files tf JOIN plans p ON p.id=tf.plan_id WHERE p.archived=0
             UNION ALL
             SELECT pa.attachment_id, 1, p.id, p.name, NULL
             FROM plan_attachments pa JOIN plans p ON p.id=pa.plan_id WHERE p.archived=0
         )
         SELECT {}, o.scope, o.scope_id, o.owner_label, o.ticket_id
         FROM owners o JOIN attachments a ON a.id=o.attachment_id
         WHERE a.kind='local_snapshot' AND a.quarantined=0 AND a.purge_state='retained'
           AND NOT EXISTS(SELECT 1 FROM drive_upload_operations u WHERE u.attachment_id=a.id)
           AND NOT EXISTS(SELECT 1 FROM active_attachment_merges m WHERE m.source_id=a.id)
         ORDER BY a.added_at DESC, a.rowid DESC, o.ticket_id IS NULL, o.owner_label, o.ticket_id",
        attachments::ATTACHMENT_COLUMNS,
    ))?;
    let mut rows = statement.query([])?;
    let mut matched = BTreeMap::<_, Candidates>::new();
    while let Some(row) = rows.next()? {
        let attachment = attachments::attachment_row(row)?;
        let scope: u8 = row.get("scope")?;
        let scope_id: String = row.get("scope_id")?;
        let filename = without_version(&attachment.original_filename).to_lowercase();
        let candidates = matched.entry((scope, scope_id, filename)).or_default();
        candidates
            .owner_links
            .insert((attachment.id.clone(), row.get("ticket_id")?));
        if candidates.ids.insert(attachment.id.clone()) {
            candidates.files.push(DuplicateAttachmentCandidate {
                attachment,
                owner_label: row.get("owner_label")?,
                available: false,
            });
        }
    }

    let mut matched: Vec<_> = matched
        .into_iter()
        .filter(|(_, candidates)| candidates.ids.len() >= 2)
        .collect();
    matched.sort_by(|a, b| b.1.ids.len().cmp(&a.1.ids.len()).then(a.0.cmp(&b.0)));
    let mut reviewed_sets = Vec::<BTreeSet<String>>::new();
    let mut sets_by_file = HashMap::<String, Vec<usize>>::new();
    let mut groups = Vec::new();
    for ((scope, scope_id, normalized), candidates) in matched {
        let covered = candidates
            .ids
            .first()
            .and_then(|first| sets_by_file.get(first))
            .is_some_and(|indices| {
                indices
                    .iter()
                    .any(|&idx| candidates.ids.is_subset(&reviewed_sets[idx]))
            });
        if covered {
            continue;
        }
        let Some(newest) = candidates.files.first() else {
            continue;
        };
        let filename = without_version(&newest.attachment.original_filename);
        let key = fingerprint(&(normalized, &candidates.ids))?;
        let locators: BTreeMap<_, _> = candidates
            .files
            .iter()
            .map(|file| (&file.attachment.id, &file.attachment.locator))
            .collect();
        // A direct Plan link has no Ticket ID. Bind the exact owner links as well
        // as the bytes so moving to a different owner in the same Plan needs review.
        let snapshot = fingerprint(&(&key, scope, scope_id, locators, &candidates.owner_links))?;
        groups.push(DuplicateAttachmentGroup {
            key,
            snapshot,
            filename,
            files: candidates.files,
            ticket_count: candidates
                .owner_links
                .iter()
                .filter_map(|(_, ticket)| ticket.as_ref())
                .collect::<BTreeSet<_>>()
                .len(),
            plan_count: usize::from(scope == 1),
        });
        let set_index = reviewed_sets.len();
        for id in &candidates.ids {
            sets_by_file.entry(id.clone()).or_default().push(set_index);
        }
        reviewed_sets.push(candidates.ids);
    }
    Ok(groups)
}

impl Workspace {
    /// Suggestions read direct Ticket and Plan associations without changing files.
    pub fn duplicate_attachment_groups(&self) -> Result<Vec<DuplicateAttachmentGroup>, Error> {
        let mut groups = duplicate_attachment_groups_unchecked(&self.connection)?;
        if groups.is_empty() {
            return Ok(groups);
        }
        let mut unique_files = Vec::<&Attachment>::new();
        let mut seen_ids = HashSet::<&str>::new();
        for group in &groups {
            for candidate in &group.files {
                if seen_ids.insert(candidate.attachment.id.as_str()) {
                    unique_files.push(&candidate.attachment);
                }
            }
        }
        let availability: Vec<bool> = crate::attachment_previews::inspect_retained_snapshots(
            &self.connection,
            &unique_files,
            true,
        )
        .into_iter()
        .map(|result| result.is_ok())
        .collect();
        let available_by_id: HashMap<String, bool> = unique_files
            .into_iter()
            .zip(availability)
            .map(|(attachment, ok)| (attachment.id.clone(), ok))
            .collect();
        for group in &mut groups {
            for candidate in &mut group.files {
                candidate.available = available_by_id
                    .get(&candidate.attachment.id)
                    .copied()
                    .unwrap_or(false);
            }
        }
        groups.sort_by(|a, b| {
            b.files[0]
                .attachment
                .added_at
                .cmp(&a.files[0].attachment.added_at)
                .then(a.filename.cmp(&b.filename))
                .then(a.key.cmp(&b.key))
        });
        Ok(groups)
    }

    /// Confirm one reviewed group. All ordinary merges and their retry receipt commit together.
    pub fn merge_duplicate_attachment_group(
        &mut self,
        snapshot: &str,
        target: &str,
        request: &str,
    ) -> Result<Vec<merge::AttachmentMerge>, Error> {
        let request_id = Uuid::parse_str(request)
            .map_err(|_| {
                Error::Attachment("Use a UUID for the duplicate merge request ID.".into())
            })?
            .to_string();
        let intent =
            serde_json::to_string(&("merge_duplicate_attachment_group", snapshot, target))?;
        merge::write_merges(self, |tx, root, published| {
            if let Some(replay) = crate::write_scope::replay_outcome(tx, &request_id, &intent)? {
                return Ok(replay);
            }
            let group = duplicate_attachment_groups_unchecked(tx)?
                .into_iter()
                .find(|group| group.snapshot == snapshot)
                .ok_or_else(|| {
                    Error::Attachment("These files changed. Review the group again.".into())
                })?;
            let refs: Vec<&Attachment> = group.files.iter().map(|file| &file.attachment).collect();
            let all_available =
                crate::attachment_previews::inspect_retained_snapshots(tx, &refs, true)
                    .into_iter()
                    .all(|result| result.is_ok());
            if !all_available {
                return Err(Error::Attachment(
                    "Every file must be available before merging the group.".into(),
                ));
            }
            if !group.files.iter().any(|file| file.attachment.id == target) {
                return Err(Error::Attachment(
                    "Choose the file to keep from this group.".into(),
                ));
            }
            let target = active_file(tx, target)?;
            let mut merged = Vec::new();
            for candidate in group.files {
                if candidate.attachment.id != target.id {
                    let source = active_file(tx, &candidate.attachment.id)?;
                    merged.push(merge::merge_files(
                        tx,
                        root,
                        source,
                        target.clone(),
                        Uuid::new_v4().to_string(),
                        None,
                        published,
                    )?);
                }
            }
            crate::write_scope::save_outcome(tx, &request_id, &intent, &merged)?;
            Ok(merged)
        })
    }
}

fn fingerprint(values: &impl Serialize) -> Result<String, Error> {
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(values)?)))
}

pub(crate) fn without_version(filename: &str) -> String {
    let (stem, extension) = match filename.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, Some(extension)),
        _ => (filename, None),
    };
    let Some((base, suffix)) = stem
        .strip_suffix(')')
        .and_then(|stem| stem.rsplit_once('('))
    else {
        return filename.into();
    };
    let Some(number) = suffix.strip_prefix(['v', 'V']) else {
        return filename.into();
    };
    let base = base.trim_end();
    if base.is_empty() || number.is_empty() || !number.bytes().all(|digit| digit.is_ascii_digit()) {
        return filename.into();
    }
    extension.map_or_else(|| base.into(), |extension| format!("{base}.{extension}"))
}
