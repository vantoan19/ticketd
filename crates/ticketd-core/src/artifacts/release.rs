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

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{ArtifactMember, invalid, json_column, read_artifact, read_version};
use crate::{
    AttachmentPurgeState, Error, RecordOrigin, Workspace, artifact_heads, artifact_links,
    attachment_retention, attachment_revisions, attachments, backup,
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

pub(super) fn is_released(connection: &Connection, version_id: &str) -> Result<bool, Error> {
    let Some(released) = released_versions_in(connection)? else {
        return Ok(false);
    };
    Ok(
        connection.query_row(&format!("SELECT ?1 IN ({released})"), [version_id], |row| {
            row.get(0)
        })?,
    )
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

/// The protections a version has in its own right, whatever it shares with others.
fn held_by(
    connection: &Connection,
    artifact_id: &str,
    version_id: &str,
    drafts: &BTreeSet<(String, String)>,
) -> Result<Vec<ArtifactProtection>, Error> {
    use ArtifactProtectionCode as Code;
    let mut reasons = Vec::new();
    let heads = artifact_heads::heads(connection, artifact_id)?;
    if heads.contenders.iter().any(|id| id == version_id) {
        reasons.push(reason(
            Code::Contender,
            "competes to be current; choose a version first",
        ));
    } else if heads.resting == version_id {
        reasons.push(if heads.contenders.is_empty() {
            reason(Code::Current, "is the current version")
        } else {
            reason(
                Code::SharedBase,
                "is what the competing versions share; choose a version first",
            )
        });
    }
    let accepted: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM artifact_acceptances WHERE version_id = ?1)",
        [version_id],
        |row| row.get(0),
    )?;
    if accepted {
        reasons.push(reason(Code::Accepted, "was accepted"));
    }
    let owners = artifact_links::pinned_by(connection, artifact_id, version_id)?;
    if !owners.is_empty() {
        reasons.push(reason(
            Code::Pinned,
            format!("is pinned by {}", owners.join(", ")),
        ));
    }
    let discussed: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM discussions d
             JOIN discussion_file_anchors f ON f.discussion_id = d.id
             WHERE d.source_kind = 'artifact' AND d.source_id = ?1
                 AND ?2 IN (json_extract(f.pinned, '$.artifact.version_id'),
                     json_extract(f.original, '$.artifact.version_id')))",
        [artifact_id, version_id],
        |row| row.get(0),
    )?;
    if discussed {
        reasons.push(reason(Code::Discussed, "has a discussion"));
    }
    if drafts.contains(&(artifact_id.to_owned(), version_id.to_owned())) {
        reasons.push(reason(
            Code::Draft,
            "is linked from a recoverable draft on this computer",
        ));
    }
    Ok(reasons)
}

/// What besides these versions holds a member's contents: other retained versions of any
/// Artifact, and what protects the File or keeps that revision of it. `None` once the
/// File's bytes are purged.
fn holders(
    connection: &Connection,
    released: &BTreeSet<&str>,
    member: &ArtifactMember,
) -> Result<Option<Vec<String>>, Error> {
    let file = attachments::read_attachment(connection, &member.file_id)?;
    if file.purge_state != AttachmentPurgeState::Retained {
        return Ok(None);
    }
    let revisions: Vec<_> = attachment_revisions::history(connection, &file)?
        .into_iter()
        .filter(|revision| revision.payload_id == member.payload_id)
        .collect();
    let current = revisions.iter().any(|revision| revision.entry.current);
    let mut held_by = Vec::new();
    // Any hold on a File keeps its current contents; an older revision needs its own.
    let others = connection
        .prepare_cached(concat!(
            "SELECT DISTINCT v.number, v.id, a.title FROM artifact_members m
             JOIN artifact_versions v ON v.id = m.version_id
             JOIN artifacts a ON a.id = v.artifact_id
             WHERE m.attachment_id = ?1 AND (?2 OR m.payload_id = ?3)
                 AND v.id NOT IN (",
            released_versions!(),
            ") ORDER BY v.number, v.id"
        ))?
        .query_map(params![member.file_id, current, member.payload_id], |row| {
            let version: String = row.get(1)?;
            let text = format!(
                "version {} of '{}' ({version})",
                row.get::<_, u32>(0)?,
                row.get::<_, String>(2)?,
            );
            Ok((version, text))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    held_by.extend(
        others
            .into_iter()
            .filter(|(version, _)| !released.contains(version.as_str()))
            .map(|(_, text)| text),
    );
    if current {
        held_by.extend(
            attachment_retention::read_protection_summary(connection, &file)?
                .protections
                .into_iter()
                // Versions are listed above, and this one's own hold is what ends.
                .filter(|protection| protection.kind != "artifact_member")
                .map(|protection| {
                    format!("{} {}", protection.kind.replace('_', " "), protection.owner)
                }),
        );
    }
    if revisions
        .iter()
        .any(|revision| revision.entry.label.is_some())
    {
        held_by.push("a kept revision of the File".into());
    }
    Ok(Some(held_by))
}

/// The cleanup view of an Artifact.
fn survey(connection: &Connection, artifact_id: &str) -> Result<ArtifactCleanup, Error> {
    use ArtifactProtectionCode as Code;
    read_artifact(connection, artifact_id, None)?;
    let drafts = artifact_links::draft_pins(connection)?;
    let released = releases(connection, artifact_id)?;
    let ids: Vec<String> = connection
        .prepare_cached("SELECT id FROM artifact_versions WHERE artifact_id = ?1 ORDER BY rowid")?
        .query_map([artifact_id], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let mut versions = Vec::with_capacity(ids.len());
    for id in ids {
        let version = read_version(connection, artifact_id, &id)?;
        let mut kept = Vec::new();
        let mut reclaimable = Vec::new();
        let (status, reasons) = if let Some(release) = released.get(&id) {
            let message = format!("was released by {} at {}", release.by, release.at);
            (
                ArtifactCleanupStatus::Released,
                vec![reason(Code::Released, message)],
            )
        } else {
            let reasons = held_by(connection, artifact_id, &id, &drafts)?;
            if reasons.is_empty() {
                for member in &version.members {
                    match holders(connection, &BTreeSet::from([id.as_str()]), member)? {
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
                (ArtifactCleanupStatus::Eligible, reasons)
            } else {
                (ArtifactCleanupStatus::Protected, reasons)
            }
        };
        versions.push(ArtifactVersionCleanup {
            version_id: id,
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
        crate::read_scope::run(&self.connection, |tx| {
            let mut counted = BTreeSet::new();
            let mut bytes = 0;
            for id in &selected {
                for member in read_version(tx, artifact_id, id)?.members {
                    let key = (member.file_id.clone(), member.payload_id.clone());
                    if counted.contains(&key) {
                        continue;
                    }
                    if holders(tx, &selected, &member)?.is_some_and(|held_by| held_by.is_empty()) {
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
        write_scope::run(&self.connection, |tx| {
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
        })
    }
}
