//! What a person can put into a Chat draft from Artifact discussions: exact references
//! and the comments on them. Reading it starts nothing and sends nothing. What a
//! reference shows of its File is decided here, so a File that cannot be opened on this
//! computer gives the draft its comments and no part of its contents.

use std::collections::HashMap;

use serde::Serialize;

use super::{AnchorState, Discussion, DiscussionSourceKind, FileLocator};
use crate::artifacts::{ArtifactVersion, read_artifact, read_version};
use crate::{ArtifactPin, ArtifactType, Error, Workspace};

/// The most discussions offered beside the one the person is on.
const RELATED: usize = 19;
/// The comments of one reference; the newest are kept.
const COMMENTS: u32 = 30;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactFeedbackComment {
    /// The Agent that wrote it; none means the person.
    pub agent: Option<String>,
    pub body: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// One discussion as a draft refers to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactFeedback {
    /// None for a whole version, which no discussion is behind.
    pub discussion_id: Option<String>,
    pub artifact_id: String,
    pub version_id: String,
    pub title: String,
    pub artifact_type: ArtifactType,
    pub number: u32,
    /// Who saved this version, or the computer it was saved on: set only where another
    /// version carries the same number, so the two cannot be mistaken.
    pub saved_by: Option<String>,
    /// The File in the version, by name.
    pub member: String,
    pub primary: bool,
    /// Where in the File; none where the File cannot be opened here.
    pub locator: Option<FileLocator>,
    pub available: bool,
    pub comments: Vec<ArtifactFeedbackComment>,
    /// The pinned link to the version.
    pub link: String,
}

impl Workspace {
    /// The discussion the person is on, followed by the other open Artifact discussions:
    /// those of the same Artifact first, then the rest, newest first. A discussion whose
    /// Artifact or version is not here is left out.
    pub fn artifact_feedback(&self, discussion_id: &str) -> Result<Vec<ArtifactFeedback>, Error> {
        self.read(|workspace| {
            let chosen = workspace.discussion(discussion_id, 1, 0)?.discussion;
            if chosen.source.kind != DiscussionSourceKind::Artifact {
                return Err(Error::FileLocation("this discussion is not on an Artifact"));
            }
            let mut found: Vec<ArtifactFeedback> = Vec::new();
            found.extend(workspace.feedback_of(&chosen)?);
            found.extend(workspace.related_feedback(discussion_id, &chosen.source.id)?);
            Ok(found)
        })
    }

    /// One whole version as a reference with nothing said about it, then the open
    /// discussions on Artifacts that can go with it.
    pub fn artifact_version_feedback(
        &self,
        artifact_id: &str,
        version_id: &str,
    ) -> Result<Vec<ArtifactFeedback>, Error> {
        self.read(|workspace| {
            let artifact = read_artifact(&workspace.connection, artifact_id, None)?;
            let version = read_version(&workspace.connection, artifact_id, version_id)?;
            let mut found = vec![ArtifactFeedback {
                discussion_id: None,
                artifact_id: artifact_id.to_owned(),
                version_id: version_id.to_owned(),
                title: artifact.title,
                artifact_type: artifact.artifact_type,
                number: version.number,
                saved_by: workspace.told_apart(artifact_id, &version)?,
                primary: true,
                member: version.primary.clone(),
                locator: Some(FileLocator::Whole),
                available: true,
                comments: Vec::new(),
                link: workspace
                    .artifact_uri(artifact_id, &ArtifactPin::Version(version_id.to_owned()))?,
            }];
            found.extend(workspace.related_feedback("", artifact_id)?);
            Ok(found)
        })
    }

    /// The other open discussions on Artifacts, those on `artifact_id` first.
    fn related_feedback(
        &self,
        except: &str,
        artifact_id: &str,
    ) -> Result<Vec<ArtifactFeedback>, Error> {
        let mut statement = self.connection.prepare_cached(
            "SELECT id FROM discussions
                 WHERE source_kind = 'artifact' AND resolved_at IS NULL AND id != ?1
                 ORDER BY source_id != ?2, updated_at DESC, id",
        )?;
        let others: Vec<String> = statement
            .query_map([except, artifact_id], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        let mut artifacts_cache: HashMap<String, crate::artifacts::Artifact> = HashMap::new();
        let mut versions_cache: HashMap<(String, String), ArtifactVersion> = HashMap::new();
        let mut shared_cache: HashMap<(String, u32), bool> = HashMap::new();
        let mut found = Vec::new();
        for id in others {
            if found.len() == RELATED {
                break;
            }
            let discussion = self.discussion(&id, 1, 0)?.discussion;
            found.extend(self.feedback_of_cached(
                &discussion,
                &mut artifacts_cache,
                &mut versions_cache,
                &mut shared_cache,
            )?);
        }
        Ok(found)
    }

    /// Who saved a version, where another has the same number.
    fn told_apart(
        &self,
        artifact_id: &str,
        version: &ArtifactVersion,
    ) -> Result<Option<String>, Error> {
        let mut cache = HashMap::new();
        self.told_apart_cached(artifact_id, version, &mut cache)
    }

    fn told_apart_cached(
        &self,
        artifact_id: &str,
        version: &ArtifactVersion,
        cache: &mut HashMap<(String, u32), bool>,
    ) -> Result<Option<String>, Error> {
        let key = (artifact_id.to_owned(), version.number);
        let shared = match cache.get(&key) {
            Some(known) => *known,
            None => {
                let shared: bool = self
                    .connection
                    .prepare_cached(
                        "SELECT COUNT(*) > 1 FROM artifact_versions WHERE artifact_id = ?1 AND number = ?2",
                    )?
                    .query_row(rusqlite::params![artifact_id, version.number], |row| {
                        row.get(0)
                    })?;
                cache.insert(key, shared);
                shared
            }
        };
        Ok(shared.then(|| {
            version
                .origin
                .agent()
                .or_else(|| version.origin.device_label.clone())
                .unwrap_or_else(|| "You".to_owned())
        }))
    }

    fn feedback_of(&self, discussion: &Discussion) -> Result<Option<ArtifactFeedback>, Error> {
        let mut artifacts_cache = HashMap::new();
        let mut versions_cache = HashMap::new();
        let mut shared_cache = HashMap::new();
        self.feedback_of_cached(
            discussion,
            &mut artifacts_cache,
            &mut versions_cache,
            &mut shared_cache,
        )
    }

    fn feedback_of_cached(
        &self,
        discussion: &Discussion,
        artifacts_cache: &mut HashMap<String, crate::artifacts::Artifact>,
        versions_cache: &mut HashMap<(String, String), ArtifactVersion>,
        shared_cache: &mut HashMap<(String, u32), bool>,
    ) -> Result<Option<ArtifactFeedback>, Error> {
        let Some(file) = &discussion.file else {
            return Ok(None);
        };
        let Some(spot) = &file.pinned.artifact else {
            return Ok(None);
        };
        if file.version_number.is_none() {
            return Ok(None);
        }
        let artifact_id = &discussion.source.id;
        if !artifacts_cache.contains_key(artifact_id) {
            artifacts_cache.insert(
                artifact_id.clone(),
                read_artifact(&self.connection, artifact_id, None)?,
            );
        }
        let artifact = artifacts_cache
            .get(artifact_id)
            .ok_or_else(|| Error::Artifact(format!("no Artifact '{artifact_id}'")))?;
        let version_key = (artifact_id.clone(), spot.version_id.clone());
        if !versions_cache.contains_key(&version_key) {
            versions_cache.insert(
                version_key.clone(),
                read_version(&self.connection, artifact_id, &spot.version_id)?,
            );
        }
        let version = versions_cache
            .get(&version_key)
            .ok_or_else(|| Error::Artifact(format!("no version '{}'", spot.version_id)))?;
        let saved_by = self.told_apart_cached(artifact_id, version, shared_cache)?;
        let available = discussion.anchor_state != AnchorState::Unavailable;
        let count = discussion.entry_count;
        let entries = super::entries(
            &self.connection,
            &discussion.id,
            COMMENTS,
            count.saturating_sub(COMMENTS),
        )?;
        Ok(Some(ArtifactFeedback {
            discussion_id: Some(discussion.id.clone()),
            artifact_id: artifact_id.clone(),
            version_id: spot.version_id.clone(),
            title: artifact.title.clone(),
            artifact_type: artifact.artifact_type,
            number: version.number,
            saved_by,
            primary: version.primary == spot.member,
            member: spot.member.clone(),
            locator: available.then(|| file.pinned.locator.clone()),
            available,
            comments: entries
                .into_iter()
                .map(|entry| ArtifactFeedbackComment {
                    agent: entry.editing_agent,
                    body: entry.body,
                })
                .collect(),
            link: self.artifact_uri(artifact_id, &ArtifactPin::Version(spot.version_id.clone()))?,
        }))
    }
}
