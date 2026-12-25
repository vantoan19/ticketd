//! What a viewer needs to show and continue one Artifact: one version with its Files,
//! where each File's exact bytes can be previewed, and the records that link to it.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::{
    Artifact, ArtifactLookup, ArtifactMatchKind, ArtifactRevision, ArtifactSave, ArtifactSource,
    ArtifactType, AttachmentHome, ChatArtifactFile, ChatLinkKind, Error, NewArtifactMember,
    Workspace,
    artifact_links::{ArtifactReference, ArtifactTarget},
};

use super::suggest;

/// One File of the shown version.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactViewFile {
    pub name: String,
    pub role: String,
    pub primary: bool,
    pub file_id: String,
    pub filename: String,
    #[cfg_attr(feature = "desktop-bindings", ts(type = "number"))]
    pub size_bytes: u64,
    /// Names the exact stored bytes.
    pub locator: String,
    /// `file~revision`, which the File previews open; absent when no revision still
    /// names these bytes.
    pub target: Option<String>,
    /// Why these bytes cannot be read now.
    pub missing: Option<String>,
}

/// A record that links to the Artifact.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactViewLink {
    /// `ticket`, `plan` or `document`.
    #[cfg_attr(
        feature = "desktop-bindings",
        ts(type = "\"ticket\" | \"plan\" | \"document\"")
    )]
    pub kind: String,
    /// The ticket reference, Plan ID or Document ID.
    pub record: String,
    /// The ticket reference, Plan name or Document title.
    pub label: String,
    /// The version the link pins; absent when it follows current.
    pub pinned: Option<ArtifactViewPin>,
    /// Added as a link, so it can be removed here. A link written in the record's text
    /// is removed by editing the text.
    pub removable: bool,
}

/// The version a link pins.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactViewPin {
    pub version_id: String,
    pub number: u32,
}

/// The most recently approved version.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactViewApproval {
    pub version_id: String,
    pub number: u32,
}

/// An Artifact opened at its current or at one exact version.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactView {
    pub id: String,
    pub title: String,
    pub summary: Option<String>,
    pub artifact_type: ArtifactType,
    pub tags: Vec<String>,
    /// Who created the Artifact; absent for the person.
    pub created_by: Option<String>,
    /// When the current version was saved.
    pub updated_at: String,
    pub current_version_id: String,
    pub current_number: u32,
    /// The number the next saved version gets; attempts hold theirs.
    pub next_number: u32,
    pub version_id: String,
    pub number: u32,
    pub approved: Option<ArtifactViewApproval>,
    /// Offline saves compete for current.
    pub unresolved: bool,
    pub favorite: bool,
    pub archived: bool,
    pub files: Vec<ArtifactViewFile>,
    pub links: Vec<ArtifactViewLink>,
    /// The Chat on this computer the shown version came from.
    pub chat: Option<crate::ArtifactOriginChat>,
}

/// A related Artifact that a File could continue.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactContinuation {
    pub artifact_id: String,
    pub title: String,
    pub artifact_type: ArtifactType,
    pub current_version_id: String,
}

/// What saving one File or path as an Artifact can do.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactSaveOptions {
    pub filename: String,
    pub suggested_type: ArtifactType,
    /// The ticket reference or Document title that holds the File.
    pub owner: Option<String>,
    pub continuations: Vec<ArtifactContinuation>,
    /// Records the new Artifact can be linked to: the Chat's tickets and Plans.
    pub links: Vec<ArtifactSaveLink>,
}

/// A record offered as the place to link a newly saved Artifact.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactSaveLink {
    #[cfg_attr(feature = "desktop-bindings", ts(type = "\"ticket\" | \"plan\""))]
    pub kind: String,
    /// The ticket reference or Plan ID.
    pub record: String,
    pub label: String,
}

impl ArtifactType {
    /// The type a File's name suggests. The person can correct it.
    pub fn suggest(filename: &str) -> Self {
        suggest::type_of(filename)
    }
}

/// The revision that still names these exact bytes. A File without revision rows is its
/// own single revision.
pub(crate) fn member_target(
    connection: &Connection,
    file_id: &str,
    payload_id: &str,
    revision_id: &str,
) -> Result<Option<String>, Error> {
    let found: Option<String> = connection
        .query_row(
            "SELECT id FROM attachment_revisions WHERE attachment_id=?1 AND payload_id=?2
             ORDER BY id=?3 DESC, saved_at DESC LIMIT 1",
            params![file_id, payload_id, revision_id],
            |row| row.get(0),
        )
        .optional()?;
    let revision = match found {
        Some(revision) => Some(revision),
        None if payload_id == file_id => Some(file_id.to_owned()),
        None => None,
    };
    Ok(revision.map(|revision| format!("{file_id}~{revision}")))
}

fn link_label(connection: &Connection, kind: &str, record: &str) -> Result<Option<String>, Error> {
    let sql = match kind {
        "plan" => "SELECT name FROM plans WHERE id=?1",
        "document" => "SELECT title FROM documents WHERE id=?1",
        _ => return Ok(Some(record.to_owned())),
    };
    Ok(connection
        .query_row(sql, [record], |row| row.get(0))
        .optional()?)
}

impl Workspace {
    /// Open the current version, or exactly the one asked for. While offline saves
    /// compete there is no current version, so the newest of them opens.
    pub fn artifact_view(&self, id: &str, version: Option<&str>) -> Result<ArtifactView, Error> {
        let waiting = match version {
            None => self.newest_contender(id)?,
            Some(_) => None,
        };
        let version = version.or(waiting.as_deref());
        let review = self.artifact_review(id, version)?;
        let Artifact {
            id,
            title,
            summary,
            artifact_type,
            origin,
            current_version_id,
            tags,
            unresolved,
            favorite,
            archived,
            version,
            ..
        } = review.artifact;
        let current = if version.id == current_version_id {
            version.clone()
        } else {
            self.artifact(&id, Some(&current_version_id))?.version
        };
        let files = version
            .members
            .iter()
            .map(|member| {
                Ok(ArtifactViewFile {
                    name: member.name.clone(),
                    role: member.role.clone(),
                    primary: member.name == version.primary,
                    file_id: member.file_id.clone(),
                    filename: member.filename.clone(),
                    size_bytes: member.size_bytes,
                    locator: super::locator(&member.file_id, &member.payload_id, &member.filename),
                    target: member_target(
                        &self.connection,
                        &member.file_id,
                        &member.payload_id,
                        &member.revision_id,
                    )?,
                    missing: review
                        .missing
                        .iter()
                        .find(|missing| missing.name == member.name)
                        .map(|missing| missing.reason.clone()),
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let mut links: Vec<ArtifactViewLink> = Vec::new();
        for ArtifactReference {
            owner,
            via,
            pinned_version_id,
            target,
            ..
        } in self.artifact_references(&id)?
        {
            let kind = match owner.kind.as_str() {
                "ticket" | "plan" | "document" => owner.kind.as_str(),
                _ => continue,
            };
            let pinned = pinned_version_id.and_then(|version_id| match target {
                ArtifactTarget::Version { number, .. }
                | ArtifactTarget::Released { number, .. } => {
                    Some(ArtifactViewPin { version_id, number })
                }
                ArtifactTarget::Unresolved { .. } | ArtifactTarget::Missing => None,
            });
            let removable = via == "link";
            if let Some(link) = links.iter_mut().find(|link| {
                link.kind == kind && link.record == owner.record && link.pinned == pinned
            }) {
                link.removable |= removable;
                continue;
            }
            if let Some(label) = link_label(&self.connection, kind, &owner.record)? {
                links.push(ArtifactViewLink {
                    kind: kind.to_owned(),
                    record: owner.record,
                    label,
                    pinned,
                    removable,
                });
            }
        }
        let chat = self.artifact_origin_chat(&version.id)?;
        Ok(ArtifactView {
            chat,
            next_number: super::next_number(&self.connection, &id, current.number)?,
            id,
            title,
            summary,
            artifact_type,
            tags,
            created_by: origin.agent(),
            updated_at: current.origin.created_at,
            current_number: current.number,
            current_version_id,
            version_id: version.id,
            number: version.number,
            approved: review.latest_accepted.map(|accepted| ArtifactViewApproval {
                version_id: accepted.version_id,
                number: accepted.version_number,
            }),
            unresolved: unresolved.is_some(),
            favorite,
            archived,
            files,
            links,
        })
    }

    /// The suggested type, the holder and the related Artifacts of a managed File.
    pub fn artifact_save_options(&self, file_id: &str) -> Result<ArtifactSaveOptions, Error> {
        let file = self.attachment(file_id)?;
        let filename = file.original_filename;
        let home = self.attachment_home(file_id)?;
        let mut lookup = ArtifactLookup {
            targets: Vec::new(),
            ticket: None,
            plan: None,
            document: None,
            query: None,
            artifact_type: None,
        };
        let owner = match home {
            Some(AttachmentHome::Ticket { reference, .. }) => {
                lookup.ticket = Some(reference.clone());
                Some(reference)
            }
            Some(AttachmentHome::Document { id, title, .. }) => {
                lookup.document = Some(id);
                Some(title)
            }
            None => None,
        };
        let continuations = if owner.is_some() {
            self.direct_continuations(&lookup)?
        } else {
            Vec::new()
        };
        Ok(ArtifactSaveOptions {
            suggested_type: ArtifactType::suggest(&filename),
            filename,
            owner,
            continuations,
            links: Vec::new(),
        })
    }

    /// The same choices for a private Chat file: related Artifacts are the ones directly
    /// linked to the Chat's ticket or Plan, and those records can take the new one.
    pub fn chat_artifact_save_options(
        &self,
        chat_id: &str,
        file: &ChatArtifactFile,
    ) -> Result<ArtifactSaveOptions, Error> {
        let copy = self.chat_file_copy(chat_id, file)?;
        let mut links = Vec::new();
        for record in self.chat_linked_records(chat_id)? {
            if record.trashed {
                continue;
            }
            let (kind, key) = match (record.kind, record.reference) {
                (ChatLinkKind::Ticket, Some(reference)) => ("ticket", reference),
                (ChatLinkKind::Plan, _) => ("plan", record.id),
                _ => continue,
            };
            links.push(ArtifactSaveLink {
                kind: kind.to_owned(),
                label: if kind == "ticket" {
                    key.clone()
                } else {
                    record.title
                },
                record: key,
            });
        }
        let mut owner = None;
        let mut continuations = Vec::new();
        for link in &links {
            let mut lookup = ArtifactLookup {
                targets: Vec::new(),
                ticket: None,
                plan: None,
                document: None,
                query: None,
                artifact_type: None,
            };
            match link.kind.as_str() {
                "ticket" => lookup.ticket = Some(link.record.clone()),
                _ => lookup.plan = Some(link.record.clone()),
            }
            continuations = self.direct_continuations(&lookup)?;
            if !continuations.is_empty() {
                owner = Some(link.label.clone());
                break;
            }
        }
        Ok(ArtifactSaveOptions {
            suggested_type: ArtifactType::suggest(&copy.filename),
            filename: copy.filename,
            owner,
            continuations,
            links,
        })
    }

    fn direct_continuations(
        &self,
        lookup: &ArtifactLookup,
    ) -> Result<Vec<ArtifactContinuation>, Error> {
        Ok(self
            .find_artifact(lookup)?
            .candidates
            .into_iter()
            .filter(|candidate| candidate.kind == ArtifactMatchKind::Direct)
            .filter_map(|candidate| {
                Some(ArtifactContinuation {
                    artifact_id: candidate.artifact_id,
                    title: candidate.title,
                    artifact_type: candidate.artifact_type,
                    current_version_id: candidate.current_version_id?,
                })
            })
            .collect())
    }

    /// Save the next version with `source` as the primary File and every other File kept.
    pub fn replace_artifact_primary(
        &mut self,
        request_id: &str,
        id: &str,
        expected_version_id: &str,
        source: ArtifactSource,
        agent: Option<&str>,
    ) -> Result<ArtifactSave, Error> {
        let version = self.artifact(id, Some(expected_version_id))?.version;
        let mut source = Some(source);
        let members = version
            .members
            .iter()
            .map(|member| NewArtifactMember {
                name: Some(member.name.clone()),
                role: member.role.clone(),
                source: source
                    .take_if(|_| member.name == version.primary)
                    .unwrap_or_else(|| ArtifactSource::Member(member.name.clone())),
            })
            .collect();
        self.revise_artifact(
            request_id,
            id,
            ArtifactRevision {
                expected_version_id: expected_version_id.to_owned(),
                members,
                primary: Some(version.primary),
                agent: agent.map(str::to_owned),
                note: None,
            },
        )
    }
}
