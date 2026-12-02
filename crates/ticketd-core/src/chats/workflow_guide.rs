//! A Chat keeps the Workflow guide available at its first submission, including
//! the decision that there was no guide. Its copy survives edits and removal of
//! the Document it came from.

use std::collections::BTreeSet;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    ChatLink, ChatLinkKind, DocumentRole, EffectiveGuideSource, EffectiveWorkflowGuide, Error,
    Project, ProjectWorkflowGuideMode, Workspace, instructions::SETTINGS_ID,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatWorkflowGuide {
    document_id: String,
    pub title: String,
    pub markdown: String,
    markdown_hash: String,
    /// Present when this frozen guide came from a Project override rather than Workspace default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    /// Display name of the overriding Project when frozen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_name: Option<String>,
}

/// The recorded guide's identity and its state now, safe for Chat views.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatWorkflowGuideStatus {
    pub document_id: String,
    pub title: String,
    pub changed: bool,
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_name: Option<String>,
}

/// The frozen guide and its source, including a Project's explicit No guide.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatWorkflowGuideView {
    pub guide: Option<ChatWorkflowGuideStatus>,
    pub source: Option<EffectiveGuideSource>,
}

// Keep reading pre-Project guide objects and JSON nulls. Only explicit Project
// absence needs a new stored shape.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum FrozenWorkflowGuide {
    Guide(ChatWorkflowGuide),
    NoGuide(EffectiveGuideSource),
}

pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "ALTER TABLE chats ADD COLUMN workflow_guide TEXT;
         UPDATE chats SET workflow_guide = 'null';",
    )?;
    Ok(())
}

fn hash(markdown: &str) -> String {
    format!("{:x}", Sha256::digest(markdown.as_bytes()))
}

fn stored(connection: &Connection, chat_id: &str) -> Result<Option<String>, Error> {
    connection
        .query_row(
            "SELECT workflow_guide FROM chats WHERE id = ?1",
            [chat_id],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| Error::ChatNotFound(chat_id.to_owned()))
}

fn load_live_guide(
    connection: &Connection,
    guide_id: &str,
    project: Option<(String, String)>,
) -> Result<Option<ChatWorkflowGuide>, Error> {
    let (project_id, project_name) = match project {
        Some((id, name)) => (Some(id), Some(name)),
        None => (None, None),
    };
    Ok(connection
        .query_row(
            "SELECT d.id, coalesce(nullif(trim(d.title), ''), 'Untitled guide'), d.body
             FROM documents d
             WHERE d.id = ?1 AND d.role = 'workflow_guide' AND d.trashed = 0",
            [guide_id],
            |row| {
                let markdown: String = row.get(2)?;
                Ok(ChatWorkflowGuide {
                    document_id: row.get(0)?,
                    title: row.get(1)?,
                    markdown_hash: hash(&markdown),
                    markdown,
                    project_id: project_id.clone(),
                    project_name: project_name.clone(),
                })
            },
        )
        .optional()?)
}

fn load_workspace_guide(connection: &Connection) -> Result<Option<ChatWorkflowGuide>, Error> {
    let active_id: Option<String> = connection.query_row(
        "SELECT active_guide_id FROM workspace_instructions WHERE id = ?1",
        [SETTINGS_ID],
        |row| row.get(0),
    )?;
    match active_id {
        Some(id) => load_live_guide(connection, &id, None),
        None => Ok(None),
    }
}

/// Which input identified the active Project for the draft Chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatProjectMatch {
    Worktree,
    Folder,
    LinkedProject,
}

/// An active Project identified for a draft Chat.
#[derive(Debug, Serialize)]
pub struct ChatInstructionProject {
    pub id: String,
    pub name: String,
    pub matched_by: ChatProjectMatch,
}

/// The guide decision and where its draft Chat's Project came from.
pub struct ChatGuidePreview {
    pub effective: EffectiveWorkflowGuide,
    pub project: Option<ChatInstructionProject>,
}

/// Resolve the active Project for a Chat or New Chat in strict priority order:
/// 1. Execution folder: attached/containing ready non-removed managed worktree (if active),
///    else active Project registered checkout.
/// 2. Single unambiguous active linked Project (direct Project links + non-trashed linked tickets).
/// 3. Fallback to `None` (Workspace defaults).
fn resolve_scope_project(
    connection: &Connection,
    folder: Option<&Path>,
    worktree_id: Option<Uuid>,
    links: &[ChatLink],
) -> Result<Option<(Project, ChatProjectMatch)>, Error> {
    if let Some(worktree_id) = worktree_id
        && let Some(project_id) =
            crate::managed_worktrees::ready_worktree_project_if_folder_matches(
                connection,
                worktree_id,
                folder,
            )?
        && let Ok(project) = crate::projects::find(connection, &project_id)
        && !project.archived
    {
        return Ok(Some((project, ChatProjectMatch::Worktree)));
    }
    if let Some(folder) = folder
        && let Some((project, matched_by)) =
            crate::projects::match_active_project_folder(connection, folder)?
    {
        let matched_by = match matched_by {
            crate::projects::ProjectFolderMatch::Worktree => ChatProjectMatch::Worktree,
            crate::projects::ProjectFolderMatch::Checkout => ChatProjectMatch::Folder,
        };
        return Ok(Some((project, matched_by)));
    }
    let mut linked_project_ids = BTreeSet::new();
    for link in links {
        match link.kind {
            ChatLinkKind::Project => {
                let active_id: Option<String> = connection
                    .query_row(
                        "SELECT id FROM projects WHERE id = ?1 AND archived = 0",
                        [&link.id],
                        |row| row.get(0),
                    )
                    .optional()?;
                if let Some(id) = active_id {
                    linked_project_ids.insert(id);
                }
            }
            ChatLinkKind::Ticket => {
                let active_id: Option<String> = connection
                    .query_row(
                        "SELECT p.id FROM tickets t
                         JOIN projects p ON p.id = t.project_id
                         WHERE t.id = ?1 AND t.trashed = 0 AND p.archived = 0",
                        [&link.id],
                        |row| row.get(0),
                    )
                    .optional()?;
                if let Some(id) = active_id {
                    linked_project_ids.insert(id);
                }
            }
            ChatLinkKind::Document | ChatLinkKind::Plan => {}
        }
    }
    if linked_project_ids.len() == 1
        && let Some(only_id) = linked_project_ids.into_iter().next()
    {
        return Ok(Some((
            crate::projects::find(connection, &only_id)?,
            ChatProjectMatch::LinkedProject,
        )));
    }
    Ok(None)
}

fn resolve_chat_project_on(
    connection: &Connection,
    chat_id: &str,
) -> Result<Option<Project>, Error> {
    let execution_folder: String = connection
        .query_row(
            "SELECT execution_folder FROM chats WHERE id = ?1",
            [chat_id],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| Error::ChatNotFound(chat_id.to_owned()))?;
    let worktree_id = crate::managed_worktrees::chat_worktree_id(connection, chat_id)?;
    let mut statement = connection.prepare(
        "SELECT kind, target_id FROM chat_links WHERE chat_id = ?1 ORDER BY kind, target_id",
    )?;
    let mut links = Vec::new();
    for row in statement.query_map([chat_id], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })? {
        let (kind, id) = row?;
        let kind = match kind.as_str() {
            "project" => ChatLinkKind::Project,
            "ticket" => ChatLinkKind::Ticket,
            "document" => ChatLinkKind::Document,
            "plan" => ChatLinkKind::Plan,
            _ => continue,
        };
        links.push(ChatLink { kind, id });
    }
    drop(statement);
    let folder = (!execution_folder.is_empty()).then(|| Path::new(&execution_folder));
    resolve_scope_project(connection, folder, worktree_id, &links)
        .map(|matched| matched.map(|(project, _)| project))
}

/// Call in the transaction recording the first possible submission. SQL NULL
/// is a Chat still waiting for its first submission; JSON null is frozen Workspace absence.
pub(super) fn freeze(connection: &Connection, chat_id: &str) -> Result<(), Error> {
    let pending: bool = connection.query_row(
        "SELECT workflow_guide IS NULL FROM chats WHERE id = ?1",
        [chat_id],
        |row| row.get(0),
    )?;
    if !pending {
        return Ok(());
    }
    let guide = match resolve_chat_project_on(connection, chat_id)? {
        Some(project) => {
            let (mode, guide_id): (ProjectWorkflowGuideMode, Option<String>) = connection
                .query_row(
                    "SELECT workflow_guide_mode, workflow_guide_id FROM projects WHERE id = ?1",
                    [&project.id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?;
            match mode {
                ProjectWorkflowGuideMode::Inherit => {
                    load_workspace_guide(connection)?.map(FrozenWorkflowGuide::Guide)
                }
                ProjectWorkflowGuideMode::None => Some(FrozenWorkflowGuide::NoGuide(
                    EffectiveGuideSource::ProjectNone {
                        project_id: project.id,
                        project_name: project.name,
                    },
                )),
                ProjectWorkflowGuideMode::Guide => match guide_id {
                    Some(id) => load_live_guide(connection, &id, Some((project.id, project.name)))?
                        .map(FrozenWorkflowGuide::Guide),
                    None => None,
                },
            }
        }
        None => load_workspace_guide(connection)?.map(FrozenWorkflowGuide::Guide),
    };
    connection.execute(
        "UPDATE chats SET workflow_guide = ?2 WHERE id = ?1",
        params![chat_id, serde_json::to_string(&guide)?],
    )?;
    Ok(())
}

impl Workspace {
    /// Resolve the current active Project for a saved Chat (worktree -> checkout -> single
    /// unambiguous active linked Project / linked non-trashed ticket -> Workspace fallback).
    pub fn resolve_chat_project(&self, chat_id: &str) -> Result<Option<Project>, Error> {
        self.read(|workspace| resolve_chat_project_on(&workspace.connection, chat_id))
    }

    /// Resolve the active Project for an unsaved New Chat from its selected folder,
    /// optional managed worktree ID, and linked records.
    pub fn resolve_new_chat_project(
        &self,
        folder: Option<&Path>,
        worktree_id: Option<Uuid>,
        links: &[ChatLink],
    ) -> Result<Option<Project>, Error> {
        self.read(|workspace| {
            resolve_scope_project(&workspace.connection, folder, worktree_id, links)
                .map(|matched| matched.map(|(project, _)| project))
        })
    }

    /// Preview the effective Workflow guide that a New Chat would freeze at first submission.
    pub fn preview_chat_workflow_guide(
        &self,
        folder: Option<&Path>,
        worktree_id: Option<Uuid>,
        links: &[ChatLink],
    ) -> Result<ChatGuidePreview, Error> {
        self.read(|workspace| {
            let project = resolve_scope_project(&workspace.connection, folder, worktree_id, links)?;
            let effective = workspace.effective_workflow_guide(
                project.as_ref().map(|(project, _)| project.id.as_str()),
            )?;
            let project = project.map(|(project, matched_by)| ChatInstructionProject {
                id: project.id,
                name: project.name,
                matched_by,
            });
            Ok(ChatGuidePreview { effective, project })
        })
    }

    fn frozen_workflow_guide(&self, chat_id: &str) -> Result<Option<FrozenWorkflowGuide>, Error> {
        match stored(&self.connection, chat_id)? {
            Some(text) => Ok(serde_json::from_str(&text)?),
            None => Ok(None),
        }
    }

    /// The guide Markdown for the harness, if this Chat has a frozen copy.
    pub fn chat_workflow_guide(&self, chat_id: &str) -> Result<Option<ChatWorkflowGuide>, Error> {
        match self.frozen_workflow_guide(chat_id)? {
            Some(FrozenWorkflowGuide::Guide(guide)) => Ok(Some(guide)),
            Some(FrozenWorkflowGuide::NoGuide(_)) | None => Ok(None),
        }
    }

    pub fn chat_workflow_guide_status(
        &self,
        chat_id: &str,
    ) -> Result<Option<ChatWorkflowGuideStatus>, Error> {
        Ok(self.chat_workflow_guide_view(chat_id)?.guide)
    }

    pub fn chat_workflow_guide_view(&self, chat_id: &str) -> Result<ChatWorkflowGuideView, Error> {
        self.read(|workspace| {
            let guide = match workspace.frozen_workflow_guide(chat_id)? {
                Some(FrozenWorkflowGuide::Guide(guide)) => guide,
                Some(FrozenWorkflowGuide::NoGuide(source)) => {
                    return Ok(ChatWorkflowGuideView {
                        guide: None,
                        source: Some(source),
                    });
                }
                None => return Ok(ChatWorkflowGuideView::default()),
            };
            let source = match (&guide.project_id, &guide.project_name) {
                (Some(project_id), Some(project_name)) => EffectiveGuideSource::Project {
                    project_id: project_id.clone(),
                    project_name: project_name.clone(),
                },
                _ => EffectiveGuideSource::Workspace,
            };
            let current = workspace
                .connection
                .query_row(
                    "SELECT body, role, trashed FROM documents WHERE id = ?1",
                    [&guide.document_id],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, Option<DocumentRole>>(1)?,
                            row.get::<_, bool>(2)?,
                        ))
                    },
                )
                .optional()?;
            Ok(ChatWorkflowGuideView {
                guide: Some(ChatWorkflowGuideStatus {
                    document_id: guide.document_id,
                    title: guide.title,
                    changed: current
                        .as_ref()
                        .is_some_and(|(body, _, _)| hash(body) != guide.markdown_hash),
                    available: current.is_some_and(|(_, role, trashed)| {
                        role == Some(DocumentRole::WorkflowGuide) && !trashed
                    }),
                    project_id: guide.project_id,
                    project_name: guide.project_name,
                }),
                source: Some(source),
            })
        })
    }
}
