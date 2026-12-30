//! The read-only preview of which older Files make up one deliverable.
//!
//! Files are only ever compared within one owner (a ticket, Plan or Document):
//! - The same File's revisions, and Files whose names differ only by a version marker,
//!   are one member's history.
//! - Members that share a name in different formats are one deliverable.
//! - A shared tag, a single saved File and a missing or ambiguous owner are not enough:
//!   those stay uncertain.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
};

use rusqlite::Connection;
use sha2::{Digest, Sha256};

use super::{
    ArtifactType,
    grouping::{
        ArtifactGroupingMember, ArtifactProposal, ArtifactProposalInput, ArtifactProposalOwner,
        ArtifactProposalVersion, ArtifactSuggestionScope, ArtifactSuggestions,
    },
    invalid,
};
use crate::{
    Attachment, Error, Workspace,
    attachment_revisions::{self, Revision as FileRevision},
    attachments, backup_archive,
};

/// Tags that record a judgement. They neither group Files nor imply acceptance.
const STATUS_TAGS: &[&str] = &[
    "accepted", "approved", "done", "draft", "final", "rejected", "review", "reviewed", "wip",
];

/// Names that tools give unrelated files.
const GENERIC_NAMES: &[&str] = &[
    "clipboard",
    "download",
    "file",
    "image",
    "pasted image",
    "screenshot",
    "untitled",
];

struct Revision {
    id: String,
    saved_at: Option<String>,
    current: bool,
}

struct SnapshotData {
    locator: String,
    quarantined: bool,
    retained: bool,
    revisions: Vec<(String, String, String, u64, bool)>,
}

struct FileCandidate {
    id: String,
    filename: String,
    revisions: Vec<Revision>,
    tags: BTreeSet<String>,
    snapshot: Option<SnapshotData>,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct OwnerKey {
    kind: &'static str,
    id: String,
}

struct Owner {
    label: String,
    project_id: Option<String>,
    plan_id: Option<String>,
}

fn split_name(filename: &str) -> (&str, &str) {
    match filename.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, extension),
        _ => (filename, ""),
    }
}

/// The name without version markers such as `-v2`, ` (3)`, ` copy` or `_final`.
fn base_name(filename: &str) -> String {
    let filename = attachment_revisions::without_version(filename);
    let mut stem = split_name(&filename).0.trim();
    loop {
        if let Some((rest, number)) = stem.strip_suffix(')').and_then(|s| s.rsplit_once('('))
            && !number.is_empty()
            && number.bytes().all(|byte| byte.is_ascii_digit())
            && !rest.trim().is_empty()
        {
            stem = rest.trim();
            continue;
        }
        let Some(at) = stem.rfind(['-', '_', ' ']) else {
            break;
        };
        let word = stem[at + 1..].to_ascii_lowercase();
        // "name copy 2": drop the number, then "copy" on the next round.
        if word.bytes().all(|byte| byte.is_ascii_digit())
            && stem[..at].to_ascii_lowercase().ends_with(" copy")
        {
            stem = &stem[..at];
            continue;
        }
        let marker = word.trim_end_matches(|c: char| c.is_ascii_digit());
        let numbered = marker.len() < word.len();
        let is_marker = (marker == "v" && numbered)
            || matches!(
                marker,
                "copy" | "draft" | "final" | "new" | "old" | "revised"
            );
        let rest = stem[..at].trim_end_matches(['-', '_', ' ']);
        if !is_marker || rest.is_empty() {
            break;
        }
        stem = rest;
    }
    stem.to_owned()
}

fn is_generic(base: &str) -> bool {
    let base = base.to_lowercase();
    GENERIC_NAMES.contains(&base.as_str())
        || [
            "screenshot ",
            "screen shot ",
            "screen recording ",
            "img_",
            "pasted ",
        ]
        .iter()
        .any(|prefix| base.starts_with(prefix))
}

fn title(base: &str) -> String {
    let words = base
        .replace(['-', '_'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let mut letters = words.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => "Untitled".into(),
    }
}

/// The type a single File's name suggests.
pub(super) fn type_of(filename: &str) -> ArtifactType {
    preview_rank(filename).1
}

/// Lower ranks open first.
fn preview_rank(filename: &str) -> (u8, ArtifactType) {
    match split_name(filename).1.to_ascii_lowercase().as_str() {
        "ppt" | "pptx" | "key" => (0, ArtifactType::Presentation),
        "pdf" => (1, ArtifactType::File),
        "html" | "htm" => (2, ArtifactType::File),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" => (3, ArtifactType::Image),
        "mp4" | "mov" | "webm" => (4, ArtifactType::Video),
        "mp3" | "wav" | "m4a" => (5, ArtifactType::Audio),
        "xls" | "xlsx" | "csv" | "numbers" => (6, ArtifactType::Spreadsheet),
        "md" | "docx" => (7, ArtifactType::File),
        _ => (8, ArtifactType::File),
    }
}

/// One member's history: Files in the order they were saved.
struct Slot<'a> {
    files: Vec<&'a FileCandidate>,
}

struct Entry<'a> {
    slot: usize,
    file: &'a FileCandidate,
    revision: &'a Revision,
}

fn proposal(
    owner: Option<(&OwnerKey, &Owner)>,
    slots: &[Slot<'_>],
    name: Option<String>,
    reason: String,
) -> Result<ArtifactProposal, Error> {
    let mut entries: Vec<Entry<'_>> = slots
        .iter()
        .enumerate()
        .flat_map(|(slot, s)| {
            s.files.iter().flat_map(move |file| {
                file.revisions.iter().map(move |revision| Entry {
                    slot,
                    file,
                    revision,
                })
            })
        })
        .collect();
    // Stable: ties keep the order Files were added, and a File's current revision last.
    entries.sort_by(|a, b| {
        (&a.revision.saved_at, a.revision.current).cmp(&(&b.revision.saved_at, b.revision.current))
    });
    // A member keeps one name through its history: the newest File's.
    let mut names = Vec::with_capacity(slots.len());
    let mut taken = BTreeSet::new();
    for slot in 0..slots.len() {
        let newest = entries
            .iter()
            .rev()
            .find(|entry| entry.slot == slot)
            .map_or("file", |entry| entry.file.filename.as_str());
        let (stem, extension) = split_name(newest);
        let mut name = newest.to_owned();
        let mut number = 1;
        while !taken.insert(name.to_lowercase()) {
            number += 1;
            name = if extension.is_empty() {
                format!("{stem} ({number})")
            } else {
                format!("{stem} ({number}).{extension}")
            };
        }
        names.push(name);
    }
    let primary = names
        .iter()
        .min_by_key(|name| (preview_rank(name).0, name.to_lowercase()))
        .cloned()
        .unwrap_or_default();
    let mut latest: Vec<Option<ArtifactGroupingMember>> = vec![None; slots.len()];
    let mut versions = Vec::with_capacity(entries.len());
    for entry in &entries {
        latest[entry.slot] = Some(ArtifactGroupingMember {
            name: names[entry.slot].clone(),
            role: "file".into(),
            file_id: entry.file.id.clone(),
            revision_id: entry.revision.id.clone(),
        });
        versions.push(ArtifactProposalVersion {
            saved_at: entry.revision.saved_at.clone(),
            members: latest.iter().flatten().cloned().collect(),
        });
    }
    let files: BTreeSet<&str> = entries.iter().map(|entry| entry.file.id.as_str()).collect();
    let inputs = files
        .iter()
        .map(|id| ArtifactProposalInput {
            file_id: (*id).to_owned(),
            snapshot: String::new(),
        })
        .collect();
    let key = serde_json::to_vec(&(owner.map(|(key, _)| (key.kind, &key.id)), &files))?;
    let mut id = format!("{:x}", Sha256::digest(key));
    id.truncate(16);
    Ok(ArtifactProposal {
        id,
        title: name.unwrap_or_else(|| title(&base_name(&primary))),
        artifact_type: preview_rank(&primary).1,
        primary,
        reason,
        owner: owner.map(|(key, owner)| ArtifactProposalOwner {
            kind: key.kind.into(),
            id: key.id.clone(),
            label: owner.label.clone(),
        }),
        inputs,
        versions,
    })
}

/// Managed Files that are intact and in no Artifact, oldest first.
/// `read_contents` compares the bytes of look-alike revisions. Without it they are taken
/// for copies, so that counting never reads a File.
fn candidates(
    tx: &Connection,
    scoped_ids: Option<&str>,
    read_contents: bool,
    need_uncertain: bool,
    need_snapshots: bool,
) -> Result<Vec<FileCandidate>, Error> {
    let mut files = match scoped_ids {
        Some(ids_json) => tx
            .prepare_cached(&format!(
                "SELECT {} FROM json_each(?1) scope
                 JOIN attachments a ON a.id = scope.value
                 WHERE a.kind='local_snapshot' AND a.quarantined=0 AND a.purge_state='retained'
                   AND NOT EXISTS(SELECT 1 FROM active_attachment_merges m WHERE m.source_id=a.id)
                   AND NOT EXISTS(SELECT 1 FROM artifact_members h WHERE h.attachment_id=a.id)
                   AND NOT EXISTS(SELECT 1 FROM artifact_attempt_files t WHERE t.attachment_id=a.id)
                 ORDER BY a.added_at, a.rowid",
                attachments::ATTACHMENT_COLUMNS,
            ))?
            .query_map([ids_json], attachments::attachment_row)?
            .collect::<Result<Vec<_>, _>>()?,
        None => tx
            .prepare_cached(&format!(
                "SELECT {} FROM attachments a
                 WHERE a.kind='local_snapshot' AND a.quarantined=0 AND a.purge_state='retained'
                   AND NOT EXISTS(SELECT 1 FROM active_attachment_merges m WHERE m.source_id=a.id)
                   AND NOT EXISTS(SELECT 1 FROM artifact_members h WHERE h.attachment_id=a.id)
                   AND NOT EXISTS(SELECT 1 FROM artifact_attempt_files t WHERE t.attachment_id=a.id)
                 ORDER BY a.added_at, a.rowid",
                attachments::ATTACHMENT_COLUMNS,
            ))?
            .query_map([], attachments::attachment_row)?
            .collect::<Result<Vec<_>, _>>()?,
    };
    files.retain(|file| !file.uploaded_copy);
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let mut tags_by_file = HashMap::<String, BTreeSet<String>>::new();
    if need_uncertain {
        match scoped_ids {
            Some(ids_json) => {
                let mut statement = tx.prepare_cached(
                    "SELECT t.attachment_id, t.tag_name
                     FROM json_each(?1) scope
                     JOIN attachment_tags t ON t.attachment_id = scope.value",
                )?;
                let mut rows = statement.query([ids_json])?;
                while let Some(row) = rows.next()? {
                    tags_by_file
                        .entry(row.get(0)?)
                        .or_default()
                        .insert(row.get(1)?);
                }
            }
            None => {
                let mut statement = tx.prepare_cached(
                    "SELECT attachment_id, tag_name FROM attachment_tags
                     WHERE attachment_id IN (SELECT id FROM attachments WHERE kind='local_snapshot' AND quarantined=0 AND purge_state='retained')",
                )?;
                let mut rows = statement.query([])?;
                while let Some(row) = rows.next()? {
                    tags_by_file
                        .entry(row.get(0)?)
                        .or_default()
                        .insert(row.get(1)?);
                }
            }
        }
    }
    let mut revisions_by_file = HashMap::<String, Vec<FileRevision>>::new();
    match scoped_ids {
        Some(ids_json) => {
            let mut statement = tx.prepare_cached(
                "SELECT r.attachment_id, r.id, r.payload_id, r.filename, r.size_bytes,
                        r.first_saved_at, r.saved_at, r.author, r.label, r.replaced_at, r.expired_at
                 FROM json_each(?1) scope
                 JOIN attachment_revisions r ON r.attachment_id = scope.value
                 ORDER BY r.attachment_id, r.saved_at DESC, r.id DESC",
            )?;
            let mut rows = statement.query([ids_json])?;
            while let Some(row) = rows.next()? {
                push_file_revision(&mut revisions_by_file, row)?;
            }
        }
        None => {
            let mut statement = tx.prepare_cached(
                "SELECT r.attachment_id, r.id, r.payload_id, r.filename, r.size_bytes,
                        r.first_saved_at, r.saved_at, r.author, r.label, r.replaced_at, r.expired_at
                 FROM attachment_revisions r
                 ORDER BY r.attachment_id, r.saved_at DESC, r.id DESC",
            )?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                push_file_revision(&mut revisions_by_file, row)?;
            }
        }
    }
    let canonical_root = read_contents
        .then(|| crate::attachment_previews::canonical_attachment_root(tx).ok())
        .flatten();
    let mut prepared: Vec<(Attachment, Vec<FileRevision>, Option<SnapshotData>)> =
        Vec::with_capacity(files.len());
    for file in files {
        let mut history = revisions_by_file.remove(&file.id).unwrap_or_default();
        let snapshot = need_snapshots.then(|| {
            let mut revisions: Vec<(String, String, String, u64, bool)> = if history.is_empty() {
                let current = format!(
                    "{}/bytes/{}",
                    attachment_revisions::payload_directory(&file.id, &file.id),
                    file.original_filename
                ) == file.locator;
                vec![(
                    file.id.clone(),
                    file.id.clone(),
                    file.original_filename.clone(),
                    file.size_bytes.unwrap_or_default(),
                    current,
                )]
            } else {
                history
                    .iter()
                    .map(|revision| {
                        let current = revision.locator(&file.id) == file.locator;
                        (
                            revision.entry.id.clone(),
                            revision.payload_id.clone(),
                            revision.entry.filename.clone(),
                            revision.entry.size_bytes,
                            current,
                        )
                    })
                    .collect()
            };
            revisions.sort();
            SnapshotData {
                locator: file.locator.clone(),
                quarantined: file.quarantined,
                retained: file.purge_state == crate::AttachmentPurgeState::Retained,
                revisions,
            }
        });
        if history.is_empty() {
            history.push(FileRevision {
                payload_id: file.id.clone(),
                entry: crate::AttachmentRevision {
                    id: file.id.clone(),
                    filename: file.original_filename.clone(),
                    size_bytes: file.size_bytes.unwrap_or_default(),
                    first_saved_at: file.added_at.clone(),
                    saved_at: file.added_at.clone(),
                    replaced_at: None,
                    expired_at: None,
                    author: None,
                    label: None,
                    current: true,
                    merged_source: None,
                    pinned: false,
                },
            });
        }
        // Candidates exclude artifact_members and artifact_attempt_files, so pinned is always false.
        for revision in &mut history {
            attachment_revisions::mark_current(revision, &file);
        }
        history.sort_by_key(|revision| !revision.entry.current);
        history.retain(|revision| revision.ensure_available().is_ok());
        prepared.push((file, history, snapshot));
    }

    let mut digests_by_file: Vec<Vec<Option<String>>> = Vec::new();
    if read_contents && let Some(root) = canonical_root.as_deref() {
        let mut jobs: Vec<(usize, usize, Attachment)> = Vec::new();
        for (file_idx, (file, history, _)) in prepared.iter().enumerate() {
            if history.len() <= 1 {
                continue;
            }
            let mut counts: HashMap<(u64, &str), usize> = HashMap::with_capacity(history.len());
            for rev in history {
                *counts
                    .entry((rev.entry.size_bytes, rev.entry.filename.as_str()))
                    .or_insert(0) += 1;
            }
            for (rev_idx, rev) in history.iter().enumerate() {
                if counts
                    .get(&(rev.entry.size_bytes, rev.entry.filename.as_str()))
                    .is_some_and(|&count| count > 1)
                {
                    jobs.push((file_idx, rev_idx, rev.snapshot(file.clone())));
                }
            }
        }
        if !jobs.is_empty() {
            let mut job_digests: Vec<Option<String>> = vec![None; jobs.len()];
            if jobs.len() < 2 {
                for ((_, _, snapshot), out) in jobs.iter().zip(job_digests.iter_mut()) {
                    *out = hash_snapshot(root, snapshot);
                }
            } else {
                let workers = crate::attachment_previews::io_worker_count(jobs.len());
                let chunk_size = jobs.len().div_ceil(workers);
                std::thread::scope(|scope| {
                    for (job_chunk, out_chunk) in jobs
                        .chunks(chunk_size)
                        .zip(job_digests.chunks_mut(chunk_size))
                    {
                        scope.spawn(move || {
                            for ((_, _, snapshot), out) in
                                job_chunk.iter().zip(out_chunk.iter_mut())
                            {
                                *out = hash_snapshot(root, snapshot);
                            }
                        });
                    }
                });
            }
            digests_by_file.resize_with(prepared.len(), Vec::new);
            for ((file_idx, rev_idx, _), digest) in jobs.into_iter().zip(job_digests) {
                let slot = &mut digests_by_file[file_idx];
                if slot.is_empty() {
                    slot.resize(prepared[file_idx].1.len(), None);
                }
                slot[rev_idx] = digest;
            }
        }
    }

    let mut found = Vec::with_capacity(prepared.len());
    for (file_idx, (file, mut history, snapshot)) in prepared.into_iter().enumerate() {
        if history.len() > 1 {
            let file_digests = digests_by_file.get(file_idx).map_or(&[][..], Vec::as_slice);
            drop_copies(&mut history, read_contents, file_digests);
        }
        history.sort_by(|a, b| {
            (&a.entry.saved_at, a.entry.current).cmp(&(&b.entry.saved_at, b.entry.current))
        });
        if history.is_empty() {
            continue;
        }
        found.push(FileCandidate {
            tags: tags_by_file.remove(&file.id).unwrap_or_default(),
            revisions: history
                .into_iter()
                .map(|revision| Revision {
                    saved_at: revision.entry.saved_at.or_else(|| file.added_at.clone()),
                    current: revision.entry.current,
                    id: revision.entry.id,
                })
                .collect(),
            filename: file.original_filename,
            id: file.id,
            snapshot,
        });
    }
    Ok(found)
}

fn hash_snapshot(root: &Path, snapshot: &Attachment) -> Option<String> {
    let (_, mut bytes) =
        crate::attachment_previews::open_retained_snapshot_under(root, snapshot).ok()?;
    backup_archive::digest(&mut bytes).ok()
}

fn push_file_revision(
    revisions_by_file: &mut HashMap<String, Vec<FileRevision>>,
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<()> {
    let attachment_id: String = row.get(0)?;
    revisions_by_file
        .entry(attachment_id)
        .or_default()
        .push(FileRevision {
            payload_id: row.get(2)?,
            entry: crate::AttachmentRevision {
                id: row.get(1)?,
                filename: row.get(3)?,
                size_bytes: row.get(4)?,
                first_saved_at: row.get(5)?,
                saved_at: row.get(6)?,
                author: row.get(7)?,
                label: row.get(8)?,
                replaced_at: row.get(9)?,
                expired_at: row.get(10)?,
                current: false,
                merged_source: None,
                pinned: false,
            },
        });
    Ok(())
}

/// Keeping a version copies its bytes into a second revision. That is not another step of
/// the File's history, so only the current or first of identical revisions stays.
fn drop_copies(
    history: &mut Vec<FileRevision>,
    read_contents: bool,
    file_digests: &[Option<String>],
) {
    let alike = |a: &FileRevision, b: &FileRevision| {
        a.entry.size_bytes == b.entry.size_bytes && a.entry.filename == b.entry.filename
    };
    let mut keep = vec![true; history.len()];
    for index in 1..history.len() {
        let copy = if !read_contents {
            let revision = &history[index];
            (0..index).any(|earlier| keep[earlier] && alike(&history[earlier], revision))
        } else {
            let mut matched = false;
            for earlier in 0..index {
                if !keep[earlier] || !alike(&history[earlier], &history[index]) {
                    continue;
                }
                let Some(earlier_digest) = file_digests.get(earlier).and_then(Option::as_deref)
                else {
                    continue;
                };
                if file_digests.get(index).and_then(Option::as_deref) == Some(earlier_digest) {
                    matched = true;
                    break;
                }
            }
            matched
        };
        if copy {
            keep[index] = false;
        }
    }
    let mut iter = keep.into_iter();
    history.retain(|_| iter.next().unwrap_or(true));
}

#[derive(Default)]
struct SnapshotLinks {
    tickets: Vec<String>,
    plans: Vec<String>,
    home: Option<String>,
    best_ticket_order: Option<i64>,
}

/// Every owner of each File, what is known about each owner, and (when `need_metadata` is set)
/// the direct + home links needed to compute each File's exact snapshot hash.
struct Ownership {
    by_file: HashMap<String, Vec<OwnerKey>>,
    known: BTreeMap<OwnerKey, Owner>,
    snapshot_links: HashMap<String, SnapshotLinks>,
}

/// Each File's owners: its direct ticket and Plan links, or without one, its File home.
fn owners(
    tx: &Connection,
    files: &[FileCandidate],
    need_metadata: bool,
) -> Result<Ownership, Error> {
    if files.is_empty() {
        return Ok(Ownership {
            by_file: HashMap::new(),
            known: BTreeMap::new(),
            snapshot_links: HashMap::new(),
        });
    }
    let ids = serde_json::to_string(&files.iter().map(|f| &f.id).collect::<Vec<_>>())?;
    let home_keys = crate::attachment_home::home_key_ctes();
    let mut by_file = HashMap::<String, Vec<OwnerKey>>::new();
    let mut known = BTreeMap::new();
    let mut snapshot_links = HashMap::<String, SnapshotLinks>::new();
    if need_metadata {
        let heading = crate::documents::HEADING;
        let sql = format!(
            "WITH all_ids(id) AS MATERIALIZED (SELECT value FROM json_each(?1)),
             direct(attachment_id, kind, owner_id, link_order) AS MATERIALIZED (
                 SELECT a.attachment_id, 'ticket', t.id, a.rowid FROM all_ids f
                 CROSS JOIN ticket_attachments a ON a.attachment_id = f.id
                 CROSS JOIN tickets t ON t.id = a.ticket_id AND t.trashed = 0
                 UNION ALL
                 SELECT a.attachment_id, 'plan', a.plan_id, 0 FROM all_ids f
                 CROSS JOIN plan_attachments a ON a.attachment_id = f.id
             ),
             direct_ids(attachment_id) AS MATERIALIZED (SELECT DISTINCT attachment_id FROM direct),
             direct_ticket_ids(attachment_id) AS MATERIALIZED (
                 SELECT DISTINCT attachment_id FROM direct WHERE kind = 'ticket'
             ),
             attachment_ids(id) AS MATERIALIZED (
                 SELECT id FROM all_ids WHERE id NOT IN (SELECT attachment_id FROM direct_ticket_ids)
             ),
             {home_keys}
             SELECT 0 AS row_kind, d.attachment_id, d.kind, d.owner_id,
                    CASE d.kind WHEN 'ticket' THEN t.reference || ' ' || t.title ELSE p.name END,
                    t.project_id,
                    CASE d.kind WHEN 'ticket' THEN t.plan_id ELSE d.owner_id END,
                    d.link_order
             FROM direct d
             LEFT JOIN tickets t ON d.kind = 'ticket' AND t.id = d.owner_id
             LEFT JOIN plans p ON d.kind = 'plan' AND p.id = d.owner_id
             UNION ALL
             SELECT CASE WHEN h.attachment_id IN (SELECT attachment_id FROM direct_ids) THEN 1 ELSE 0 END,
                    h.attachment_id, iif(h.ticket_id IS NULL, 'document', 'ticket'),
                    coalesce(h.ticket_id, h.document_id),
                    CASE WHEN h.attachment_id IN (SELECT attachment_id FROM direct_ids) THEN NULL
                         WHEN h.ticket_id IS NOT NULL THEN t.reference || ' ' || t.title
                         ELSE {heading} END,
                    CASE WHEN h.attachment_id IN (SELECT attachment_id FROM direct_ids) THEN NULL
                         ELSE t.project_id END,
                    CASE WHEN h.attachment_id IN (SELECT attachment_id FROM direct_ids) THEN NULL
                         WHEN h.ticket_id IS NOT NULL THEN t.plan_id ELSE (
                             SELECT id FROM (
                                 SELECT dp.id, dp.archived, coalesce(dp.spec_document_id = d.id, 0) AS spec, dp.name
                                 FROM plan_documents pd JOIN plans dp ON dp.id = pd.plan_id
                                 WHERE pd.document_id = d.id
                             )
                             ORDER BY archived, spec DESC, name, id LIMIT 1
                         ) END,
                    NULL
             FROM attachment_home_keys h
             LEFT JOIN tickets t ON t.id = h.ticket_id
             LEFT JOIN documents d ON d.id = h.document_id"
        );
        let mut statement = tx.prepare_cached(&sql)?;
        let mut rows = statement.query([ids])?;
        while let Some(row) = rows.next()? {
            let row_kind: i64 = row.get(0)?;
            let attachment_id: String = row.get(1)?;
            let kind: String = row.get(2)?;
            let owner_id: String = row.get(3)?;
            let link_order: Option<i64> = row.get(7)?;
            let links = snapshot_links.entry(attachment_id.clone()).or_default();
            if let Some(order) = link_order {
                if kind == "ticket" {
                    links.tickets.push(owner_id.clone());
                    if links.best_ticket_order.is_none_or(|best| order < best) {
                        links.best_ticket_order = Some(order);
                        links.home = Some(owner_id.clone());
                    }
                } else if kind == "plan" {
                    links.plans.push(owner_id.clone());
                }
            } else {
                links.home = Some(owner_id.clone());
            }
            if row_kind == 0 {
                let key = OwnerKey {
                    kind: match kind.as_str() {
                        "ticket" => "ticket",
                        "plan" => "plan",
                        _ => "document",
                    },
                    id: owner_id,
                };
                by_file.entry(attachment_id).or_default().push(key.clone());
                known.insert(
                    key,
                    Owner {
                        label: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                        project_id: row.get(5)?,
                        plan_id: row.get(6)?,
                    },
                );
            }
        }
        for links in snapshot_links.values_mut() {
            links.tickets.sort();
            links.plans.sort();
        }
    } else {
        let sql = format!(
            "WITH all_ids(id) AS MATERIALIZED (SELECT value FROM json_each(?1)),
             direct(attachment_id, kind, owner_id) AS MATERIALIZED (
                 SELECT a.attachment_id, 'ticket', t.id FROM all_ids f
                 CROSS JOIN ticket_attachments a ON a.attachment_id = f.id
                 CROSS JOIN tickets t ON t.id = a.ticket_id AND t.trashed = 0
                 UNION ALL
                 SELECT a.attachment_id, 'plan', a.plan_id FROM all_ids f
                 CROSS JOIN plan_attachments a ON a.attachment_id = f.id
             ),
             direct_ids(attachment_id) AS MATERIALIZED (SELECT DISTINCT attachment_id FROM direct),
             attachment_ids(id) AS MATERIALIZED (
                 SELECT id FROM all_ids WHERE id NOT IN (SELECT attachment_id FROM direct_ids)
             ),
             {home_keys}
             SELECT attachment_id, kind, owner_id FROM direct
             UNION ALL
             SELECT attachment_id, iif(ticket_id IS NULL, 'document', 'ticket'),
                    coalesce(ticket_id, document_id)
             FROM attachment_home_keys"
        );
        let mut statement = tx.prepare_cached(&sql)?;
        let mut rows = statement.query([ids])?;
        while let Some(row) = rows.next()? {
            let kind: String = row.get(1)?;
            let key = OwnerKey {
                kind: match kind.as_str() {
                    "ticket" => "ticket",
                    "plan" => "plan",
                    _ => "document",
                },
                id: row.get(2)?,
            };
            by_file.entry(row.get(0)?).or_default().push(key.clone());
            known.insert(
                key,
                Owner {
                    label: String::new(),
                    project_id: None,
                    plan_id: None,
                },
            );
        }
    }
    Ok(Ownership {
        by_file,
        known,
        snapshot_links,
    })
}

fn build_snapshot(
    id: &str,
    data: &SnapshotData,
    links: Option<&SnapshotLinks>,
) -> Result<String, Error> {
    let empty: &[String] = &[];
    let (tickets, plans, home) = match links {
        Some(links) => (
            links.tickets.as_slice(),
            links.plans.as_slice(),
            links.home.as_deref(),
        ),
        None => (empty, empty, None),
    };
    let home_vec: Vec<&str> = home.into_iter().collect();
    let bytes = serde_json::to_vec(&(
        id,
        &data.locator,
        data.quarantined,
        data.retained,
        &data.revisions,
        (tickets, plans, &home_vec),
    ))?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

/// Keeps the owners the caller asked about. `None` keeps every File, owned or not.
type Keep = dyn Fn(&OwnerKey, &Owner) -> bool;
type Filter = Option<Box<Keep>>;

enum ResolvedScope {
    Workspace,
    Ticket(String),
    Plan(String),
    Project(String),
}

impl ResolvedScope {
    fn filter(&self) -> Filter {
        match self {
            Self::Workspace => None,
            Self::Ticket(id) => {
                let id = id.clone();
                Some(Box::new(move |key, _| key.kind == "ticket" && key.id == id))
            }
            Self::Plan(plan) => {
                let plan = plan.clone();
                Some(Box::new(move |_, owner| {
                    owner.plan_id.as_deref() == Some(plan.as_str())
                }))
            }
            Self::Project(project) => {
                let project = project.clone();
                Some(Box::new(move |_, owner| {
                    owner.project_id.as_deref() == Some(project.as_str())
                }))
            }
        }
    }

    /// Superset of candidate `attachment_id`s that could have an owner matching this scope.
    /// `owners()` still runs in full on the superset so multi-owner uncertainty is preserved.
    fn candidate_ids(&self, tx: &Connection) -> Result<Option<Vec<String>>, Error> {
        let (sql, id) = match self {
            Self::Workspace => return Ok(None),
            Self::Ticket(id) => (
                "SELECT attachment_id FROM ticket_attachments WHERE ticket_id = ?1
                 UNION
                 SELECT attachment_id FROM embedded_attachments
                 WHERE source_id = ?1 AND attachment_id IS NOT NULL
                 UNION
                 SELECT e.attachment_id FROM activities n
                 JOIN embedded_attachments e ON e.source_id = n.id
                 WHERE n.ticket_id = ?1 AND e.attachment_id IS NOT NULL
                 UNION
                 SELECT e.attachment_id FROM activities n
                 JOIN documents d ON d.id = n.supporting_document_id AND d.trashed = 0
                 JOIN embedded_attachments e ON e.source_id = d.id
                 WHERE n.ticket_id = ?1 AND e.attachment_id IS NOT NULL",
                id.as_str(),
            ),
            Self::Plan(id) => (
                "SELECT attachment_id FROM plan_attachments WHERE plan_id = ?1
                 UNION
                 SELECT ta.attachment_id FROM tickets t
                 JOIN ticket_attachments ta ON ta.ticket_id = t.id
                 WHERE t.plan_id = ?1 AND t.trashed = 0
                 UNION
                 SELECT e.attachment_id FROM tickets t
                 JOIN embedded_attachments e ON e.source_id = t.id
                 WHERE t.plan_id = ?1 AND t.trashed = 0 AND e.attachment_id IS NOT NULL
                 UNION
                 SELECT e.attachment_id FROM tickets t
                 JOIN activities n ON n.ticket_id = t.id
                 JOIN embedded_attachments e ON e.source_id = n.id
                 WHERE t.plan_id = ?1 AND t.trashed = 0 AND e.attachment_id IS NOT NULL
                 UNION
                 SELECT e.attachment_id FROM tickets t
                 JOIN activities n ON n.ticket_id = t.id
                 JOIN documents d ON d.id = n.supporting_document_id AND d.trashed = 0
                 JOIN embedded_attachments e ON e.source_id = d.id
                 WHERE t.plan_id = ?1 AND t.trashed = 0 AND e.attachment_id IS NOT NULL
                 UNION
                 SELECT e.attachment_id FROM plan_documents pd
                 JOIN documents d ON d.id = pd.document_id AND d.trashed = 0
                 JOIN embedded_attachments e ON e.source_id = d.id
                 WHERE pd.plan_id = ?1 AND e.attachment_id IS NOT NULL",
                id.as_str(),
            ),
            Self::Project(id) => (
                "SELECT ta.attachment_id FROM tickets t
                 JOIN ticket_attachments ta ON ta.ticket_id = t.id
                 WHERE t.project_id = ?1 AND t.trashed = 0
                 UNION
                 SELECT e.attachment_id FROM tickets t
                 JOIN embedded_attachments e ON e.source_id = t.id
                 WHERE t.project_id = ?1 AND t.trashed = 0 AND e.attachment_id IS NOT NULL
                 UNION
                 SELECT e.attachment_id FROM tickets t
                 JOIN activities n ON n.ticket_id = t.id
                 JOIN embedded_attachments e ON e.source_id = n.id
                 WHERE t.project_id = ?1 AND t.trashed = 0 AND e.attachment_id IS NOT NULL
                 UNION
                 SELECT e.attachment_id FROM tickets t
                 JOIN activities n ON n.ticket_id = t.id
                 JOIN documents d ON d.id = n.supporting_document_id AND d.trashed = 0
                 JOIN embedded_attachments e ON e.source_id = d.id
                 WHERE t.project_id = ?1 AND t.trashed = 0 AND e.attachment_id IS NOT NULL",
                id.as_str(),
            ),
        };
        let mut statement = tx.prepare_cached(sql)?;
        let ids = statement
            .query_map([id], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Some(ids))
    }
}

impl Workspace {
    fn resolve_scope(&self, scope: &ArtifactSuggestionScope) -> Result<ResolvedScope, Error> {
        Ok(match scope {
            ArtifactSuggestionScope::Workspace => ResolvedScope::Workspace,
            ArtifactSuggestionScope::Ticket(reference) => {
                let id = crate::relationships::id(&self.connection, reference)?;
                ResolvedScope::Ticket(id)
            }
            ArtifactSuggestionScope::Plan(plan) => {
                let exists: bool = self.connection.query_row(
                    "SELECT EXISTS(SELECT 1 FROM plans WHERE id=?1)",
                    [plan],
                    |row| row.get(0),
                )?;
                if !exists {
                    return Err(invalid(format!("Plan '{plan}' was not found")));
                }
                ResolvedScope::Plan(plan.clone())
            }
            ArtifactSuggestionScope::Project(project) => {
                let exists: bool = self.connection.query_row(
                    "SELECT EXISTS(SELECT 1 FROM projects WHERE id=?1)",
                    [project],
                    |row| row.get(0),
                )?;
                if !exists {
                    return Err(invalid(format!("Project '{project}' was not found")));
                }
                ResolvedScope::Project(project.clone())
            }
        })
    }

    /// Propose deliverables from Files that are in no Artifact. Writes nothing.
    pub fn suggest_artifact_groups(
        &self,
        scope: &ArtifactSuggestionScope,
    ) -> Result<ArtifactSuggestions, Error> {
        let resolved = self.resolve_scope(scope)?;
        let filter = resolved.filter();
        crate::read_scope::run(&self.connection, |tx| {
            let scoped_ids = resolved.candidate_ids(tx)?;
            if scoped_ids.as_ref().is_some_and(Vec::is_empty) {
                return Ok(ArtifactSuggestions {
                    proposals: Vec::new(),
                    uncertain: Vec::new(),
                });
            }
            let ids_json = scoped_ids.as_ref().map(serde_json::to_string).transpose()?;
            let mut suggestions = ArtifactSuggestions {
                proposals: Vec::new(),
                uncertain: Vec::new(),
            };
            let snapshots = walk(
                tx,
                ids_json.as_deref(),
                filter.as_deref(),
                true,
                true,
                true,
                &mut |group| {
                    let found =
                        proposal(group.owner, group.slots, group.name, group.reason.into())?;
                    if group.certain {
                        suggestions.proposals.push(found);
                    } else {
                        suggestions.uncertain.push(found);
                    }
                    Ok(())
                },
            )?;
            for proposal in suggestions
                .proposals
                .iter_mut()
                .chain(&mut suggestions.uncertain)
            {
                for input in &mut proposal.inputs {
                    input.snapshot = snapshots
                        .get(&input.file_id)
                        .cloned()
                        .ok_or_else(|| Error::NotFound(input.file_id.clone()))?;
                }
            }
            Ok(suggestions)
        })
    }
}

/// How many Files the proposals of the whole Workspace would group. Reads no contents.
pub(super) fn proposed_files(tx: &Connection) -> Result<usize, Error> {
    let mut files = BTreeSet::new();
    walk(tx, None, None, false, false, false, &mut |group| {
        if group.certain {
            files.extend(
                group
                    .slots
                    .iter()
                    .flat_map(|slot| &slot.files)
                    .map(|file| file.id.clone()),
            );
        }
        Ok(())
    })?;
    Ok(files.len())
}

/// Files that belong together, before they are written as a proposal.
struct Group<'a, 'b> {
    owner: Option<(&'b OwnerKey, &'b Owner)>,
    slots: &'b [Slot<'a>],
    name: Option<String>,
    reason: &'b str,
    /// Proposed for grouping; otherwise the Files stay out unless a person adds them.
    certain: bool,
}

type Sink<'s> = dyn FnMut(Group<'_, '_>) -> Result<(), Error> + 's;

fn uncertain(
    sink: &mut Sink<'_>,
    owner: Option<(&OwnerKey, &Owner)>,
    slots: &[Slot<'_>],
    name: Option<String>,
    reason: &str,
) -> Result<(), Error> {
    sink(Group {
        owner,
        slots,
        name,
        reason,
        certain: false,
    })
}

/// Sort every File that is in no Artifact into groups.
fn walk(
    tx: &Connection,
    scoped_ids: Option<&str>,
    filter: Option<&Keep>,
    read_contents: bool,
    need_metadata: bool,
    need_uncertain: bool,
    sink: &mut Sink<'_>,
) -> Result<HashMap<String, String>, Error> {
    let files = candidates(tx, scoped_ids, read_contents, need_uncertain, need_metadata)?;
    let Ownership {
        by_file,
        known,
        snapshot_links,
    } = owners(tx, &files, need_metadata)?;
    let alone = |file| [Slot { files: vec![file] }];
    let mut certain = Vec::new();
    let mut owned = BTreeMap::<&OwnerKey, Vec<&FileCandidate>>::new();
    let mut snapshots = HashMap::new();
    for file in &files {
        let owners = by_file.get(&file.id).map_or(&[][..], Vec::as_slice);
        if filter.is_some_and(|keep| {
            !owners
                .iter()
                .any(|key| known.get(key).is_some_and(|owner| keep(key, owner)))
        }) {
            continue;
        }
        if need_metadata && let Some(data) = file.snapshot.as_ref() {
            snapshots.insert(
                file.id.clone(),
                build_snapshot(&file.id, data, snapshot_links.get(&file.id))?,
            );
        }
        match owners {
            [owner] => owned.entry(owner).or_default().push(file),
            [] if need_uncertain => uncertain(
                sink,
                None,
                &alone(file),
                None,
                "no ticket, Plan or Document gives it context",
            )?,
            _ if need_uncertain => uncertain(
                sink,
                None,
                &alone(file),
                None,
                "linked to more than one ticket or Plan",
            )?,
            _ => {}
        }
    }
    for (key, files) in owned {
        let Some(owner) = known.get(key) else {
            continue;
        };
        let context = Some((key, owner));
        // Deliverable name -> format -> that member's Files.
        let mut named = BTreeMap::<String, BTreeMap<String, Vec<&FileCandidate>>>::new();
        for file in files {
            let base = base_name(&file.filename).to_lowercase();
            let name = if is_generic(&base) {
                format!("\u{0}{}", file.id)
            } else {
                base
            };
            named
                .entry(name)
                .or_default()
                .entry(split_name(&file.filename).1.to_lowercase())
                .or_default()
                .push(file);
        }
        let mut lone = Vec::new();
        for formats in named.into_values() {
            let slots: Vec<_> = formats.into_values().map(|files| Slot { files }).collect();
            let revisions: usize = slots
                .iter()
                .flat_map(|slot| &slot.files)
                .map(|file| file.revisions.len())
                .sum();
            if let [slot] = slots.as_slice()
                && revisions == 1
            {
                if need_uncertain {
                    lone.extend(slot.files.iter().copied());
                }
                continue;
            }
            let reason = if slots.len() > 1 {
                "Files with the same name in different formats"
            } else if slots[0].files.len() > 1 {
                "similar names on the same owner"
            } else {
                "saved revisions of one File"
            };
            certain.push((key, owner, slots, reason));
        }
        if !need_uncertain {
            continue;
        }
        let shared: BTreeSet<&String> = lone
            .iter()
            .flat_map(|file| &file.tags)
            .filter(|tag| !STATUS_TAGS.contains(&tag.to_lowercase().as_str()))
            .collect();
        for tag in shared {
            if lone.iter().filter(|file| file.tags.contains(tag)).count() < 2 {
                continue;
            }
            let (tagged, rest): (Vec<_>, Vec<_>) =
                lone.into_iter().partition(|file| file.tags.contains(tag));
            lone = rest;
            let slots: Vec<_> = tagged
                .into_iter()
                .map(|file| Slot { files: vec![file] })
                .collect();
            uncertain(
                sink,
                context,
                &slots,
                Some(title(tag)),
                &format!("only the tag '{tag}' connects these Files"),
            )?;
        }
        for file in lone {
            uncertain(sink, context, &alone(file), None, "a single saved File")?;
        }
    }
    for (key, owner, slots, reason) in certain {
        sink(Group {
            owner: Some((key, owner)),
            slots: &slots,
            name: None,
            reason,
            certain: true,
        })?;
    }
    Ok(snapshots)
}

#[cfg(test)]
mod tests {
    use super::base_name;

    #[test]
    fn only_version_markers_are_dropped_from_a_name() {
        for (filename, base) in [
            ("checkout.png", "checkout"),
            ("checkout-v2.png", "checkout"),
            ("checkout (3).png", "checkout"),
            ("checkout (v4).png", "checkout"),
            ("checkout_final_v2.png", "checkout"),
            ("checkout copy 2.png", "checkout"),
            ("screen-1.png", "screen-1"),
            ("api-v.md", "api-v"),
            ("v2.png", "v2"),
            ("final.pdf", "final"),
        ] {
            assert_eq!(base_name(filename), base, "{filename}");
        }
    }
}
