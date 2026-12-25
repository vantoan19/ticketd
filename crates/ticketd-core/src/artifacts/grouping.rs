//! Reviewed grouping of older Files into Artifacts, and its undo.
//!
//! A proposal names exact File revisions and fingerprints what the person reviewed.
//! Confirming checks those fingerprints under the write lock. Undo removes only the
//! Artifacts that nothing has changed, linked, pinned, accepted or released since, and never touches
//! a File. [`sync`] carries both to other desktops.
//!
//! **A later slice that lets something else change or point at an Artifact must add it
//! to [`State`]**, or undo would remove it.

use std::collections::{BTreeMap, BTreeSet};

pub(crate) mod sync;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{
    Artifact, ArtifactSource, ArtifactType, ArtifactVersion, NewArtifactMember, Staged,
    TITLE_LIMIT, commit_members, insert_version, invalid, normalize_members, one_line,
    read_artifact, version_key,
};
use crate::{
    Error, RecordOrigin, Workspace, artifact_links, attachment_revisions, attachments,
    format::{ChangeToken::Moves, Storage, Table, named::Migration},
    provenance, write_scope,
};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "artifacts.groupings",
        requires: &["artifacts.revisions"],
        apply: |tx| {
            // `artifact_id` has no foreign key: the record outlives an undone Artifact.
            tx.execute_batch(
                "CREATE TABLE artifact_groupings (
                    id TEXT NOT NULL PRIMARY KEY,
                    origin TEXT NOT NULL
                );
                CREATE TABLE artifact_grouping_items (
                    grouping_id TEXT NOT NULL REFERENCES artifact_groupings(id) ON DELETE CASCADE,
                    artifact_id TEXT NOT NULL,
                    proposal_id TEXT NOT NULL,
                    title TEXT NOT NULL,
                    created_state TEXT NOT NULL,
                    undone_at TEXT,
                    PRIMARY KEY (grouping_id, artifact_id)
                );",
            )?;
            Ok(())
        },
        tables: &[
            Table::exported("artifact_groupings", "id, origin", Moves),
            Table::exported(
                "artifact_grouping_items",
                "grouping_id, artifact_id, proposal_id, title, created_state, undone_at",
                Moves,
            ),
        ],
    }],
};

/// Which owners' Files to look at.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ArtifactSuggestionScope {
    #[default]
    Workspace,
    Ticket(String),
    Plan(String),
    Project(String),
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactProposalOwner {
    /// `ticket`, `plan` or `document`.
    pub kind: String,
    pub id: String,
    pub label: String,
}

/// One File as it was when the proposal was made.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactProposalInput {
    pub file_id: String,
    /// Fingerprint of its revisions and links.
    pub snapshot: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactGroupingMember {
    pub name: String,
    pub role: String,
    pub file_id: String,
    pub revision_id: String,
}

/// One proposed handoff: its complete member set.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactProposalVersion {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_at: Option<String>,
    pub members: Vec<ArtifactGroupingMember>,
}

/// One proposed Artifact. A person may change the title, type, primary file, the
/// members and the order of the versions before confirming it.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactProposal {
    /// Stable for the same owner and Files.
    pub id: String,
    pub title: String,
    #[serde(rename = "type", default)]
    pub artifact_type: ArtifactType,
    pub primary: String,
    /// Why these Files were put together, or why they are uncertain.
    #[serde(default)]
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<ArtifactProposalOwner>,
    pub inputs: Vec<ArtifactProposalInput>,
    /// Oldest first. The last one becomes current.
    pub versions: Vec<ArtifactProposalVersion>,
}

/// A preview. Nothing was written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactSuggestions {
    pub proposals: Vec<ArtifactProposal>,
    /// Files that stay outside the Artifacts library unless a person moves one of these
    /// into `proposals`.
    pub uncertain: Vec<ArtifactProposal>,
}

/// The groups a person chose. It reads the output of `suggest`; `uncertain` is ignored.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ArtifactGroupingPlan {
    pub proposals: Vec<ArtifactProposal>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupStatus {
    Created,
    /// Nothing was made from this group.
    Refused,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfirmedGroup {
    pub proposal_id: String,
    pub title: String,
    pub status: GroupStatus,
    pub artifact_id: Option<String>,
    pub current_version_id: Option<String>,
    pub reason: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactGroupingResult {
    /// Absent when every group was refused.
    pub grouping_id: Option<String>,
    pub groups: Vec<ConfirmedGroup>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GroupedArtifact {
    pub artifact_id: String,
    pub title: String,
    pub undone_at: Option<String>,
    /// It was undone and its Artifact is here all the same: work done on it, or another
    /// confirmation of the same grouping, holds it.
    pub kept: bool,
}

/// One confirmed batch.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactGrouping {
    pub id: String,
    pub origin: RecordOrigin,
    pub artifacts: Vec<GroupedArtifact>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UndoStatus {
    Removed,
    AlreadyRemoved,
    /// Changed since it was grouped, so it stays.
    Kept,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UndoneArtifact {
    pub artifact_id: String,
    pub title: String,
    pub status: UndoStatus,
    pub reason: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactGroupingUndo {
    pub grouping_id: String,
    pub artifacts: Vec<UndoneArtifact>,
}

/// Everything about an Artifact that undo would lose.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct State {
    title: String,
    summary: Option<String>,
    artifact_type: ArtifactType,
    current_version_id: String,
    version_ids: BTreeSet<String>,
    tags: BTreeSet<String>,
    alternatives: BTreeSet<String>,
    /// Links and pins whose owner still exists.
    references: BTreeSet<(String, String, Option<String>, String)>,
    acceptances: BTreeSet<String>,
    contenders: BTreeSet<String>,
    #[serde(default)]
    releases: BTreeSet<String>,
    #[serde(default)]
    archived: bool,
    #[serde(default)]
    favorite: bool,
    /// Discussions on any version of it.
    #[serde(default)]
    discussions: BTreeSet<String>,
}

impl State {
    fn has_discussion(&self, id: &str) -> bool {
        self.discussions.contains(id)
    }
}

fn read_state(tx: &Connection, id: &str) -> Result<Option<State>, Error> {
    let exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM artifacts WHERE id=?1)",
        [id],
        |row| row.get(0),
    )?;
    if !exists {
        return Ok(None);
    }
    let artifact = read_artifact(tx, id, None)?;
    let ids = |sql: &str| -> Result<BTreeSet<String>, Error> {
        Ok(tx
            .prepare(sql)?
            .query_map([id], |row| row.get(0))?
            .collect::<Result<_, _>>()?)
    };
    Ok(Some(State {
        title: artifact.title,
        summary: artifact.summary,
        artifact_type: artifact.artifact_type,
        current_version_id: artifact.current_version_id,
        version_ids: ids("SELECT id FROM artifact_versions WHERE artifact_id=?1")?,
        tags: artifact.tags.into_iter().collect(),
        alternatives: ids("SELECT id FROM artifacts WHERE alternative_of_id=?1")?,
        references: artifact_links::references(tx, "artifact_id=?1", [id])?
            .into_iter()
            .map(|(_, reference)| {
                let owner = reference.owner;
                (
                    owner.kind,
                    owner.id,
                    reference.pinned_version_id,
                    reference.via,
                )
            })
            .collect(),
        acceptances: ids("SELECT a.id FROM artifact_acceptances a
             JOIN artifact_versions v ON v.id = a.version_id WHERE v.artifact_id=?1")?,
        contenders: ids("SELECT version_id FROM artifact_contenders WHERE artifact_id=?1")?,
        releases: ids("SELECT id FROM artifact_releases WHERE artifact_id=?1")?,
        archived: artifact.archived,
        favorite: artifact.favorite,
        discussions: ids(
            "SELECT id FROM discussions WHERE source_kind='artifact' AND source_id=?1",
        )?,
    }))
}

fn changes(created: &State, now: &State) -> Option<String> {
    let mut found = Vec::new();
    if !now.version_ids.is_subset(&created.version_ids) {
        found.push("a later version was saved");
    } else if now.current_version_id != created.current_version_id {
        found.push("its current version changed");
    }
    if now.title != created.title
        || now.summary != created.summary
        || now.artifact_type != created.artifact_type
        || now.tags != created.tags
    {
        found.push("its details or tags were edited");
    }
    if !now.alternatives.is_subset(&created.alternatives) {
        found.push("an alternative started from it");
    }
    if !now.references.is_subset(&created.references) {
        found.push("it was linked or pinned from other work");
    }
    if !now.acceptances.is_subset(&created.acceptances) {
        found.push("a version was accepted");
    }
    if !now.contenders.is_subset(&created.contenders) {
        found.push("its current version is unresolved");
    }
    if !now.discussions.is_subset(&created.discussions) {
        found.push("it was discussed");
    }
    if !now.releases.is_subset(&created.releases) {
        found.push("a version was released");
    }
    if now.archived != created.archived {
        found.push("it was archived or restored");
    }
    if now.favorite != created.favorite {
        found.push("it was marked as a favorite");
    }
    if found.is_empty() && now != created {
        found.push("it changed");
    }
    (!found.is_empty()).then(|| found.join("; "))
}

/// The fingerprint of one File: its revisions and everything that links to it.
pub(super) fn file_snapshot(tx: &Connection, file_id: &str) -> Result<String, Error> {
    let file = attachments::read_attachment(tx, file_id)?;
    let mut revisions: Vec<_> = attachment_revisions::history(tx, &file)?
        .into_iter()
        .map(|revision| {
            (
                revision.entry.id,
                revision.payload_id,
                revision.entry.filename,
                revision.entry.size_bytes,
                revision.entry.current,
            )
        })
        .collect();
    revisions.sort();
    let homes = crate::attachment_home::home_ctes();
    let strings = |sql: &str| -> Result<Vec<String>, Error> {
        Ok(tx
            .prepare(sql)?
            .query_map([file_id], |row| row.get(0))?
            .collect::<Result<_, _>>()?)
    };
    let links = (
        strings(
            "SELECT t.id FROM ticket_attachments a JOIN tickets t ON t.id=a.ticket_id
             WHERE a.attachment_id=?1 AND t.trashed=0 ORDER BY t.id",
        )?,
        strings("SELECT plan_id FROM plan_attachments WHERE attachment_id=?1 ORDER BY plan_id")?,
        strings(&format!(
            "WITH attachment_ids(id) AS (SELECT ?1), {homes}
             SELECT coalesce(ticket_id, document_id) FROM attachment_homes"
        ))?,
    );
    let bytes = serde_json::to_vec(&(
        &file.id,
        &file.locator,
        file.quarantined,
        file.purge_state == crate::AttachmentPurgeState::Retained,
        revisions,
        links,
    ))?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

fn already_grouped(tx: &Connection, file_id: &str) -> Result<bool, Error> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM artifact_members WHERE attachment_id=?1)",
        [file_id],
        |row| row.get(0),
    )?)
}

/// Why the reviewed input no longer holds, if it does not.
fn stale(tx: &Connection, proposal: &ArtifactProposal) -> Result<Option<String>, Error> {
    for input in &proposal.inputs {
        let id = &input.file_id;
        if already_grouped(tx, id)? {
            return Ok(Some(format!("File {id} is already in an Artifact")));
        }
        let unchanged = attachment_revisions::merge::ensure_unmerged(tx, id).is_ok()
            && file_snapshot(tx, id).is_ok_and(|snapshot| snapshot == input.snapshot);
        if !unchanged {
            return Ok(Some(format!(
                "File {id}, its revisions or its links changed since the preview; suggest again"
            )));
        }
    }
    Ok(None)
}

/// A group whose members are checked and whose bytes are read.
struct Ready {
    title: String,
    versions: Vec<(String, Vec<NewArtifactMember>, Vec<Staged>)>,
}

impl Workspace {
    fn ready_group(&self, proposal: &ArtifactProposal) -> Result<Ready, Error> {
        let title = one_line(&proposal.title, "the title", TITLE_LIMIT)?;
        let reviewed: BTreeSet<_> = proposal
            .inputs
            .iter()
            .map(|input| input.file_id.as_str())
            .collect();
        let used: BTreeSet<_> = proposal
            .versions
            .iter()
            .flat_map(|version| &version.members)
            .map(|member| member.file_id.as_str())
            .collect();
        if let Some(id) = used.difference(&reviewed).next() {
            return Err(invalid(format!(
                "File {id} is not among this group's reviewed inputs"
            )));
        }
        if let Some(last) = proposal.versions.last() {
            if !last.members.iter().any(|m| m.name == proposal.primary) {
                return Err(invalid(format!(
                    "the current version has no primary member '{}'",
                    proposal.primary
                )));
            }
        } else {
            return Err(invalid("add at least one version"));
        }
        let mut versions = Vec::with_capacity(proposal.versions.len());
        for version in &proposal.versions {
            let mut members: Vec<_> = version
                .members
                .iter()
                .map(|member| NewArtifactMember {
                    name: Some(member.name.clone()),
                    role: member.role.clone(),
                    source: ArtifactSource::File {
                        id: member.file_id.clone(),
                        revision: Some(member.revision_id.clone()),
                    },
                })
                .collect();
            // An earlier version may predate the primary file.
            let primary = [
                Some(&proposal.primary),
                members.first().and_then(|m| m.name.as_ref()),
            ]
            .into_iter()
            .flatten()
            .find(|name| members.iter().any(|m| m.name.as_ref() == Some(*name)))
            .cloned();
            let primary =
                normalize_members(&self.connection, &mut members, primary.as_deref(), None)?;
            let staged = version
                .members
                .iter()
                .map(|member| self.existing_member(&member.file_id, Some(&member.revision_id)))
                .collect::<Result<Vec<_>, _>>()?;
            versions.push((primary, members, staged));
        }
        Ok(Ready { title, versions })
    }

    /// Make one Artifact from each chosen group, in one write. A group whose reviewed
    /// Files or links changed is refused with its reason; the others are still made.
    pub fn confirm_artifact_groups(
        &mut self,
        request_id: &str,
        plan: ArtifactGroupingPlan,
        agent: Option<&str>,
    ) -> Result<ArtifactGroupingResult, Error> {
        if request_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        if plan.proposals.is_empty() {
            return Err(invalid("choose at least one proposal"));
        }
        let request = serde_json::to_string(&("group_artifacts", &plan.proposals, agent))?;
        let _files = self.attachment_backup_lock()?;
        if let Some(outcome) = write_scope::replay_outcome(&self.connection, request_id, &request)?
        {
            return Ok(outcome);
        }
        // Read every member's bytes before taking the write lock.
        let ready: Vec<_> = plan
            .proposals
            .iter()
            .map(|proposal| self.ready_group(proposal))
            .collect();
        let root = self.attachment_directory()?;
        self.publish(request_id, &request, |tx, published| {
            let origin = RecordOrigin::capture(tx, provenance::now(tx)?, agent, Some("Artifact"))?;
            let grouping_id = Uuid::new_v4().to_string();
            let mut recorded = false;
            let mut groups = Vec::with_capacity(plan.proposals.len());
            for (proposal, ready) in plan.proposals.iter().zip(&ready) {
                let mut group = ConfirmedGroup {
                    proposal_id: proposal.id.clone(),
                    title: proposal.title.clone(),
                    status: GroupStatus::Refused,
                    artifact_id: None,
                    current_version_id: None,
                    reason: stale(tx, proposal)?,
                };
                match ready {
                    Err(error) if group.reason.is_none() => group.reason = Some(error.to_string()),
                    Ok(ready) if group.reason.is_none() => {
                        let artifact =
                            create(tx, &root, proposal.artifact_type, ready, &origin, published)?;
                        if !recorded {
                            tx.execute(
                                "INSERT INTO artifact_groupings(id, origin) VALUES (?1, ?2)",
                                params![grouping_id, serde_json::to_string(&origin)?],
                            )?;
                            recorded = true;
                        }
                        let state = read_state(tx, &artifact.id)?;
                        tx.execute(
                            "INSERT INTO artifact_grouping_items(grouping_id, artifact_id, proposal_id, title, created_state)
                             VALUES (?1, ?2, ?3, ?4, ?5)",
                            params![
                                grouping_id,
                                artifact.id,
                                proposal.id,
                                artifact.title,
                                serde_json::to_string(&state)?
                            ],
                        )?;
                        group.status = GroupStatus::Created;
                        group.title = artifact.title;
                        group.current_version_id = Some(artifact.current_version_id);
                        group.artifact_id = Some(artifact.id);
                    }
                    _ => {}
                }
                groups.push(group);
            }
            Ok(ArtifactGroupingResult {
                grouping_id: recorded.then_some(grouping_id),
                groups,
            })
        })
    }

    /// Confirmed batches, newest first.
    pub fn artifact_groupings(&self) -> Result<Vec<ArtifactGrouping>, Error> {
        crate::read_scope::run(&self.connection, |tx| {
            let mut groupings = tx
                .prepare(
                    "SELECT id, origin FROM artifact_groupings
                     ORDER BY json_extract(origin, '$.created_at') DESC, rowid DESC",
                )?
                .query_map([], |row| {
                    Ok(ArtifactGrouping {
                        id: row.get(0)?,
                        origin: super::json_column(row, 1)?,
                        artifacts: Vec::new(),
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let mut items = tx.prepare(
                "SELECT artifact_id, title, undone_at,
                        undone_at IS NULL AND EXISTS(SELECT 1 FROM artifact_grouping_undos u
                            WHERE u.grouping_id = i.grouping_id AND u.artifact_id = i.artifact_id)
                 FROM artifact_grouping_items i WHERE grouping_id=?1 ORDER BY rowid",
            )?;
            for grouping in &mut groupings {
                grouping.artifacts = items
                    .query_map([&grouping.id], |row| {
                        Ok(GroupedArtifact {
                            artifact_id: row.get(0)?,
                            title: row.get(1)?,
                            undone_at: row.get(2)?,
                            kept: row.get(3)?,
                        })
                    })?
                    .collect::<Result<_, _>>()?;
            }
            Ok(groupings)
        })
    }

    /// Remove the Artifacts of a batch that nothing has changed, linked, pinned or accepted
    /// since. The others are kept and reported. No File, revision or link is touched.
    pub fn undo_artifact_grouping(
        &mut self,
        grouping_id: &str,
    ) -> Result<ArtifactGroupingUndo, Error> {
        write_scope::run(&self.connection, |tx| {
            let found: Option<String> = tx
                .query_row(
                    "SELECT origin FROM artifact_groupings WHERE id=?1",
                    [grouping_id],
                    |row| row.get(0),
                )
                .optional()?;
            if found.is_none() {
                return Err(invalid(format!(
                    "grouping '{grouping_id}' was not found; use artifact groupings to list them"
                )));
            }
            let items: Vec<(String, String)> = tx
                .prepare(
                    "SELECT artifact_id, title FROM artifact_grouping_items
                     WHERE grouping_id=?1 ORDER BY rowid",
                )?
                .query_map([grouping_id], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<Result<_, _>>()?;
            let now = provenance::now(tx)?;
            let origin = RecordOrigin::capture(tx, now.clone(), None, Some("Artifact"))?;
            // An alternative made by this same batch does not keep its source.
            let mut states = BTreeMap::new();
            for (artifact_id, _) in &items {
                states.insert(artifact_id.clone(), read_state(tx, artifact_id)?);
            }
            let mut artifacts = Vec::with_capacity(items.len());
            for (artifact_id, title) in items {
                let (status, reason) = match states.remove(&artifact_id).flatten() {
                    Some(current) => {
                        let writing = super::attempts::is_being_written(tx, &artifact_id)?
                            .then(|| "its next version is being written".to_owned());
                        let work = match writing {
                            Some(reason) => Some(reason),
                            None => sync::deliberate_work(tx, &artifact_id, grouping_id, &current)?,
                        };
                        match work {
                            Some(reason) => (UndoStatus::Kept, Some(reason)),
                            None => {
                                sync::record_undo(tx, &artifact_id, &now, &origin)?;
                                sync::reconcile(tx, &artifact_id)?;
                                (UndoStatus::Removed, None)
                            }
                        }
                    }
                    None => (UndoStatus::AlreadyRemoved, None),
                };
                artifacts.push(UndoneArtifact {
                    artifact_id,
                    title,
                    status,
                    reason,
                });
            }
            Ok(ArtifactGroupingUndo {
                grouping_id: grouping_id.to_owned(),
                artifacts,
            })
        })
    }
}

/// One Artifact with the group's versions in order, the last of them current.
fn create(
    tx: &Connection,
    root: &std::path::Path,
    artifact_type: ArtifactType,
    ready: &Ready,
    origin: &RecordOrigin,
    published: &mut Vec<std::path::PathBuf>,
) -> Result<Artifact, Error> {
    let mut versions: Vec<ArtifactVersion> = Vec::new();
    for (primary, members, staged) in &ready.versions {
        let members = commit_members(tx, root, members, staged, origin, published)?;
        let previous = versions.last().map(|version| version.id.clone());
        let version = ArtifactVersion {
            id: Uuid::new_v4().to_string(),
            number: versions.last().map_or(1, |version| version.number + 1),
            predecessor_id: previous.clone(),
            starting_version_id: previous,
            restored_from_id: None,
            note: None,
            origin: origin.clone(),
            primary: primary.clone(),
            members,
        };
        // A duplicate upload is not a second handoff.
        if versions
            .last()
            .is_none_or(|last| version_key(last) != version_key(&version))
        {
            versions.push(version);
        }
    }
    let artifact_id = sync::identify(&mut versions)?;
    // Grouped again after an undo: the removed Artifact returns under its own history.
    if sync::revive(tx, &artifact_id)? {
        tx.execute(
            "UPDATE artifacts SET title = ?2, type = ?3 WHERE id = ?1",
            params![artifact_id, ready.title, artifact_type.as_str()],
        )?;
        return read_artifact(tx, &artifact_id, None);
    }
    let current = versions
        .last()
        .cloned()
        .ok_or_else(|| invalid("add at least one version"))?;
    let artifact = Artifact {
        id: artifact_id,
        title: ready.title.clone(),
        summary: None,
        artifact_type,
        origin: origin.clone(),
        current_version_id: current.id.clone(),
        alternative_of: None,
        tags: Vec::new(),
        archived: false,
        favorite: false,
        unresolved: None,
        version: current,
    };
    // Its own INSERT: sibling slices edit `save_artifact`, so it stays untouched.
    tx.execute(
        "INSERT INTO artifacts(id, title, summary, type, origin, current_version_id)
         VALUES (?1, ?2, NULL, ?3, ?4, ?5)",
        params![
            artifact.id,
            artifact.title,
            artifact.artifact_type.as_str(),
            serde_json::to_string(&artifact.origin)?,
            artifact.current_version_id
        ],
    )?;
    for version in &versions {
        insert_version(tx, &artifact.id, version)?;
    }
    Ok(artifact)
}
