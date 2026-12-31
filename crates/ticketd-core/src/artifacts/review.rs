//! Acceptance of an exact version, and whether every member of a version can be read.
//!
//! An acceptance names one version ID. Nothing copies it to another version: not a later
//! save, not a restore, and no tag stands in for it.

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    Artifact, ArtifactMember, ArtifactRelease, ArtifactVersion, invalid, json_column,
    read_artifact, release,
};
use crate::{
    Error, RecordOrigin, Workspace,
    format::{ChangeToken::Moves, Table, named::Migration},
    history, provenance, write_scope,
};

pub(super) const ACCEPTANCES: Migration = Migration {
    id: "artifacts.acceptances",
    requires: &["artifacts.versions"],
    apply: |tx| {
        tx.execute_batch(
            "CREATE TABLE artifact_acceptances (
                id TEXT NOT NULL PRIMARY KEY,
                version_id TEXT NOT NULL REFERENCES artifact_versions(id) ON DELETE CASCADE,
                origin TEXT NOT NULL
            );
            CREATE INDEX artifact_acceptances_by_version ON artifact_acceptances(version_id);",
        )?;
        Ok(())
    },
    tables: &[Table::exported(
        "artifact_acceptances",
        "id, version_id, origin",
        Moves,
    )],
};

/// Who accepted one exact version, and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactAcceptance {
    pub id: String,
    pub version_id: String,
    pub version_number: u32,
    /// An agent name, or `Person` when none was given.
    pub by: String,
    pub at: String,
}

/// A member whose exact stored bytes cannot be read now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MissingArtifactMember {
    pub name: String,
    pub file_id: String,
    pub revision_id: String,
    pub payload_id: String,
    pub reason: String,
}

/// The result of checking every exact reference of one version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactAvailability {
    pub id: String,
    pub version_id: String,
    pub complete: bool,
    pub missing: Vec<MissingArtifactMember>,
}

/// A version as someone deciding about it sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactReview {
    #[serde(flatten)]
    pub artifact: Artifact,
    pub complete: bool,
    pub missing: Vec<MissingArtifactMember>,
    /// Acceptances of the shown version only, oldest first.
    pub acceptances: Vec<ArtifactAcceptance>,
    /// The most recent acceptance of any version. It need not be current.
    pub latest_accepted: Option<ArtifactAcceptance>,
    /// Present once cleanup released the shown version's contents.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub released: Option<ArtifactRelease>,
}

/// Every acceptance of the Artifact, oldest first.
pub(super) fn acceptances(
    tx: &Connection,
    artifact_id: &str,
) -> Result<Vec<ArtifactAcceptance>, Error> {
    let mut statement = tx.prepare_cached(
        "SELECT a.id, a.version_id, v.number, a.origin
         FROM artifact_acceptances a JOIN artifact_versions v ON v.id = a.version_id
         WHERE v.artifact_id=?1
         ORDER BY json_extract(a.origin, '$.created_at'), a.rowid",
    )?;
    Ok(statement
        .query_map([artifact_id], |row| {
            let origin: RecordOrigin = json_column(row, 3)?;
            Ok(ArtifactAcceptance {
                id: row.get(0)?,
                version_id: row.get(1)?,
                version_number: row.get(2)?,
                by: origin.actor.unwrap_or_else(|| "Person".into()),
                at: origin.created_at,
            })
        })?
        .collect::<Result<_, _>>()?)
}

impl Workspace {
    /// Record that `agent`, or the person when none is named, accepts exactly this
    /// version. Every member must be readable. Accepting again under the same name
    /// returns the first record.
    pub fn accept_artifact(
        &mut self,
        request_id: &str,
        artifact_id: &str,
        version_id: &str,
        agent: Option<&str>,
    ) -> Result<ArtifactAcceptance, Error> {
        if request_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        let request = serde_json::to_string(&("accept_artifact", artifact_id, version_id, agent))?;
        // Keeps a purge from removing a member between the check and the record.
        let _files = self.attachment_backup_lock()?;
        if let Some(outcome) = write_scope::replay_outcome(&self.connection, request_id, &request)?
        {
            return Ok(outcome);
        }
        let version = self.artifact(artifact_id, Some(version_id))?.version;
        self.require_complete(&version)?;
        self.publish(request_id, &request, |tx, _| {
            let time = provenance::now(tx)?;
            let mut origin = RecordOrigin::capture(tx, time, agent, Some("Artifact"))?;
            // Attributing a name that cannot be stored to someone else would be worse
            // than refusing it.
            if history::clean_agent(agent).is_some() && origin.actor.is_none() {
                return Err(invalid("an agent name cannot contain '/', '\\' or ':'"));
            }
            let by = origin.actor.get_or_insert_with(|| "Person".into()).clone();
            let existing = acceptances(tx, artifact_id)?
                .into_iter()
                .find(|accepted| accepted.version_id == version.id && accepted.by == by);
            if let Some(existing) = existing {
                return Ok(existing);
            }
            let accepted = ArtifactAcceptance {
                id: Uuid::new_v4().to_string(),
                version_id: version.id.clone(),
                version_number: version.number,
                by,
                at: origin.created_at.clone(),
            };
            tx.execute(
                "INSERT INTO artifact_acceptances(id, version_id, origin) VALUES (?1, ?2, ?3)",
                params![
                    accepted.id,
                    accepted.version_id,
                    serde_json::to_string(&origin)?
                ],
            )?;
            Ok(accepted)
        })
    }

    /// Check the exact references of a version again. It changes nothing, so it is also
    /// how to retry once missing contents are back.
    pub fn artifact_availability(
        &self,
        id: &str,
        version: Option<&str>,
    ) -> Result<ArtifactAvailability, Error> {
        let artifact = self.artifact(id, version)?;
        let missing = self.missing_members(&artifact.version);
        Ok(ArtifactAvailability {
            id: artifact.id,
            version_id: artifact.version.id,
            complete: missing.is_empty(),
            missing,
        })
    }

    /// A version with its availability and acceptance state.
    pub fn artifact_review(
        &self,
        id: &str,
        version: Option<&str>,
    ) -> Result<ArtifactReview, Error> {
        let (artifact, mut all, released) = crate::read_scope::run(&self.connection, |tx| {
            let artifact = read_artifact(tx, id, version)?;
            let released = release::releases(tx, id)?.remove(&artifact.version.id);
            Ok((artifact, acceptances(tx, id)?, released))
        })?;
        let latest_accepted = all.last().cloned();
        all.retain(|accepted| accepted.version_id == artifact.version.id);
        let missing = self.missing_members(&artifact.version);
        Ok(ArtifactReview {
            artifact,
            complete: missing.is_empty(),
            missing,
            acceptances: all,
            latest_accepted,
            released,
        })
    }

    /// Every member of a released version counts as missing: it is no longer kept.
    pub(super) fn missing_members(&self, version: &ArtifactVersion) -> Vec<MissingArtifactMember> {
        if let Err(released) = release::ensure_retained(&self.connection, &version.id) {
            let message = released.to_string();
            return version
                .members
                .iter()
                .map(|member| missing_member(member, invalid(message.clone())))
                .collect();
        }
        version
            .members
            .iter()
            .zip(self.verify_members(&version.members))
            .filter_map(|(member, result)| result.err().map(|error| missing_member(member, error)))
            .collect()
    }

    /// Refuse an action that needs the whole version, naming every unavailable member.
    pub(super) fn require_complete(&self, version: &ArtifactVersion) -> Result<(), Error> {
        release::ensure_retained(&self.connection, &version.id)?;
        let missing = self.missing_members(version);
        if missing.is_empty() {
            return Ok(());
        }
        let names: Vec<_> = missing
            .iter()
            .map(|missing| missing_label(&version.members, missing))
            .collect();
        Err(invalid(format!(
            "version {} is incomplete; unavailable: {}",
            version.id,
            names.join(", ")
        )))
    }
}

/// One unavailable member, as an error lists it.
pub(super) fn missing_label(members: &[ArtifactMember], missing: &MissingArtifactMember) -> String {
    let name = members
        .iter()
        .find(|member| member.name == missing.name)
        .map_or(missing.name.as_str(), ArtifactMember::known_as);
    format!("'{name}' ({})", missing.reason)
}

pub(super) fn missing_member(member: &ArtifactMember, error: Error) -> MissingArtifactMember {
    let reason = match error {
        Error::Artifact(message) => message,
        other => other.to_string(),
    };
    // `open_member` names the member; the name is already a field here.
    let prefix = format!("member '{}' is unavailable: ", member.known_as());
    MissingArtifactMember {
        name: member.name.clone(),
        file_id: member.file_id.clone(),
        revision_id: member.revision_id.clone(),
        payload_id: member.payload_id.clone(),
        reason: reason.strip_prefix(&prefix).unwrap_or(&reason).to_owned(),
    }
}
