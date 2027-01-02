//! What a viewer needs to show and continue one Artifact: one version with its Files,
//! where each File's exact bytes can be previewed, and the records that link to it.

use std::{collections::HashMap, path::Path};

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::{
    Artifact, ArtifactLookup, ArtifactRevision, ArtifactSave, ArtifactSource, ArtifactType,
    ArtifactVersion, AttachmentHome, ChatArtifactFile, ChatLinkKind, Error, NewArtifactMember,
    Workspace,
};

use super::suggest;
use crate::documents::HEADING;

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
    /// Its File was removed, so these bytes are not coming back by themselves.
    pub removed: bool,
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
        .prepare_cached(
            "SELECT id FROM attachment_revisions WHERE attachment_id=?1 AND payload_id=?2
             ORDER BY id=?3 DESC, saved_at DESC LIMIT 1",
        )?
        .query_row(params![file_id, payload_id, revision_id], |row| row.get(0))
        .optional()?;
    let revision = match found {
        Some(revision) => Some(revision),
        None if payload_id == file_id => Some(file_id.to_owned()),
        None => None,
    };
    Ok(revision.map(|revision| format!("{file_id}~{revision}")))
}

/// Batched [`member_target`] preserving input order.
pub(crate) fn member_targets(
    connection: &Connection,
    members: &[(&str, &str, &str)],
) -> Result<Vec<Option<String>>, Error> {
    if members.is_empty() {
        return Ok(Vec::new());
    }
    let query_json = serde_json::to_string(members)?;
    let mut statement = connection.prepare_cached(
        "SELECT j.key, r.id, r.saved_at
         FROM json_each(?1) j
         JOIN attachment_revisions r
           ON r.attachment_id = json_extract(j.value, '$[0]')
          AND r.payload_id = json_extract(j.value, '$[1]')",
    )?;
    let mut best: Vec<Option<(bool, Option<String>, String)>> = vec![None; members.len()];
    let mut rows = statement.query([&query_json])?;
    while let Some(row) = rows.next()? {
        let index = row.get::<_, usize>(0)?;
        let rev_id: String = row.get(1)?;
        let saved_at: Option<String> = row.get(2)?;
        let exact = rev_id == members[index].2;
        let replace = match &best[index] {
            None => true,
            Some((prev_exact, prev_saved, _)) => (exact, &saved_at) > (*prev_exact, prev_saved),
        };
        if replace {
            best[index] = Some((exact, saved_at, rev_id));
        }
    }
    Ok(members
        .iter()
        .zip(best)
        .map(|((file_id, payload_id, _), found)| {
            let revision = match found {
                Some((_, _, rev_id)) => Some(rev_id),
                None if payload_id == file_id => Some((*file_id).to_owned()),
                None => None,
            };
            revision.map(|revision| format!("{file_id}~{revision}"))
        })
        .collect())
}

impl Workspace {
    pub(crate) fn file_removed(&self, file_id: &str) -> bool {
        match crate::attachments::read_attachment(&self.connection, file_id) {
            Ok(file) => {
                file.quarantined || file.purge_state != crate::AttachmentPurgeState::Retained
            }
            // A File that was never here is missing, not removed.
            Err(_) => false,
        }
    }

    /// Open the current version, or exactly the one asked for. While offline saves
    /// compete there is no current version, so the newest of them opens.
    pub fn artifact_view(&self, id: &str, version: Option<&str>) -> Result<ArtifactView, Error> {
        let (artifact, approved, current, targets, links, chat, next_number) =
            crate::read_scope::run(&self.connection, |tx| {
                let waiting = match version {
                    None => self.newest_contender(id)?,
                    Some(_) => None,
                };
                let version = version.or(waiting.as_deref());
                let artifact = super::read_artifact(tx, id, version)?;
                let approved = tx
                    .prepare_cached(
                        "SELECT a.version_id, v.number
                         FROM artifact_acceptances a
                         JOIN artifact_versions v ON v.id = a.version_id
                         WHERE v.artifact_id = ?1
                         ORDER BY json_extract(a.origin, '$.created_at') DESC, a.rowid DESC
                         LIMIT 1",
                    )?
                    .query_row([id], |row| {
                        Ok(ArtifactViewApproval {
                            version_id: row.get(0)?,
                            number: row.get(1)?,
                        })
                    })
                    .optional()?;
                let current = if artifact.version.id == artifact.current_version_id {
                    artifact.version.clone()
                } else {
                    super::read_version(tx, &artifact.id, &artifact.current_version_id)?
                };
                let target_requests: Vec<(&str, &str, &str)> = artifact
                    .version
                    .members
                    .iter()
                    .map(|member| {
                        (
                            member.file_id.as_str(),
                            member.payload_id.as_str(),
                            member.revision_id.as_str(),
                        )
                    })
                    .collect();
                let targets = member_targets(tx, &target_requests)?;
                type LinkKey = (String, String, Option<(String, u32)>);
                let mut links: Vec<ArtifactViewLink> = Vec::new();
                let mut link_index: HashMap<LinkKey, usize> = HashMap::new();
                {
                    // A note without a title is listed by the words it shows elsewhere.
                    let mut stmt = tx.prepare_cached(&format!(
                        "SELECT r.owner_kind,
                                CASE r.owner_kind
                                    WHEN 'ticket' THEN t.reference
                                    WHEN 'plan' THEN p.id
                                    ELSE d.id
                                END AS owner_record,
                                CASE r.owner_kind
                                    WHEN 'ticket' THEN t.reference
                                    WHEN 'plan' THEN p.name
                                    ELSE {HEADING}
                                END AS owner_label,
                                r.version_id,
                                r.via,
                                v.number AS pinned_number
                         FROM artifact_references r
                         LEFT JOIN tickets t ON r.owner_kind = 'ticket' AND t.id = r.owner_id
                         LEFT JOIN plans p ON r.owner_kind = 'plan' AND p.id = r.owner_id
                         LEFT JOIN documents d ON r.owner_kind = 'document' AND d.id = r.owner_id
                         LEFT JOIN artifact_versions v
                           ON r.version_id != '' AND v.artifact_id = r.artifact_id AND v.id = r.version_id
                         WHERE r.artifact_id = ?1
                           AND r.owner_kind IN ('ticket', 'plan', 'document')
                         ORDER BY r.rowid"
                    ))?;
                    let mut rows = stmt.query([&artifact.id])?;
                    while let Some(row) = rows.next()? {
                        let Some(record) = row.get::<_, Option<String>>(1)? else {
                            continue;
                        };
                        let Some(label) = row.get::<_, Option<String>>(2)? else {
                            continue;
                        };
                        let kind: String = row.get(0)?;
                        let version_id: String = row.get(3)?;
                        let via = row.get_ref(4)?.as_str().map_err(rusqlite::Error::from)?;
                        let pinned_number: Option<u32> = row.get(5)?;
                        let pinned = (!version_id.is_empty())
                            .then_some(pinned_number)
                            .flatten()
                            .map(|number| ArtifactViewPin { version_id, number });
                        let removable = via == "link";
                        let key = (
                            kind.clone(),
                            record.clone(),
                            pinned
                                .as_ref()
                                .map(|pin| (pin.version_id.clone(), pin.number)),
                        );
                        if let Some(&existing) = link_index.get(&key) {
                            links[existing].removable |= removable;
                        } else {
                            link_index.insert(key, links.len());
                            links.push(ArtifactViewLink {
                                kind,
                                record,
                                label,
                                pinned,
                                removable,
                            });
                        }
                    }
                }
                let chat = self.artifact_origin_chat(&artifact.version.id)?;
                let next_number = super::next_number(tx, &artifact.id, current.number)?;
                Ok((
                    artifact,
                    approved,
                    current,
                    targets,
                    links,
                    chat,
                    next_number,
                ))
            })?;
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
        } = artifact;
        let mut missing_by_name: HashMap<String, String> = self
            .missing_members(&version)
            .into_iter()
            .map(|missing| (missing.name, missing.reason))
            .collect();
        let files = version
            .members
            .iter()
            .zip(targets)
            .map(|(member, target)| ArtifactViewFile {
                name: member.name.clone(),
                role: member.role.clone(),
                primary: member.name == version.primary,
                file_id: member.file_id.clone(),
                filename: member.filename.clone(),
                size_bytes: member.size_bytes,
                locator: super::locator(&member.file_id, &member.payload_id, &member.filename),
                target,
                missing: missing_by_name.remove(&member.name),
                removed: self.file_removed(&member.file_id),
            })
            .collect::<Vec<_>>();
        Ok(ArtifactView {
            chat,
            next_number,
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
            approved,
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
        self.chat_artifact_save_options_for_name(chat_id, copy.filename)
    }

    /// Save choices for an authorized source whose filename is already known.
    pub fn chat_artifact_save_options_for_name(
        &self,
        chat_id: &str,
        filename: String,
    ) -> Result<ArtifactSaveOptions, Error> {
        let mut links = Vec::new();
        for record in self.chat_linked_records(chat_id)? {
            if record.trashed {
                continue;
            }
            let (kind, key) = match (record.kind, record.reference) {
                (ChatLinkKind::Ticket, Some(reference)) => ("ticket", reference),
                (ChatLinkKind::Plan, _) => ("plan", record.id),
                (ChatLinkKind::Ticket, None)
                | (ChatLinkKind::Project | ChatLinkKind::Document, _) => continue,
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
        for saved in self.saved_from_chat(chat_id)? {
            if !continuations
                .iter()
                .any(|each| each.artifact_id == saved.artifact_id)
            {
                continuations.push(saved);
            }
        }
        Ok(ArtifactSaveOptions {
            suggested_type: ArtifactType::suggest(&filename),
            filename,
            owner,
            continuations,
            links,
        })
    }

    /// The Artifacts this Chat saved a version of, its latest save first.
    fn saved_from_chat(&self, chat_id: &str) -> Result<Vec<ArtifactContinuation>, Error> {
        let mut stmt = self.connection.prepare_cached(
            "SELECT a.id, a.title, a.type, a.current_version_id
             FROM chat_artifact_versions c
             JOIN artifact_versions v ON v.id = c.version_id
             JOIN artifacts a ON a.id = v.artifact_id
             WHERE c.chat_id = ?1
               AND NOT a.archived
               AND NOT EXISTS(SELECT 1 FROM artifact_contenders k WHERE k.artifact_id = a.id)
             GROUP BY a.id
             ORDER BY MAX(c.rowid) DESC",
        )?;
        Ok(stmt
            .query_map([chat_id], |row| {
                Ok(ArtifactContinuation {
                    artifact_id: row.get(0)?,
                    title: row.get(1)?,
                    artifact_type: super::artifact_type(row, 2)?,
                    current_version_id: row.get(3)?,
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    fn direct_continuations(
        &self,
        lookup: &ArtifactLookup,
    ) -> Result<Vec<ArtifactContinuation>, Error> {
        Ok(self
            .find_direct_artifacts(lookup)?
            .into_iter()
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
    /// The primary keeps its name, unless the source is another format: then it takes the
    /// source's filename.
    pub fn replace_artifact_primary(
        &mut self,
        request_id: &str,
        id: &str,
        expected_version_id: &str,
        source: ArtifactSource,
        agent: Option<&str>,
    ) -> Result<ArtifactSave, Error> {
        let version = self.artifact(id, Some(expected_version_id))?.version;
        let primary = self.primary_name(&version, &source)?;
        let mut source = Some(source);
        let members = version
            .members
            .iter()
            .map(|member| {
                let replaced = source.take_if(|_| member.name == version.primary);
                NewArtifactMember {
                    name: Some(if replaced.is_some() {
                        primary.clone()
                    } else {
                        member.name.clone()
                    }),
                    role: member.role.clone(),
                    source: replaced.unwrap_or_else(|| ArtifactSource::Member(member.name.clone())),
                }
            })
            .collect();
        self.revise_artifact(
            request_id,
            id,
            ArtifactRevision {
                expected_version_id: expected_version_id.to_owned(),
                members,
                primary: Some(primary),
                agent: agent.map(str::to_owned),
                note: None,
            },
        )
    }

    /// What the primary File is called once `source` replaces it.
    fn primary_name(
        &self,
        version: &ArtifactVersion,
        source: &ArtifactSource,
    ) -> Result<String, Error> {
        let mut named = [NewArtifactMember {
            name: None,
            role: "primary".into(),
            source: source.clone(),
        }];
        super::name_members(&self.connection, &mut named)?;
        let [named] = named;
        let filename = named.name.unwrap_or_default();
        let extension = |name: &str| {
            Path::new(name)
                .extension()
                .map(|extension| extension.to_string_lossy().to_lowercase())
        };
        if extension(&filename) == extension(&version.primary) {
            return Ok(version.primary.clone());
        }
        let taken = |wanted: &str| {
            version.members.iter().any(|member| {
                member.name != version.primary
                    && member.name.to_lowercase() == wanted.to_lowercase()
            })
        };
        let path = Path::new(&filename);
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let suffix = path
            .extension()
            .map(|extension| format!(".{}", extension.to_string_lossy()))
            .unwrap_or_default();
        let mut name = filename.clone();
        let mut copy = 1;
        while taken(&name) {
            copy += 1;
            name = format!("{stem} ({copy}){suffix}");
        }
        Ok(name)
    }
}
