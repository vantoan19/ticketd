use std::{collections::BTreeMap, fmt::Write as _};

use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;

use crate::{
    Error, InstructionMode, ProjectWorkflowGuideMode, instructions::SETTINGS_ID,
    portable_export::markdown_text,
};

#[derive(Serialize)]
pub(crate) struct InstructionExport {
    workspace: WorkspaceGuideExport,
    projects: Vec<ProjectGuideExport>,
    documents: Vec<InstructionDocumentExport>,
    chats: Vec<ChatGuideExport>,
}

#[derive(Serialize)]
struct WorkspaceGuideExport {
    active_guide_id: Option<String>,
    trashed_guide_id: Option<String>,
}

#[derive(Serialize)]
struct ProjectGuideExport {
    id: String,
    name: String,
    archived: bool,
    workflow_guide_mode: ProjectWorkflowGuideMode,
    workflow_guide_id: Option<String>,
    trashed_workflow_guide_id: Option<String>,
}

#[derive(Serialize)]
struct InstructionDocumentExport {
    id: String,
    title: Option<String>,
    summary: Option<String>,
    body: String,
    role: String,
    project_id: Option<String>,
    instruction_mode: Option<InstructionMode>,
    trashed: bool,
}

#[derive(Serialize)]
struct ChatGuideExport {
    id: String,
    workflow_guide: Value,
}

impl InstructionExport {
    pub(crate) fn read(connection: &Connection) -> Result<Self, Error> {
        let workspace = connection.query_row(
            "SELECT active_guide_id, trashed_guide_id FROM workspace_instructions WHERE id = ?1",
            [SETTINGS_ID],
            |row| {
                Ok(WorkspaceGuideExport {
                    active_guide_id: row.get(0)?,
                    trashed_guide_id: row.get(1)?,
                })
            },
        )?;
        let projects = connection
            .prepare(
                "SELECT id, name, archived, workflow_guide_mode, workflow_guide_id,
                        trashed_workflow_guide_id
                 FROM projects ORDER BY name COLLATE NOCASE, id",
            )?
            .query_map([], |row| {
                Ok(ProjectGuideExport {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    archived: row.get(2)?,
                    workflow_guide_mode: row.get(3)?,
                    workflow_guide_id: row.get(4)?,
                    trashed_workflow_guide_id: row.get(5)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        let documents = connection
            .prepare(
                "SELECT id, title, summary, body, role, project_id, instruction_mode, trashed
                 FROM documents WHERE role IS NOT NULL
                 ORDER BY project_id, role, title COLLATE NOCASE, id",
            )?
            .query_map([], |row| {
                Ok(InstructionDocumentExport {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    summary: row.get(2)?,
                    body: row.get(3)?,
                    role: row.get(4)?,
                    project_id: row.get(5)?,
                    instruction_mode: row.get(6)?,
                    trashed: row.get(7)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        // A database NULL awaits submission. A JSON null is a frozen decision
        // to use no guide. Keep that distinction and the exact stored fields.
        let mut statement = connection.prepare(
            "SELECT id, workflow_guide FROM chats WHERE workflow_guide IS NOT NULL ORDER BY id",
        )?;
        let snapshots =
            statement.query_map([], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?;
        let chats = snapshots
            .map(|row| {
                let (id, stored) = row?;
                Ok(ChatGuideExport {
                    id,
                    workflow_guide: serde_json::from_str(&stored)?,
                })
            })
            .collect::<Result<_, Error>>()?;
        Ok(Self {
            workspace,
            projects,
            documents,
            chats,
        })
    }

    pub(crate) fn markdown(&self) -> String {
        let mut markdown = String::from("# Instructions\n\n## Workspace Workflow guide\n\n");
        let _ = writeln!(
            markdown,
            "{}",
            guide_choice(
                self.workspace.active_guide_id.as_deref(),
                self.workspace.trashed_guide_id.as_deref(),
            )
        );

        if !self.projects.is_empty() {
            markdown.push_str("\n## Project Workflow guide choices\n");
            for project in &self.projects {
                let name = markdown_text(&project.name);
                let archived = if project.archived { " (archived)" } else { "" };
                let choice = if project.workflow_guide_mode == ProjectWorkflowGuideMode::Inherit {
                    "Use Workspace default.".into()
                } else {
                    guide_choice(
                        project.workflow_guide_id.as_deref(),
                        project.trashed_workflow_guide_id.as_deref(),
                    )
                };
                let _ = writeln!(markdown, "\n### {name}{archived}\n\n{choice}");
            }
        }

        if !self.documents.is_empty() {
            markdown.push_str("\n## Instruction Documents\n");
            let project_names: BTreeMap<_, _> = self
                .projects
                .iter()
                .map(|project| (project.id.as_str(), markdown_text(&project.name)))
                .collect();
            for document in &self.documents {
                let title = markdown_text(document.title.as_deref().unwrap_or("Untitled guide"));
                let trashed = if document.trashed { " (in Trash)" } else { "" };
                let id = &document.id;
                let _ = writeln!(markdown, "\n### {title}{trashed}\n\nDocument `{id}`\n");
                if let Some(project_name) = document
                    .project_id
                    .as_deref()
                    .and_then(|id| project_names.get(id))
                {
                    let mode = match document.instruction_mode {
                        Some(InstructionMode::Append) => " · Add to Workspace",
                        Some(InstructionMode::Replace) => " · Replace Workspace",
                        None => "",
                    };
                    let _ = writeln!(markdown, "{project_name}{mode}\n");
                }
                if let Some(summary) = &document.summary {
                    let _ = writeln!(markdown, "{summary}\n");
                }
                let _ = writeln!(markdown, "{}", document.body);
            }
        }

        if !self.chats.is_empty() {
            markdown.push_str("\n## Frozen Chat Workflow guides\n");
            for chat in &self.chats {
                let _ = writeln!(markdown, "\n### Chat `{}`\n", chat.id);
                let guide = &chat.workflow_guide;
                if let Some(project) = guide.get("project_name").and_then(Value::as_str) {
                    let _ = writeln!(markdown, "Project {}\n", markdown_text(project));
                }
                if let Some(title) = guide.get("title").and_then(Value::as_str) {
                    let _ = writeln!(markdown, "{}\n", markdown_text(title));
                }
                let body = guide
                    .get("markdown")
                    .and_then(Value::as_str)
                    .unwrap_or("No guide.");
                let _ = writeln!(markdown, "{body}");
            }
        }
        markdown
    }
}

fn guide_choice(active: Option<&str>, trashed: Option<&str>) -> String {
    match (active, trashed) {
        (Some(id), _) => format!("Guide `{id}`"),
        (_, Some(id)) => format!("No guide. Previous guide `{id}` is in Trash."),
        _ => "No guide.".into(),
    }
}
