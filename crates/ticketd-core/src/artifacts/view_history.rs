//! The history of one Artifact as someone choosing a version reads it: who saved each
//! version, who approved it, which ones wait for a choice and which are saved drafts.

use std::collections::{BTreeSet, HashMap, HashSet};

use rusqlite::Connection;
use serde::Serialize;

use crate::{
    Artifact, ArtifactHistoryEntry, ArtifactSource, ArtifactStart, Error, NewArtifact,
    NewArtifactMember, Workspace, artifact_heads,
};

/// Who approved exactly one version, and when.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactViewAcceptance {
    /// Absent for the person.
    pub by: Option<String>,
    pub at: String,
}

/// One version of an Artifact, as a list to open from.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactViewVersion {
    pub id: String,
    /// A display label; offline saves can share one.
    pub number: u32,
    pub current: bool,
    pub saved_at: String,
    /// Absent for the person.
    pub saved_by: Option<String>,
    /// The computer it was saved on, when that computer had a name.
    pub device: Option<String>,
    pub note: Option<String>,
    /// The number of the earlier version this one brought back.
    pub restored_from: Option<u32>,
    /// Oldest first.
    pub approvals: Vec<ArtifactViewAcceptance>,
    /// Cleanup released this version's contents.
    pub removed: bool,
    /// Competes to be current until the person chooses.
    pub contender: bool,
    /// What the competing versions started from.
    pub shared_base: bool,
    /// Set for the person's own save that a newer version overtook and that was not
    /// applied since: the number of the version it started from.
    pub draft_base: Option<u32>,
    /// On current only: the versions the person's choice passed over.
    pub passed_over: Vec<String>,
}

fn ids(connection: &Connection, sql: &str, id: &str) -> Result<HashSet<String>, Error> {
    Ok(connection
        .prepare_cached(sql)?
        .query_map([id], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

impl Workspace {
    /// The newest version waiting for a choice, when any is.
    pub(super) fn newest_contender(&self, id: &str) -> Result<Option<String>, Error> {
        let has_contenders: bool = self
            .connection
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM artifact_contenders WHERE artifact_id = ?1)",
            )?
            .query_row([id], |row| row.get(0))?;
        if !has_contenders {
            return Ok(None);
        }
        Ok(self
            .artifact_view_versions(id)?
            .into_iter()
            .find(|version| version.contender)
            .map(|version| version.id))
    }

    /// Every version, newest first.
    pub fn artifact_view_versions(&self, id: &str) -> Result<Vec<ArtifactViewVersion>, Error> {
        let entries = self.artifact_history(id)?;
        let (waiting, resting, kept_aside, followed, passed_over) =
            crate::read_scope::run(&self.connection, |tx| {
                let heads = artifact_heads::heads(tx, id)?;
                let kept_aside = ids(
                    tx,
                    "SELECT version_id FROM artifact_kept_aside WHERE artifact_id=?1",
                    id,
                )?;
                // Drafts that were applied here or saved as an alternative.
                let followed = ids(
                    tx,
                    "SELECT COALESCE(v.restored_from_id, v.starting_version_id)
                     FROM artifact_versions v
                     JOIN artifact_versions source
                       ON source.id = COALESCE(v.restored_from_id, v.starting_version_id)
                     WHERE source.artifact_id=?1
                       AND (v.restored_from_id IS NOT NULL OR v.predecessor_id IS NULL)",
                    id,
                )?;
                let passed_over: BTreeSet<String> = artifact_heads::choices(tx, id)?
                    .into_iter()
                    .filter(|choice| choice.chosen == heads.resting)
                    .flat_map(|choice| choice.contenders)
                    .filter(|version| *version != heads.resting)
                    .collect();
                Ok((
                    heads.contenders,
                    heads.resting,
                    kept_aside,
                    followed,
                    passed_over,
                ))
            })?;
        let by_id: HashMap<&str, &ArtifactHistoryEntry> = entries
            .iter()
            .map(|entry| (entry.id.as_str(), entry))
            .collect();
        let number_of = |id: &Option<String>| {
            id.as_deref()
                .and_then(|id| by_id.get(id))
                .map(|entry| entry.number)
        };
        let versions = entries.iter().rev().map(|entry| {
            let saved_by = entry.origin.agent();
            let draft = saved_by.is_none()
                && kept_aside.contains(&entry.id)
                && !followed.contains(&entry.id);
            // A version that applied a draft carries the draft's note, not "restored".
            let applied = entry
                .restored_from_id
                .as_deref()
                .filter(|source| kept_aside.contains(*source))
                .and_then(|source| by_id.get(source));
            ArtifactViewVersion {
                id: entry.id.clone(),
                number: entry.number,
                current: entry.current,
                saved_at: entry.origin.created_at.clone(),
                saved_by,
                device: entry.origin.device_label.clone(),
                note: entry
                    .note
                    .clone()
                    .or_else(|| applied.and_then(|draft| draft.note.clone())),
                restored_from: if applied.is_some() {
                    None
                } else {
                    number_of(&entry.restored_from_id)
                },
                approvals: entry
                    .acceptances
                    .iter()
                    .map(|accepted| ArtifactViewAcceptance {
                        by: Some(accepted.by.clone()).filter(|by| by != "Person"),
                        at: accepted.at.clone(),
                    })
                    .collect(),
                removed: entry.released.is_some(),
                contender: waiting.contains(&entry.id),
                shared_base: !waiting.is_empty() && entry.id == resting,
                draft_base: number_of(&entry.predecessor_id).filter(|_| draft),
                passed_over: if entry.current {
                    passed_over.iter().cloned().collect()
                } else {
                    Vec::new()
                },
            }
        });
        Ok(versions.collect())
    }

    /// Continue one version, usually a saved draft, as an Artifact of its own. The
    /// Artifact it came from is unchanged.
    pub fn save_artifact_alternative(
        &mut self,
        request_id: &str,
        id: &str,
        version_id: &str,
        title: &str,
    ) -> Result<Artifact, Error> {
        let source = self.artifact(id, Some(version_id))?;
        let members = source
            .version
            .members
            .iter()
            .map(|member| NewArtifactMember {
                name: Some(member.name.clone()),
                role: member.role.clone(),
                source: ArtifactSource::Member(member.name.clone()),
            })
            .collect();
        self.save_artifact(
            request_id,
            NewArtifact {
                title: title.to_owned(),
                summary: source.summary,
                artifact_type: source.artifact_type,
                members,
                primary: Some(source.version.primary),
                agent: None,
                alternative_of: Some(ArtifactStart {
                    artifact_id: id.to_owned(),
                    version_id: version_id.to_owned(),
                }),
                note: source.version.note,
            },
        )
    }
}
