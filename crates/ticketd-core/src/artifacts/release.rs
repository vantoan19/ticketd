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

use std::collections::{BTreeMap, BTreeSet, HashSet};

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{ArtifactVersion, invalid, json_column, read_artifact, read_version};
use crate::{
    Error, RecordOrigin, Workspace, artifact_heads, artifact_links, backup,
    format::{ChangeToken::Moves, Table, named::Migration},
    provenance,
    sync::{RecordKind, capture},
    write_scope,
};

/// The versions whose release is in effect.
macro_rules! released_versions {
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
pub(crate) use released_versions;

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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactRelease {
    /// An agent name, or `Person` when none was given.
    pub by: String,
    pub at: String,
}

/// Why a version cannot be released. The codes are a stable part of the CLI output.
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
    /// Linked from recoverable text on this desktop.
    Draft,
    /// Some member cannot be read here, so what a release would give up is unknown.
    Incomplete,
    /// Uses contents that a protected version also uses.
    SharedPayload,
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
            Self::Draft => "draft",
            Self::Incomplete => "incomplete",
            Self::SharedPayload => "shared_payload",
            Self::Released => "released",
        }
    }
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactCleanupStatus {
    Eligible,
    Protected,
    Released,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactVersionCleanup {
    pub version_id: String,
    pub number: u32,
    pub status: ArtifactCleanupStatus,
    /// Empty only for an eligible version.
    pub reasons: Vec<ArtifactProtection>,
    /// For an eligible version, the members whose contents no other version holds. A
    /// release lets File cleanup take them; the File's own history may still keep them.
    pub frees: Vec<String>,
}

/// Every version of an Artifact, oldest first, as cleanup sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactCleanup {
    pub id: String,
    pub versions: Vec<ArtifactVersionCleanup>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactReleaseStatus {
    Released,
    /// A selected version is protected, so nothing was released.
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactReleaseOutcome {
    pub id: String,
    pub status: ArtifactReleaseStatus,
    pub released: Vec<String>,
    pub refused: Vec<ArtifactVersionCleanup>,
}

fn strings(
    connection: &Connection,
    sql: &str,
    values: impl rusqlite::Params,
) -> Result<HashSet<String>, Error> {
    Ok(connection
        .prepare_cached(sql)?
        .query_map(values, |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

pub(super) fn is_released(connection: &Connection, version_id: &str) -> Result<bool, Error> {
    Ok(connection.query_row(
        concat!("SELECT ?1 IN (", released_versions!(), ")"),
        [version_id],
        |row| row.get(0),
    )?)
}

/// Refuse to take up a released version, inside or outside a write.
pub(crate) fn ensure_retained(connection: &Connection, version_id: &str) -> Result<(), Error> {
    if backup::table_exists(connection, "artifact_releases")?
        && is_released(connection, version_id)?
    {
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
    if drafts.contains(&(artifact_id.to_owned(), version_id.to_owned())) {
        reasons.push(reason(
            Code::Draft,
            "is linked from a recoverable draft on this computer",
        ));
    }
    Ok(reasons)
}

/// Other unreleased versions, of any Artifact, that open the same stored contents.
fn other_holders(
    connection: &Connection,
    version_id: &str,
    file_id: &str,
    payload_id: &str,
) -> Result<Vec<(String, String)>, Error> {
    Ok(connection
        .prepare_cached(concat!(
            "SELECT DISTINCT v.artifact_id, v.id FROM artifact_members m
             JOIN artifact_versions v ON v.id = m.version_id
             WHERE m.attachment_id = ?1 AND m.payload_id = ?2 AND v.id <> ?3
                 AND v.id NOT IN (",
            released_versions!(),
            ") ORDER BY v.number, v.id"
        ))?
        .query_map([file_id, payload_id, version_id], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .collect::<Result<_, _>>()?)
}

/// The cleanup view of an Artifact. `incomplete` names the versions whose members
/// could not all be read; the rest comes from `connection` as it is now.
fn survey(
    connection: &Connection,
    artifact_id: &str,
    incomplete: &HashSet<String>,
) -> Result<ArtifactCleanup, Error> {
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
        let (status, reasons, frees) = if let Some(release) = released.get(&id) {
            let message = format!("was released by {} at {}", release.by, release.at);
            (
                ArtifactCleanupStatus::Released,
                vec![reason(Code::Released, message)],
                Vec::new(),
            )
        } else {
            let mut reasons = held_by(connection, artifact_id, &id, &drafts)?;
            if incomplete.contains(&id) {
                reasons.push(reason(
                    Code::Incomplete,
                    "has members that cannot be read on this computer; see artifact check",
                ));
            }
            let mut frees = Vec::new();
            let mut shared = Vec::new();
            for member in &version.members {
                let holders = other_holders(connection, &id, &member.file_id, &member.payload_id)?;
                if holders.is_empty() {
                    frees.push(member.name.clone());
                }
                for (artifact, other) in holders {
                    if !held_by(connection, &artifact, &other, &drafts)?.is_empty() {
                        shared.push(format!("'{}' with version {other}", member.name));
                        break;
                    }
                }
            }
            if reasons.is_empty() && !shared.is_empty() {
                reasons.push(reason(
                    Code::SharedPayload,
                    format!(
                        "shares contents with a protected version: {}",
                        shared.join(", ")
                    ),
                ));
            }
            if reasons.is_empty() {
                (ArtifactCleanupStatus::Eligible, reasons, frees)
            } else {
                (ArtifactCleanupStatus::Protected, reasons, Vec::new())
            }
        };
        versions.push(ArtifactVersionCleanup {
            version_id: id,
            number: version.number,
            status,
            reasons,
            frees,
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
        let incomplete = self.incomplete_versions(id)?;
        crate::read_scope::run(&self.connection, |tx| survey(tx, id, &incomplete))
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
        // Keeps File contents as they are between reading members and the write.
        let _files = self.attachment_backup_lock()?;
        if let Some(outcome) = write_scope::replay_outcome(&self.connection, request_id, &request)?
        {
            return Ok(outcome);
        }
        let incomplete = self.incomplete_versions(artifact_id)?;
        write_scope::run(&self.connection, |tx| {
            if let Some(outcome) = write_scope::replay_outcome(tx, request_id, &request)? {
                return Ok(outcome);
            }
            crate::upload_destination::reject_reserved_request(tx, request_id)?;
            let cleanup = survey(tx, artifact_id, &incomplete)?;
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

    /// The unreleased versions with a member that cannot be read now.
    fn incomplete_versions(&self, artifact_id: &str) -> Result<HashSet<String>, Error> {
        let versions: Vec<ArtifactVersion> = crate::read_scope::run(&self.connection, |tx| {
            let released = releases(tx, artifact_id)?;
            strings(
                tx,
                "SELECT id FROM artifact_versions WHERE artifact_id = ?1",
                [artifact_id],
            )?
            .into_iter()
            .filter(|id| !released.contains_key(id))
            .map(|id| read_version(tx, artifact_id, &id))
            .collect()
        })?;
        Ok(versions
            .into_iter()
            .filter(|version| !self.missing_members(version).is_empty())
            .map(|version| version.id)
            .collect())
    }
}
