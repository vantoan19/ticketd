//! Releasing historical versions: which versions can give up their hold on File
//! contents, why the others cannot, and the record of each release.
//!
//! A release is a fact beside the immutable version, never a deletion. The version
//! keeps its identity and reads as released, so a desktop that still holds it cannot
//! bring it back: facts only accumulate in sync. It takes effect only while nothing
//! protects the version, so a pin or acceptance made apart from the release, or a
//! version that offline saves made competing, holds it again.
//!
//! Releasing deletes no bytes here or in sync storage. It ends the version's hold, and
//! ordinary File expiry, quarantine and purge treat the contents as they treat any other.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    ArtifactMember, invalid, json_column, read_all_versions, read_artifact, read_attachments_by_id,
    read_version,
};
use crate::{
    Attachment, AttachmentKind, AttachmentProtectionSummary, AttachmentPurgeState, Error,
    RecordOrigin, Workspace, artifact_heads, artifact_links, attachment_retention,
    attachment_revisions, attachments, backup,
    format::{ChangeToken::Moves, Table, named::Migration},
    provenance,
    sync::{RecordKind, capture},
    write_scope,
};

/// The versions whose release is in effect, discussions aside.
macro_rules! released_versions_before_discussions {
    () => {
        "SELECT r.version_id FROM artifact_releases r
         WHERE NOT EXISTS(SELECT 1 FROM artifacts a
                 WHERE a.id = r.artifact_id AND a.current_version_id = r.version_id)
             AND NOT EXISTS(SELECT 1 FROM artifact_contenders c
                 WHERE c.artifact_id = r.artifact_id AND c.version_id = r.version_id)
             AND NOT EXISTS(SELECT 1 FROM artifact_acceptances x
                 WHERE x.version_id = r.version_id)
             AND NOT EXISTS(SELECT 1 FROM artifact_references p
                 WHERE p.artifact_id = r.artifact_id AND p.version_id = r.version_id)"
    };
}

/// The versions whose release is in effect.
macro_rules! released_versions {
    () => {
        concat!(
            $crate::artifacts::release::released_versions_before_discussions!(),
            " AND NOT EXISTS(SELECT 1 FROM discussions d
                 JOIN discussion_file_anchors f ON f.discussion_id = d.id
                 WHERE d.source_kind = 'artifact' AND d.source_id = r.artifact_id
                     AND r.version_id IN (json_extract(f.pinned, '$.artifact.version_id'),
                         json_extract(f.original, '$.artifact.version_id')))"
        )
    };
}
pub(crate) use {released_versions, released_versions_before_discussions};

/// [`released_versions`] for reads that also run before a Workspace is upgraded, such as
/// its backup. `None` where nothing can have been released yet.
pub(super) fn released_versions_in(connection: &Connection) -> Result<Option<&'static str>, Error> {
    Ok(if !backup::table_exists(connection, "artifact_releases")? {
        None
    } else if backup::table_exists(connection, "discussion_file_anchors")? {
        Some(released_versions!())
    } else {
        Some(released_versions_before_discussions!())
    })
}

pub(super) const RELEASES: Migration = Migration {
    id: "artifacts.releases",
    requires: &["artifacts.sync", "artifacts.acceptances"],
    apply: |tx| {
        // Two desktops may each release one version; both records are kept.
        tx.execute_batch(
            "CREATE TABLE artifact_releases (
                id TEXT NOT NULL PRIMARY KEY,
                artifact_id TEXT NOT NULL REFERENCES artifacts(id) ON DELETE CASCADE,
                version_id TEXT NOT NULL REFERENCES artifact_versions(id) ON DELETE CASCADE,
                origin TEXT NOT NULL
            );
            CREATE INDEX artifact_releases_by_version ON artifact_releases(version_id);",
        )?;
        capture::capture_table(tx, "artifact_releases", RecordKind::Artifact, "artifact_id")
    },
    tables: &[Table::exported(
        "artifact_releases",
        "id, artifact_id, version_id, origin",
        Moves,
    )],
};

/// Who released a version, and when.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactRelease {
    /// An agent name, or `Person` when none was given.
    pub by: String,
    pub at: String,
}

/// Why a version cannot be released. The codes are a stable part of the CLI output.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactProtectionCode {
    Current,
    /// Competes to be current until a person chooses.
    Contender,
    /// What the competing versions share.
    SharedBase,
    Accepted,
    Pinned,
    /// A discussion is pinned to it, resolved or not.
    Discussed,
    /// Linked from recoverable text on this desktop.
    Draft,
    /// Already released.
    Released,
}

impl ArtifactProtectionCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::Contender => "contender",
            Self::SharedBase => "shared_base",
            Self::Accepted => "accepted",
            Self::Pinned => "pinned",
            Self::Discussed => "discussed",
            Self::Draft => "draft",
            Self::Released => "released",
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactProtection {
    pub code: ArtifactProtectionCode,
    pub message: String,
}

fn reason(code: ArtifactProtectionCode, message: impl Into<String>) -> ArtifactProtection {
    ArtifactProtection {
        code,
        message: message.into(),
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactCleanupStatus {
    Eligible,
    Protected,
    Released,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactVersionCleanup {
    pub version_id: String,
    pub number: u32,
    pub status: ArtifactCleanupStatus,
    /// Empty only for an eligible version.
    pub reasons: Vec<ArtifactProtection>,
    /// For an eligible version, the members whose contents stay after a release
    /// because something else holds them.
    pub kept: Vec<ArtifactKeptMember>,
    /// For an eligible version, the members whose contents nothing else holds: ordinary
    /// File expiry or cleanup can take them after a release.
    pub reclaimable: Vec<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactKeptMember {
    pub member: String,
    /// What holds the contents, as text.
    pub held_by: Vec<String>,
}

/// Every version of an Artifact, oldest first, as cleanup sees it.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactCleanup {
    pub id: String,
    pub versions: Vec<ArtifactVersionCleanup>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactReleaseStatus {
    Released,
    /// A selected version is protected, so nothing was released.
    Refused,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactReleaseOutcome {
    pub id: String,
    pub status: ArtifactReleaseStatus,
    pub released: Vec<String>,
    pub refused: Vec<ArtifactVersionCleanup>,
}

const IS_RELEASED_SQL: &str = "SELECT EXISTS(
    SELECT 1 FROM artifact_releases r
    WHERE r.version_id = ?1
      AND NOT EXISTS(SELECT 1 FROM artifacts a
          WHERE a.id = r.artifact_id AND a.current_version_id = r.version_id)
      AND NOT EXISTS(SELECT 1 FROM artifact_contenders c
          WHERE c.artifact_id = r.artifact_id AND c.version_id = r.version_id)
      AND NOT EXISTS(SELECT 1 FROM artifact_acceptances x
          WHERE x.version_id = r.version_id)
      AND NOT EXISTS(SELECT 1 FROM artifact_references p
          WHERE p.artifact_id = r.artifact_id AND p.version_id = r.version_id)
      AND NOT EXISTS(SELECT 1 FROM discussions d
          JOIN discussion_file_anchors f ON f.discussion_id = d.id
          WHERE d.source_kind = 'artifact' AND d.source_id = r.artifact_id
              AND r.version_id IN (json_extract(f.pinned, '$.artifact.version_id'),
                  json_extract(f.original, '$.artifact.version_id')))
)";

const IS_RELEASED_BEFORE_DISCUSSIONS_SQL: &str = "SELECT EXISTS(
    SELECT 1 FROM artifact_releases r
    WHERE r.version_id = ?1
      AND NOT EXISTS(SELECT 1 FROM artifacts a
          WHERE a.id = r.artifact_id AND a.current_version_id = r.version_id)
      AND NOT EXISTS(SELECT 1 FROM artifact_contenders c
          WHERE c.artifact_id = r.artifact_id AND c.version_id = r.version_id)
      AND NOT EXISTS(SELECT 1 FROM artifact_acceptances x
          WHERE x.version_id = r.version_id)
      AND NOT EXISTS(SELECT 1 FROM artifact_references p
          WHERE p.artifact_id = r.artifact_id AND p.version_id = r.version_id)
)";

pub(crate) fn is_released(connection: &Connection, version_id: &str) -> Result<bool, Error> {
    match connection.prepare_cached(IS_RELEASED_SQL) {
        Ok(mut stmt) => Ok(stmt.query_row([version_id], |row| row.get(0))?),
        Err(
            rusqlite::Error::SqlInputError {
                msg: ref message, ..
            }
            | rusqlite::Error::SqliteFailure(_, Some(ref message)),
        ) if message.contains("no such table") => {
            match connection.prepare_cached(IS_RELEASED_BEFORE_DISCUSSIONS_SQL) {
                Ok(mut stmt) => Ok(stmt.query_row([version_id], |row| row.get(0))?),
                Err(
                    rusqlite::Error::SqlInputError {
                        msg: ref message, ..
                    }
                    | rusqlite::Error::SqliteFailure(_, Some(ref message)),
                ) if message.contains("no such table") => Ok(false),
                Err(error) => Err(error.into()),
            }
        }
        Err(error) => Err(error.into()),
    }
}

/// Refuse to take up a released version, inside or outside a write.
pub(crate) fn ensure_retained(connection: &Connection, version_id: &str) -> Result<(), Error> {
    if is_released(connection, version_id)? {
        return Err(invalid(format!(
            "version {version_id} was released by cleanup; its contents are no longer kept"
        )));
    }
    Ok(())
}

/// The releases in effect for an Artifact's versions, the first of each.
pub(super) fn releases(
    connection: &Connection,
    artifact_id: &str,
) -> Result<BTreeMap<String, ArtifactRelease>, Error> {
    let mut statement = connection.prepare_cached(concat!(
        "SELECT version_id, origin FROM artifact_releases
         WHERE artifact_id = ?1 AND version_id IN (",
        released_versions!(),
        ") ORDER BY json_extract(origin, '$.created_at'), id"
    ))?;
    let rows = statement
        .query_map([artifact_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                json_column::<RecordOrigin>(row, 1)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut found = BTreeMap::new();
    for (version, origin) in rows {
        found.entry(version).or_insert_with(|| ArtifactRelease {
            by: origin.actor.unwrap_or_else(|| "Person".into()),
            at: origin.created_at,
        });
    }
    Ok(found)
}

struct HoldersContext {
    attachments: HashMap<String, Attachment>,
    /// Per `file_id`: `(payload_id, filename, label)` rows from `attachment_revisions`.
    revisions: HashMap<String, Vec<(String, String, Option<String>)>>,
    /// Per `file_id`: `(payload_id, version_id, label)` for retained artifact versions, ordered by `(v.number, v.id)`.
    artifact_holders: HashMap<String, Vec<(String, String, String)>>,
    protections: HashMap<String, AttachmentProtectionSummary>,
}

impl HoldersContext {
    fn load(connection: &Connection, members: &[&ArtifactMember]) -> Result<Self, Error> {
        let file_ids: Vec<&str> = members
            .iter()
            .map(|member| member.file_id.as_str())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if file_ids.is_empty() {
            return Ok(Self {
                attachments: HashMap::new(),
                revisions: HashMap::new(),
                artifact_holders: HashMap::new(),
                protections: HashMap::new(),
            });
        }
        let mut attachments = read_attachments_by_id(connection, &file_ids)?;
        // Preserve exact `read_attachment` errors for any missing file ID.
        for id in &file_ids {
            if !attachments.contains_key(*id) {
                let file = attachments::read_attachment(connection, id)?;
                attachments.insert(file.id.clone(), file);
            }
        }
        let retained_ids: Vec<&str> = attachments
            .values()
            .filter(|file| file.purge_state == AttachmentPurgeState::Retained)
            .map(|file| file.id.as_str())
            .collect();
        if retained_ids.is_empty() {
            return Ok(Self {
                attachments,
                revisions: HashMap::new(),
                artifact_holders: HashMap::new(),
                protections: HashMap::new(),
            });
        }
        let ids_json = serde_json::to_string(&retained_ids)?;
        let mut revisions = HashMap::<String, Vec<(String, String, Option<String>)>>::new();
        {
            let mut stmt = connection.prepare_cached(
                "SELECT attachment_id, payload_id, filename, label
                 FROM attachment_revisions
                 WHERE attachment_id IN (SELECT DISTINCT value FROM json_each(?1))",
            )?;
            let mut rows = stmt.query([&ids_json])?;
            while let Some(row) = rows.next()? {
                revisions.entry(row.get(0)?).or_default().push((
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                ));
            }
        }
        let mut artifact_holders = HashMap::<String, Vec<(String, String, String)>>::new();
        {
            let mut stmt = connection.prepare_cached(concat!(
                "SELECT DISTINCT m.attachment_id, m.payload_id, v.number, v.id, a.title
                 FROM artifact_members m
                 JOIN artifact_versions v ON v.id = m.version_id
                 JOIN artifacts a ON a.id = v.artifact_id
                 WHERE m.attachment_id IN (SELECT DISTINCT value FROM json_each(?1))
                   AND v.id NOT IN (",
                released_versions!(),
                ") ORDER BY v.number, v.id"
            ))?;
            let mut rows = stmt.query([&ids_json])?;
            while let Some(row) = rows.next()? {
                let file_id: String = row.get(0)?;
                let payload_id: String = row.get(1)?;
                let number: u32 = row.get(2)?;
                let version_id: String = row.get(3)?;
                let title: String = row.get(4)?;
                let text = format!("version {number} of '{title}' ({version_id})");
                artifact_holders
                    .entry(file_id)
                    .or_default()
                    .push((payload_id, version_id, text));
            }
        }
        let mut current_files = Vec::new();
        let mut seen_current = HashSet::<&str>::new();
        for member in members {
            let Some(file) = attachments.get(&member.file_id) else {
                continue;
            };
            if file.purge_state != AttachmentPurgeState::Retained {
                continue;
            }
            if Self::is_current_payload(file, revisions.get(&file.id), &member.payload_id)
                && seen_current.insert(file.id.as_str())
            {
                current_files.push(file.clone());
            }
        }
        let protections =
            attachment_retention::read_protection_summaries(connection, &current_files)?;
        Ok(Self {
            attachments,
            revisions,
            artifact_holders,
            protections,
        })
    }

    fn is_current_payload(
        file: &Attachment,
        revs: Option<&Vec<(String, String, Option<String>)>>,
        payload_id: &str,
    ) -> bool {
        if file.kind != AttachmentKind::LocalSnapshot {
            return false;
        }
        match revs {
            Some(rows) if !rows.is_empty() => rows.iter().any(|(rev_payload, filename, _)| {
                rev_payload == payload_id
                    && format!(
                        "{}/bytes/{filename}",
                        attachment_revisions::payload_directory(&file.id, rev_payload)
                    ) == file.locator
            }),
            _ => {
                payload_id == file.id
                    && format!(
                        "{}/bytes/{}",
                        attachment_revisions::payload_directory(&file.id, &file.id),
                        file.original_filename
                    ) == file.locator
            }
        }
    }

    fn has_kept_label(
        file: &Attachment,
        revs: Option<&Vec<(String, String, Option<String>)>>,
        payload_id: &str,
    ) -> bool {
        if file.kind != AttachmentKind::LocalSnapshot {
            return false;
        }
        revs.is_some_and(|rows| {
            rows.iter()
                .any(|(rev_payload, _, label)| rev_payload == payload_id && label.is_some())
        })
    }

    /// What besides these versions holds a member's contents: other retained versions of any
    /// Artifact, and what protects the File or keeps that revision of it. `None` once the
    /// File's bytes are purged.
    fn holders(&self, released: &BTreeSet<&str>, member: &ArtifactMember) -> Option<Vec<String>> {
        let file = self.attachments.get(&member.file_id)?;
        if file.purge_state != AttachmentPurgeState::Retained {
            return None;
        }
        let revs = self.revisions.get(&file.id);
        let current = Self::is_current_payload(file, revs, &member.payload_id);
        let mut held_by = Vec::new();
        if let Some(others) = self.artifact_holders.get(&file.id) {
            let mut seen_versions = HashSet::<&str>::new();
            for (payload_id, version_id, text) in others {
                if (current || payload_id == &member.payload_id)
                    && !released.contains(version_id.as_str())
                    && seen_versions.insert(version_id.as_str())
                {
                    held_by.push(text.clone());
                }
            }
        }
        if current && let Some(summary) = self.protections.get(&file.id) {
            held_by.extend(
                summary
                    .protections
                    .iter()
                    // Versions are listed above, and this one's own hold is what ends.
                    .filter(|protection| protection.kind != "artifact_member")
                    .map(|protection| {
                        format!("{} {}", protection.kind.replace('_', " "), protection.owner)
                    }),
            );
        }
        if Self::has_kept_label(file, revs, &member.payload_id) {
            held_by.push("a kept revision of the File".into());
        }
        Some(held_by)
    }
}

/// The cleanup view of an Artifact.
fn survey(connection: &Connection, artifact_id: &str) -> Result<ArtifactCleanup, Error> {
    use ArtifactProtectionCode as Code;
    read_artifact(connection, artifact_id, None)?;
    let drafts = artifact_links::draft_pins(connection)?;
    let hand_edited = super::design::draft::drafted_version(connection, artifact_id)?;
    let released = releases(connection, artifact_id)?;
    let all_versions = read_all_versions(connection, artifact_id)?;
    let heads = artifact_heads::heads(connection, artifact_id)?;
    let accepted_versions: HashSet<String> = connection
        .prepare_cached(
            "SELECT DISTINCT a.version_id FROM artifact_acceptances a
             JOIN artifact_versions v ON v.id = a.version_id
             WHERE v.artifact_id = ?1",
        )?
        .query_map([artifact_id], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let pinned_by = artifact_links::pinned_by_artifact(connection, artifact_id)?;
    let mut discussed_versions = HashSet::<String>::new();
    {
        let mut stmt = connection.prepare_cached(
            "SELECT json_extract(f.pinned, '$.artifact.version_id'),
                    json_extract(f.original, '$.artifact.version_id')
             FROM discussions d
             JOIN discussion_file_anchors f ON f.discussion_id = d.id
             WHERE d.source_kind = 'artifact' AND d.source_id = ?1",
        )?;
        let mut rows = stmt.query([artifact_id])?;
        while let Some(row) = rows.next()? {
            if let Some(pinned) = row.get::<_, Option<String>>(0)? {
                discussed_versions.insert(pinned);
            }
            if let Some(original) = row.get::<_, Option<String>>(1)? {
                discussed_versions.insert(original);
            }
        }
    }

    let mut classified = Vec::with_capacity(all_versions.len());
    let mut eligible_members = Vec::<&ArtifactMember>::new();
    for version in &all_versions {
        let id = &version.id;
        let (status, reasons) = if let Some(release) = released.get(id) {
            let message = format!("was released by {} at {}", release.by, release.at);
            (
                ArtifactCleanupStatus::Released,
                vec![reason(Code::Released, message)],
            )
        } else {
            let mut reasons = Vec::new();
            if heads.contenders.iter().any(|contender| contender == id) {
                reasons.push(reason(
                    Code::Contender,
                    "competes to be current; choose a version first",
                ));
            } else if heads.resting == *id {
                reasons.push(if heads.contenders.is_empty() {
                    reason(Code::Current, "is the current version")
                } else {
                    reason(
                        Code::SharedBase,
                        "is what the competing versions share; choose a version first",
                    )
                });
            }
            if accepted_versions.contains(id) {
                reasons.push(reason(Code::Accepted, "was accepted"));
            }
            if let Some(owners) = pinned_by.get(id)
                && !owners.is_empty()
            {
                reasons.push(reason(
                    Code::Pinned,
                    format!("is pinned by {}", owners.join(", ")),
                ));
            }
            if discussed_versions.contains(id) {
                reasons.push(reason(Code::Discussed, "has a discussion"));
            }
            if drafts.contains(&(artifact_id.to_owned(), id.clone())) {
                reasons.push(reason(
                    Code::Draft,
                    "is linked from a recoverable draft on this computer",
                ));
            }
            if hand_edited.as_ref() == Some(id) {
                reasons.push(reason(
                    Code::Draft,
                    "has changes by hand on this computer that are not saved",
                ));
            }
            if reasons.is_empty() {
                eligible_members.extend(version.members.iter());
                (ArtifactCleanupStatus::Eligible, reasons)
            } else {
                (ArtifactCleanupStatus::Protected, reasons)
            }
        };
        classified.push((status, reasons));
    }

    let holders_ctx = HoldersContext::load(connection, &eligible_members)?;
    let mut versions = Vec::with_capacity(all_versions.len());
    for (version, (status, reasons)) in all_versions.into_iter().zip(classified) {
        let mut kept = Vec::new();
        let mut reclaimable = Vec::new();
        if status == ArtifactCleanupStatus::Eligible {
            let single = BTreeSet::from([version.id.as_str()]);
            for member in &version.members {
                match holders_ctx.holders(&single, member) {
                    Some(held_by) if held_by.is_empty() => {
                        reclaimable.push(member.name.clone());
                    }
                    Some(held_by) => kept.push(ArtifactKeptMember {
                        member: member.name.clone(),
                        held_by,
                    }),
                    None => {}
                }
            }
        }
        versions.push(ArtifactVersionCleanup {
            version_id: version.id,
            number: version.number,
            status,
            reasons,
            kept,
            reclaimable,
        });
    }
    Ok(ArtifactCleanup {
        id: artifact_id.to_owned(),
        versions,
    })
}

impl Workspace {
    /// Each version of an Artifact: whether it can be released and, if not, why. It
    /// changes nothing.
    pub fn artifact_cleanup(&self, id: &str) -> Result<ArtifactCleanup, Error> {
        crate::read_scope::run(&self.connection, |tx| survey(tx, id))
    }

    /// The bytes that nothing would keep once exactly these versions are released. A
    /// release itself deletes nothing: ordinary File cleanup can then take them.
    pub fn artifact_release_size(
        &self,
        artifact_id: &str,
        version_ids: &[String],
    ) -> Result<u64, Error> {
        let selected: BTreeSet<&str> = version_ids.iter().map(String::as_str).collect();
        if selected.is_empty() {
            return Ok(0);
        }
        crate::read_scope::run(&self.connection, |tx| {
            let all_versions = read_all_versions(tx, artifact_id)?;
            let by_id: HashMap<&str, &super::ArtifactVersion> = all_versions
                .iter()
                .map(|version| (version.id.as_str(), version))
                .collect();
            let mut chosen = Vec::with_capacity(selected.len());
            for id in &selected {
                match by_id.get(id) {
                    Some(version) => chosen.push(*version),
                    None => {
                        read_version(tx, artifact_id, id)?;
                    }
                }
            }
            let members: Vec<&ArtifactMember> = chosen
                .iter()
                .flat_map(|version| version.members.iter())
                .collect();
            let holders_ctx = HoldersContext::load(tx, &members)?;
            let mut counted = BTreeSet::new();
            let mut bytes = 0;
            for version in chosen {
                for member in &version.members {
                    let key = (member.file_id.as_str(), member.payload_id.as_str());
                    if counted.contains(&key) {
                        continue;
                    }
                    if holders_ctx
                        .holders(&selected, member)
                        .is_some_and(|held_by| held_by.is_empty())
                    {
                        counted.insert(key);
                        bytes += member.size_bytes;
                    }
                }
            }
            Ok(bytes)
        })
    }

    /// Release exactly the selected versions. Eligibility is checked again inside the
    /// write; if any selected version is protected, nothing is released.
    pub fn release_artifact_versions(
        &mut self,
        request_id: &str,
        artifact_id: &str,
        version_ids: &[String],
        agent: Option<&str>,
    ) -> Result<ArtifactReleaseOutcome, Error> {
        if request_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        let selected: BTreeSet<&str> = version_ids.iter().map(String::as_str).collect();
        if selected.is_empty() {
            return Err(invalid("select at least one version to release"));
        }
        let request =
            serde_json::to_string(&("release_artifact_versions", artifact_id, &selected, agent))?;
        // Accepting and restoring check a version before their write; neither may
        // overlap a release.
        let _files = self.attachment_backup_lock()?;
        if let Some(outcome) = write_scope::replay_outcome(&self.connection, request_id, &request)?
        {
            return Ok(outcome);
        }
        let outcome: ArtifactReleaseOutcome = write_scope::run(&self.connection, |tx| {
            if let Some(outcome) = write_scope::replay_outcome(tx, request_id, &request)? {
                return Ok(outcome);
            }
            crate::upload_destination::reject_reserved_request(tx, request_id)?;
            let cleanup = survey(tx, artifact_id)?;
            if let Some(unknown) = selected.iter().find(|selected| {
                !cleanup
                    .versions
                    .iter()
                    .any(|version| version.version_id == **selected)
            }) {
                return Err(invalid(format!(
                    "Artifact {artifact_id} has no version '{unknown}'"
                )));
            }
            let (chosen, refused): (Vec<_>, Vec<_>) = cleanup
                .versions
                .into_iter()
                .filter(|version| selected.contains(version.version_id.as_str()))
                .partition(|version| version.status == ArtifactCleanupStatus::Eligible);
            if !refused.is_empty() {
                // Not stored: the same request may succeed once a protection ends.
                return Ok(ArtifactReleaseOutcome {
                    id: artifact_id.to_owned(),
                    status: ArtifactReleaseStatus::Refused,
                    released: Vec::new(),
                    refused,
                });
            }
            let time = provenance::now(tx)?;
            let origin =
                serde_json::to_string(&RecordOrigin::capture(tx, time, agent, Some("Artifact"))?)?;
            for version in &chosen {
                tx.execute(
                    "INSERT INTO artifact_releases(id, artifact_id, version_id, origin)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![
                        Uuid::new_v4().to_string(),
                        artifact_id,
                        version.version_id,
                        origin
                    ],
                )?;
            }
            let outcome = ArtifactReleaseOutcome {
                id: artifact_id.to_owned(),
                status: ArtifactReleaseStatus::Released,
                released: chosen
                    .into_iter()
                    .map(|version| version.version_id)
                    .collect(),
                refused: Vec::new(),
            };
            write_scope::save_outcome(tx, request_id, &request, &outcome)?;
            Ok(outcome)
        })?;
        crate::attachment_previews::forget_versions(&self.connection, &outcome.released);
        Ok(outcome)
    }
}
