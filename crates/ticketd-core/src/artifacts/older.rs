//! "Review older files": the grouping preview as a person reviews it. Each proposal is
//! laid out as the Files it adds, oldest first, which the person may drop, reorder or add to.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::{
    ArtifactType,
    grouping::{
        ArtifactGrouping, ArtifactGroupingMember, ArtifactGroupingPlan, ArtifactProposal,
        ArtifactProposalVersion, ArtifactSuggestionScope,
    },
    invalid, suggest,
};
use crate::{Error, Workspace};

/// One saved File of a proposal: what it adds or replaces in the version it makes.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactOlderStep {
    pub member: ArtifactGroupingMember,
    /// The name the File had then.
    pub filename: String,
}

/// One proposal to review.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactOlderGroup {
    pub proposal: ArtifactProposal,
    /// Oldest first.
    pub steps: Vec<ArtifactOlderStep>,
    /// Files of the same owner that stay out unless the person adds them.
    pub uncertain: Vec<ArtifactOlderExtra>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactOlderExtra {
    pub proposal: ArtifactProposal,
    pub steps: Vec<ArtifactOlderStep>,
}

/// What there is to review, and what was grouped before and can still be undone.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactOlderFiles {
    pub groups: Vec<ArtifactOlderGroup>,
    pub groupings: Vec<ArtifactGrouping>,
}

/// The counts beside "Review older files".
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ArtifactOlderCount {
    /// Files that the proposals would group.
    pub files: u32,
    /// Grouped Artifacts that have not been undone.
    pub grouped: u32,
}

/// A group as the person left it.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ArtifactOlderChoice {
    pub proposal: ArtifactProposal,
    pub title: String,
    pub artifact_type: ArtifactType,
    /// The chosen Files, oldest first. The last one makes the current version.
    pub steps: Vec<ArtifactOlderStep>,
    /// The uncertain Files the person added, as they were reviewed.
    pub added: Vec<ArtifactProposal>,
}

fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default()
}

fn steps(tx: &Connection, proposal: &ArtifactProposal) -> Result<Vec<ArtifactOlderStep>, Error> {
    let mut names = BTreeMap::<(String, String), String>::new();
    if !proposal.inputs.is_empty() {
        let ids_json = serde_json::to_string(
            &proposal
                .inputs
                .iter()
                .map(|input| input.file_id.as_str())
                .collect::<Vec<_>>(),
        )?;
        let mut stmt = tx.prepare_cached(
            "SELECT attachment_id, id, filename FROM attachment_revisions
             WHERE attachment_id IN (SELECT value FROM json_each(?1))",
        )?;
        let mut has_revisions = std::collections::HashSet::new();
        for row in stmt.query_map([&ids_json], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })? {
            let (attachment_id, revision_id, filename) = row?;
            has_revisions.insert(attachment_id.clone());
            names.insert((attachment_id, revision_id), filename);
        }
        drop(stmt);
        // Legacy local files without revision rows use their own original_filename.
        let legacy_ids: Vec<&str> = proposal
            .inputs
            .iter()
            .map(|input| input.file_id.as_str())
            .filter(|id| !has_revisions.contains(*id))
            .collect();
        if !legacy_ids.is_empty() {
            let legacy_json = serde_json::to_string(&legacy_ids)?;
            let mut stmt = tx.prepare_cached(
                "SELECT id, original_filename FROM attachments
                 WHERE kind = 'local_snapshot' AND id IN (SELECT value FROM json_each(?1))",
            )?;
            for row in stmt.query_map([&legacy_json], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })? {
                let (id, filename) = row?;
                names.insert((id.clone(), id), filename);
            }
        }
    }
    let mut before: &[ArtifactGroupingMember] = &[];
    let mut steps = Vec::with_capacity(proposal.versions.len());
    for version in &proposal.versions {
        if let Some(member) = version
            .members
            .iter()
            .find(|member| !before.contains(member))
        {
            let filename = names
                .get(&(member.file_id.clone(), member.revision_id.clone()))
                .unwrap_or(&member.name)
                .clone();
            steps.push(ArtifactOlderStep {
                member: member.clone(),
                filename,
            });
        }
        before = &version.members;
    }
    Ok(steps)
}

impl ArtifactOlderChoice {
    /// The proposal to confirm: each chosen File makes one version, which holds the
    /// newest chosen File of every member so far.
    fn into_proposal(self) -> Result<ArtifactProposal, Error> {
        let mut proposal = self.proposal;
        let added: BTreeSet<String> = self
            .added
            .iter()
            .flat_map(|extra| &extra.inputs)
            .map(|input| input.file_id.clone())
            .collect();
        proposal
            .inputs
            .extend(self.added.into_iter().flat_map(|extra| extra.inputs));
        // A File the person added continues the member of the same format, if there is one.
        let names: Vec<String> = proposal
            .versions
            .last()
            .map(|version| version.members.iter().map(|m| m.name.clone()).collect())
            .unwrap_or_default();
        let mut latest = Vec::<ArtifactGroupingMember>::new();
        let mut versions = Vec::with_capacity(self.steps.len());
        for step in self.steps {
            let mut member = step.member;
            if added.contains(&member.file_id)
                && let Some(name) = names
                    .iter()
                    .find(|name| extension(name) == extension(&member.name))
            {
                member.name.clone_from(name);
            }
            match latest.iter_mut().find(|held| held.name == member.name) {
                Some(held) => *held = member,
                None => latest.push(member),
            }
            versions.push(ArtifactProposalVersion {
                saved_at: None,
                members: latest.clone(),
            });
        }
        let Some(current) = latest.first() else {
            return Err(invalid("choose at least one File"));
        };
        if !latest.iter().any(|member| member.name == proposal.primary) {
            proposal.primary.clone_from(&current.name);
        }
        let used: BTreeSet<&str> = versions
            .iter()
            .flat_map(|version| &version.members)
            .map(|member| member.file_id.as_str())
            .collect();
        proposal
            .inputs
            .retain(|input| used.contains(input.file_id.as_str()));
        proposal.versions = versions;
        proposal.title = self.title;
        proposal.artifact_type = self.artifact_type;
        Ok(proposal)
    }
}

impl ArtifactGroupingPlan {
    /// The groups a person reviewed and adjusted.
    pub fn reviewed(choices: Vec<ArtifactOlderChoice>) -> Result<Self, Error> {
        Ok(Self {
            proposals: choices
                .into_iter()
                .map(ArtifactOlderChoice::into_proposal)
                .collect::<Result<_, _>>()?,
        })
    }
}

impl Workspace {
    /// Cheap enough to show beside the library: no File contents are read.
    pub fn artifact_older_count(&self) -> Result<ArtifactOlderCount, Error> {
        crate::read_scope::run(&self.connection, |tx| {
            let grouped: u32 = tx.query_row(
                "SELECT COUNT(*) FROM artifact_grouping_items i
                 WHERE i.undone_at IS NULL AND EXISTS(
                     SELECT 1 FROM artifacts a WHERE a.id = i.artifact_id)
                   AND NOT EXISTS(SELECT 1 FROM artifact_grouping_undos u
                     WHERE u.grouping_id = i.grouping_id AND u.artifact_id = i.artifact_id)",
                [],
                |row| row.get(0),
            )?;
            Ok(ArtifactOlderCount {
                files: u32::try_from(suggest::proposed_files(tx)?).unwrap_or(u32::MAX),
                grouped,
            })
        })
    }

    /// Everything the review dialog shows. Writes nothing.
    pub fn artifact_older_files(&self) -> Result<ArtifactOlderFiles, Error> {
        let suggestions = self.suggest_artifact_groups(&ArtifactSuggestionScope::Workspace)?;
        let groups = crate::read_scope::run(&self.connection, |tx| {
            let uncertain = suggestions.uncertain;
            suggestions
                .proposals
                .into_iter()
                .map(|proposal| {
                    Ok(ArtifactOlderGroup {
                        steps: steps(tx, &proposal)?,
                        uncertain: uncertain
                            .iter()
                            .filter(|extra| extra.owner.is_some() && extra.owner == proposal.owner)
                            .map(|extra| {
                                Ok(ArtifactOlderExtra {
                                    steps: steps(tx, extra)?,
                                    proposal: extra.clone(),
                                })
                            })
                            .collect::<Result<_, Error>>()?,
                        proposal,
                    })
                })
                .collect::<Result<Vec<_>, Error>>()
        })?;
        Ok(ArtifactOlderFiles {
            groups,
            groupings: self.artifact_groupings()?,
        })
    }
}
