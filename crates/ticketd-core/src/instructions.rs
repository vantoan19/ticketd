use crate::format::{ChangeToken::Moves, Storage, Table, named::Migration};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[Table::exported(
        "workspace_instructions",
        "id, active_guide_id, trashed_guide_id",
        Moves,
    )
    .legacy_export_order(12)],
    migrations: &[
        Migration {
            id: "instructions.whiteboards-topic",
            requires: &[],
            apply: |transaction| allow_whiteboards_role(transaction),
            tables: &[],
        },
        Migration {
            id: "instructions.today-topic",
            requires: &["instructions.whiteboards-topic"],
            apply: |tx| widen_document_roles(tx, "'whiteboards'))", "'whiteboards', 'today'))"),
            tables: &[],
        },
    ],
};

/// SQLite cannot alter a CHECK, so the role list is widened where the schema
/// keeps it, as its documentation describes for loosening a constraint.
fn allow_whiteboards_role(connection: &Connection) -> Result<(), Error> {
    widen_document_roles(connection, "'plans'))", "'plans', 'whiteboards'))")
}

fn widen_document_roles(connection: &Connection, old: &str, new: &str) -> Result<(), Error> {
    let version: i64 = connection.pragma_query_value(None, "schema_version", |row| row.get(0))?;
    connection.execute_batch("PRAGMA writable_schema = ON")?;
    let changed = connection.execute(
        "UPDATE sqlite_schema SET sql = replace(sql, ?1, ?2)
         WHERE type = 'table' AND name = 'documents' AND instr(sql, ?1) > 0",
        params![old, new],
    );
    connection.pragma_update(None, "schema_version", version + 1)?;
    connection.execute_batch("PRAGMA writable_schema = RESET")?;
    if changed? != 1 {
        return Err(Error::Backup(
            "the Document role list was not where it was expected".into(),
        ));
    }
    Ok(())
}

use crate::documents::{summary_columns, summary_from_row};
use crate::format::add_column_if_missing;
use crate::{Document, DocumentPatch, DocumentSummary, Error, Workspace};
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ValueRef};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::str::FromStr;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstructionTopic {
    Tickets,
    Updates,
    Documents,
    Files,
    Evidence,
    Plans,
    Whiteboards,
    Today,
}

impl InstructionTopic {
    pub const ALL: [Self; 8] = [
        Self::Tickets,
        Self::Updates,
        Self::Documents,
        Self::Files,
        Self::Evidence,
        Self::Plans,
        Self::Whiteboards,
        Self::Today,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tickets => "tickets",
            Self::Updates => "updates",
            Self::Documents => "documents",
            Self::Files => "files",
            Self::Evidence => "evidence",
            Self::Plans => "plans",
            Self::Whiteboards => "whiteboards",
            Self::Today => "today",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::Tickets => "Instructions for tickets",
            Self::Updates => "Instructions for updates",
            Self::Documents => "Instructions for Documents",
            Self::Files => "Instructions for files",
            Self::Evidence => "Instructions for evidence",
            Self::Plans => "Instructions for Plans",
            Self::Whiteboards => "Instructions for Whiteboards",
            Self::Today => "Instructions for Today",
        }
    }

    fn starter(self) -> &'static str {
        match self {
            Self::Tickets => {
                "- Titles say what is wrong or what to build, not how.\n- Every description has Why, What to build and Acceptance criteria.\n- One Type on every ticket, plus one area tag."
            }
            Self::Updates => {
                "- Post one when you start, find the cause, change direction, get stuck or hand off.\n- Two sentences: what changed and what comes next.\n- Link the ticket or Document you mean."
            }
            Self::Documents => {
                "- Start with a one-line summary.\n- One heading per idea. Put open questions under To decide.\n- Link the Document to its ticket."
            }
            Self::Files => {
                "- Attach before and after screenshots for UI changes.\n- Name files after what they show. For a deliverable, run `ticketd artifact find` before saving, ask when unsure, and keep v2 or final out of the Artifact title.\n- Never attach secrets or customer data."
            }
            Self::Evidence => {
                "- Record the branch and the pull request.\n- Record each check you ran, with its result.\n- Say when you skipped a check, and why."
            }
            Self::Plans => {
                "- One Plan per feature, with its spec as a Document.\n- Break work into tickets an agent can finish in a day.\n- Mark what blocks what."
            }
            Self::Today => {
                "- Plan around the person’s priorities and available time.\n- Ask when the order is unclear.\n- Confirm what actually changed on the list."
            }
            Self::Whiteboards => {
                "- One thought per note, in a few lines.\n- Add notes beside what is there; rewrite or trash a note only when asked.\n- Tag with the Workspace's existing tags."
            }
        }
    }
}

impl FromStr for InstructionTopic {
    type Err = Error;

    fn from_str(topic: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|candidate| candidate.as_str() == topic)
            .ok_or_else(|| Error::UnknownInstructionTopic(topic.to_owned()))
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// How a Project's topic instructions combine with the Workspace's instructions for that topic.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstructionMode {
    /// Include Workspace topic instructions first, followed by the Project's topic instructions.
    #[default]
    Append,
    /// Use only the Project's topic instructions, omitting the Workspace's topic instructions.
    Replace,
}

impl InstructionMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Append => "append",
            Self::Replace => "replace",
        }
    }
}

impl std::fmt::Display for InstructionMode {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for InstructionMode {
    type Err = Error;

    fn from_str(mode: &str) -> Result<Self, Self::Err> {
        match mode {
            "append" => Ok(Self::Append),
            "replace" => Ok(Self::Replace),
            _ => Err(Error::InvalidInstructionMode(mode.to_owned())),
        }
    }
}

impl FromSql for InstructionMode {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value.as_str()? {
            "append" => Ok(Self::Append),
            "replace" => Ok(Self::Replace),
            _ => Err(FromSqlError::InvalidType),
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// How a Project selects its Workflow guide.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectWorkflowGuideMode {
    /// Use the Workspace's active Workflow guide (including `No guide` if Workspace has none).
    #[default]
    Inherit,
    /// Use a specific live `workflow_guide` Document from the Workspace's library.
    Guide,
    /// Explicitly send no Workflow guide for this Project, even when Workspace has one.
    None,
}

impl ProjectWorkflowGuideMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Inherit => "inherit",
            Self::Guide => "guide",
            Self::None => "none",
        }
    }
}

impl FromSql for ProjectWorkflowGuideMode {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value.as_str()? {
            "inherit" => Ok(Self::Inherit),
            "guide" => Ok(Self::Guide),
            "none" => Ok(Self::None),
            _ => Err(FromSqlError::InvalidType),
        }
    }
}

/// A caller's requested Workflow guide selection for a Project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "guide_id", rename_all = "snake_case")]
pub enum ProjectWorkflowGuideChoice {
    Inherit,
    Guide(String),
    None,
}

/// Which saved instructions a caller intends to read or edit.
pub enum InstructionTarget<'a> {
    ActiveGuide,
    WorkflowGuide(&'a str),
    Topic(InstructionTopic),
    ProjectTopic {
        project_id: &'a str,
        topic: InstructionTopic,
    },
}

/// Exact saved Markdown and an opaque token for a guarded edit.
#[derive(Serialize)]
pub struct InstructionDocument {
    #[serde(flatten)]
    pub document: Document,
    pub revision: String,
}

impl InstructionDocument {
    fn new(document: Document) -> Result<Self, Error> {
        // SQLite timestamps have millisecond precision. Include the saved fields
        // so two distinct edits in the same millisecond have different revisions.
        let revision = format!("{:x}", Sha256::digest(serde_json::to_vec(&document)?));
        Ok(Self { document, revision })
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "topic", rename_all = "snake_case")]
pub enum DocumentRole {
    WorkflowGuide,
    Instructions(InstructionTopic),
}

impl DocumentRole {
    pub(crate) fn validate_title(self, title: Option<&str>) -> Result<(), Error> {
        if let Self::Instructions(topic) = self
            && title != Some(topic.title())
        {
            return Err(Error::FixedInstructionsTitle);
        }
        Ok(())
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::WorkflowGuide => "workflow_guide",
            Self::Instructions(topic) => topic.as_str(),
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        if key == "workflow_guide" {
            Some(Self::WorkflowGuide)
        } else {
            key.parse().ok().map(Self::Instructions)
        }
    }
}

impl FromSql for DocumentRole {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        Self::from_key(value.as_str()?).ok_or(FromSqlError::InvalidType)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceInstructions {
    pub guides: Vec<DocumentSummary>,
    pub active_guide_id: Option<String>,
    pub trashed_guide: Option<DocumentSummary>,
    /// The written topics, in display order, including any in Trash.
    pub topics: Vec<TopicInstructions>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopicInstructions {
    pub topic: InstructionTopic,
    pub document: DocumentSummary,
    pub trashed: bool,
    pub first_line: String,
}

/// One topic slot inside a Project's instructions view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectTopicSlot {
    pub topic: InstructionTopic,
    /// This Project's topic Document (live or in Trash), if one exists.
    pub document: Option<DocumentSummary>,
    /// `append` or `replace` when `document` is `Some`; `None` otherwise.
    pub instruction_mode: Option<InstructionMode>,
    pub trashed: bool,
    pub first_line: String,
    /// Whether the Workspace currently has live (non-trashed) instructions for this topic.
    pub workspace_has_instructions: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_first_line: Option<String>,
}

/// One Project's instruction configuration and all topic slots, from one snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectInstructions {
    pub project_id: String,
    pub project_name: String,
    pub archived: bool,
    pub guide_mode: ProjectWorkflowGuideMode,
    /// The live Workflow guide explicitly chosen by this Project when `guide_mode == Guide`.
    pub guide_id: Option<String>,
    /// The chosen Workflow guide if it was moved to Trash, awaiting Restore.
    pub trashed_guide: Option<DocumentSummary>,
    /// The effective Workflow guide for this Project (Project choice, else Workspace default
    /// when `guide_mode == Inherit`, else `None`).
    pub effective_guide: Option<DocumentSummary>,
    /// All topics in display order.
    pub topics: Vec<ProjectTopicSlot>,
}

/// Lightweight per-Project instruction summary for Settings › AI › Instructions and Projects lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectInstructionsSummary {
    pub project_id: String,
    pub project_name: String,
    pub archived: bool,
    pub guide_mode: ProjectWorkflowGuideMode,
    pub guide_id: Option<String>,
    pub guide_title: Option<String>,
    pub has_trashed_guide: bool,
    /// Number of live (non-trashed) Project topic instruction Documents.
    pub topic_count: u32,
    /// Number of trashed Project topic instruction Documents.
    pub trashed_topic_count: u32,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Where an effective Workflow guide decision came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EffectiveGuideSource {
    /// Inherited from the Workspace default (either no Project scope, or Project chose `inherit`).
    Workspace,
    /// Explicitly chosen by a Project.
    Project {
        project_id: String,
        project_name: String,
    },
    /// Project explicitly chose `No guide`, suppressing any Workspace guide.
    ProjectNone {
        project_id: String,
        project_name: String,
    },
}

/// The resolved Workflow guide for a Workspace or Project scope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectiveWorkflowGuide {
    pub guide: Option<Document>,
    pub source: EffectiveGuideSource,
    /// Display title of the Workspace's currently active guide, if any.
    pub workspace_guide_title: Option<String>,
}

impl EffectiveWorkflowGuide {
    pub fn guide_title(&self) -> Option<String> {
        self.guide
            .as_ref()
            .map(|guide| guide_display_title(guide.title.as_deref()))
    }
}

/// The resolved topic instructions for a Workspace or Project scope following the
/// `append` / `replace` precedence matrix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectiveTopicInstructions {
    pub topic: InstructionTopic,
    pub project_id: Option<String>,
    pub project_name: Option<String>,
    pub project_archived: bool,
    /// Live Workspace topic Document, omitted when absent/trashed or replaced by Project `replace`.
    pub workspace: Option<Document>,
    /// Live Project topic Document, when present and not trashed.
    pub project: Option<Document>,
    /// The Project topic Document's `instruction_mode`, when `project` is `Some`.
    pub mode: Option<InstructionMode>,
    /// True when a live Workspace topic Document exists and was suppressed by Project `replace`.
    pub replaces_workspace: bool,
}

impl EffectiveTopicInstructions {
    pub fn is_empty(&self) -> bool {
        self.workspace.is_none() && self.project.is_none()
    }
}

/// One topic that has effective instructions for a scope, without reading Document bodies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectiveTopicEntry {
    pub topic: InstructionTopic,
    pub has_workspace: bool,
    pub project_mode: Option<InstructionMode>,
}

pub(crate) const SETTINGS_ID: &str = "9d943266-7ac1-491a-ac3f-8244d48f7e14";

pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "ALTER TABLE documents ADD COLUMN role TEXT
            CHECK (role IN ('workflow_guide', 'tickets', 'updates', 'documents', 'files', 'evidence', 'plans'));
         CREATE INDEX documents_role ON documents(role) WHERE role IS NOT NULL;
         CREATE UNIQUE INDEX documents_one_per_topic ON documents(role)
            WHERE role IS NOT NULL AND role <> 'workflow_guide';
         CREATE TABLE workspace_instructions (
             id TEXT PRIMARY KEY NOT NULL CHECK (id = '9d943266-7ac1-491a-ac3f-8244d48f7e14'),
             active_guide_id TEXT REFERENCES documents(id),
             trashed_guide_id TEXT REFERENCES documents(id),
             CHECK (active_guide_id IS NULL OR trashed_guide_id IS NULL)
         );
         CREATE TRIGGER documents_clear_unavailable_guide AFTER UPDATE OF trashed, role ON documents
         WHEN OLD.trashed <> NEW.trashed OR OLD.role IS NOT NEW.role
         BEGIN
             UPDATE workspace_instructions
             SET active_guide_id = NULL,
                 trashed_guide_id = CASE WHEN NEW.trashed = 1 AND NEW.role = 'workflow_guide' THEN NEW.id END
             WHERE active_guide_id = NEW.id AND (NEW.trashed = 1 OR NEW.role IS NOT 'workflow_guide');
             UPDATE workspace_instructions SET trashed_guide_id = NULL
             WHERE trashed_guide_id = NEW.id AND (NEW.trashed = 0 OR NEW.role IS NOT 'workflow_guide');
         END;
         CREATE TRIGGER workspace_instructions_choose_live_guide BEFORE UPDATE OF active_guide_id ON workspace_instructions
         WHEN NEW.active_guide_id IS NOT NULL AND NOT EXISTS (
             SELECT 1 FROM documents WHERE id = NEW.active_guide_id AND role = 'workflow_guide' AND trashed = 0
         )
         BEGIN SELECT RAISE(ABORT, 'choose a live workflow guide'); END;",
    )?;
    connection.execute(
        "INSERT INTO workspace_instructions (id) VALUES (?1)",
        [SETTINGS_ID],
    )?;
    crate::sync::migrate_capture(connection)?;
    crate::change_token::track(connection, "workspace_instructions")
}

/// Format version 130: per-Project Workflow guide choices and Project-scoped topic instructions.
pub(crate) fn migrate_project_instructions(connection: &Connection) -> Result<(), Error> {
    // Every step is idempotent so a database reset to an earlier version (as some tests do)
    // can climb the ladder again.
    add_column_if_missing(
        connection,
        "projects",
        "workflow_guide_mode",
        "TEXT NOT NULL DEFAULT 'inherit' CHECK (workflow_guide_mode IN ('inherit', 'guide', 'none'))",
    )?;
    add_column_if_missing(
        connection,
        "projects",
        "workflow_guide_id",
        "TEXT REFERENCES documents(id)",
    )?;
    add_column_if_missing(
        connection,
        "projects",
        "trashed_workflow_guide_id",
        "TEXT REFERENCES documents(id)",
    )?;
    add_column_if_missing(
        connection,
        "documents",
        "project_id",
        "TEXT REFERENCES projects(id)",
    )?;
    add_column_if_missing(
        connection,
        "documents",
        "instruction_mode",
        "TEXT CHECK (instruction_mode IN ('append', 'replace'))",
    )?;
    connection.execute_batch(
        "
         CREATE TRIGGER IF NOT EXISTS projects_workflow_guide_valid_insert BEFORE INSERT ON projects
         WHEN (NEW.workflow_guide_mode = 'guide' AND (
                 NEW.workflow_guide_id IS NULL
                 OR NEW.trashed_workflow_guide_id IS NOT NULL
                 OR NOT EXISTS (
                     SELECT 1 FROM documents
                     WHERE id = NEW.workflow_guide_id AND role = 'workflow_guide' AND trashed = 0
                 )
               ))
           OR (NEW.workflow_guide_mode = 'inherit' AND (
                 NEW.workflow_guide_id IS NOT NULL OR NEW.trashed_workflow_guide_id IS NOT NULL
               ))
           OR (NEW.workflow_guide_mode = 'none' AND NEW.workflow_guide_id IS NOT NULL)
         BEGIN SELECT RAISE(ABORT, 'invalid project workflow guide selection'); END;
         CREATE TRIGGER IF NOT EXISTS projects_workflow_guide_valid_update
         BEFORE UPDATE OF workflow_guide_mode, workflow_guide_id, trashed_workflow_guide_id ON projects
         WHEN (NEW.workflow_guide_mode = 'guide' AND (
                 NEW.workflow_guide_id IS NULL
                 OR NEW.trashed_workflow_guide_id IS NOT NULL
                 OR NOT EXISTS (
                     SELECT 1 FROM documents
                     WHERE id = NEW.workflow_guide_id AND role = 'workflow_guide' AND trashed = 0
                 )
               ))
           OR (NEW.workflow_guide_mode = 'inherit' AND (
                 NEW.workflow_guide_id IS NOT NULL OR NEW.trashed_workflow_guide_id IS NOT NULL
               ))
           OR (NEW.workflow_guide_mode = 'none' AND NEW.workflow_guide_id IS NOT NULL)
         BEGIN SELECT RAISE(ABORT, 'invalid project workflow guide selection'); END;
         CREATE TRIGGER IF NOT EXISTS documents_project_instructions_valid_insert BEFORE INSERT ON documents
         WHEN (NEW.project_id IS NULL AND NEW.instruction_mode IS NOT NULL)
           OR (NEW.project_id IS NOT NULL AND (
                 NEW.instruction_mode IS NULL
                 OR NEW.role IS NULL
                 OR NEW.role = 'workflow_guide'
               ))
         BEGIN SELECT RAISE(ABORT, 'invalid project topic instruction columns'); END;
         CREATE TRIGGER IF NOT EXISTS documents_project_instructions_valid_update
         BEFORE UPDATE OF role, project_id, instruction_mode ON documents
         WHEN (NEW.project_id IS NULL AND NEW.instruction_mode IS NOT NULL)
           OR (NEW.project_id IS NOT NULL AND (
                 NEW.instruction_mode IS NULL
                 OR NEW.role IS NULL
                 OR NEW.role = 'workflow_guide'
               ))
         BEGIN SELECT RAISE(ABORT, 'invalid project topic instruction columns'); END;
         DROP INDEX IF EXISTS documents_one_per_topic;
         CREATE UNIQUE INDEX IF NOT EXISTS documents_one_per_topic ON documents(role)
            WHERE role IS NOT NULL AND role <> 'workflow_guide' AND project_id IS NULL;
         CREATE UNIQUE INDEX IF NOT EXISTS documents_one_per_project_topic ON documents(project_id, role)
            WHERE role IS NOT NULL AND role <> 'workflow_guide' AND project_id IS NOT NULL;
         CREATE TRIGGER IF NOT EXISTS documents_clear_unavailable_project_guide
         AFTER UPDATE OF trashed, role ON documents
         WHEN OLD.trashed <> NEW.trashed OR OLD.role IS NOT NEW.role
         BEGIN
             UPDATE projects
             SET workflow_guide_mode = 'none',
                 workflow_guide_id = NULL,
                 trashed_workflow_guide_id = CASE WHEN NEW.trashed = 1 AND NEW.role = 'workflow_guide' THEN NEW.id END
             WHERE workflow_guide_id = NEW.id AND (NEW.trashed = 1 OR NEW.role IS NOT 'workflow_guide');
             UPDATE projects SET trashed_workflow_guide_id = NULL
             WHERE trashed_workflow_guide_id = NEW.id AND (NEW.trashed = 0 OR NEW.role IS NOT 'workflow_guide');
         END;",
    )?;
    Ok(())
}

/// Assign a role (and optional Project topic scope + mode) to a Document inside a locked
/// write. If two Documents claim the same `(project_id, topic)`, the lower GUID keeps it
/// even in Trash. Return the losing ID so sync can publish the demotion if the losing
/// Document was a different record.
pub(crate) fn assign_document_role(
    connection: &Connection,
    id: &str,
    role: Option<DocumentRole>,
    project_id: Option<&str>,
    instruction_mode: Option<InstructionMode>,
) -> Result<Option<String>, Error> {
    let mut key = role.map(DocumentRole::as_str);
    let mut target_project = match role {
        Some(DocumentRole::Instructions(_)) => project_id,
        _ => None,
    };
    let mut target_mode = match (role, target_project) {
        (Some(DocumentRole::Instructions(_)), Some(_)) => {
            Some(instruction_mode.unwrap_or_default().as_str())
        }
        _ => None,
    };
    let mut loser = None;
    if let Some(DocumentRole::Instructions(topic)) = role
        && let Some(other) = scoped_topic_document_id(connection, target_project, topic)?
        && other != id
    {
        if other.as_str() < id {
            key = None;
            target_project = None;
            target_mode = None;
            loser = Some(id.to_owned());
        } else {
            write_role(connection, &other, None, None, None)?;
            loser = Some(other);
        }
    }
    write_role(connection, id, key, target_project, target_mode)?;
    Ok(loser)
}

fn write_role(
    connection: &Connection,
    id: &str,
    key: Option<&str>,
    project_id: Option<&str>,
    instruction_mode: Option<&str>,
) -> Result<(), Error> {
    connection.execute(
        "UPDATE documents
         SET role = ?2,
             project_id = ?3,
             instruction_mode = ?4,
             updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE id = ?1
           AND (role IS NOT ?2 OR project_id IS NOT ?3 OR instruction_mode IS NOT ?4)",
        params![id, key, project_id, instruction_mode],
    )?;
    Ok(())
}

fn topic_document_id(
    connection: &Connection,
    topic: InstructionTopic,
) -> Result<Option<String>, Error> {
    scoped_topic_document_id(connection, None, topic)
}

pub(crate) fn scoped_topic_document_id(
    connection: &Connection,
    project_id: Option<&str>,
    topic: InstructionTopic,
) -> Result<Option<String>, Error> {
    match project_id {
        None => Ok(connection
            .query_row(
                "SELECT id FROM documents WHERE role = ?1 AND project_id IS NULL",
                [topic.as_str()],
                |row| row.get(0),
            )
            .optional()?),
        Some(project_id) => Ok(connection
            .query_row(
                "SELECT id FROM documents WHERE role = ?1 AND project_id = ?2",
                params![topic.as_str(), project_id],
                |row| row.get(0),
            )
            .optional()?),
    }
}

pub(crate) fn guide_display_title(title: Option<&str>) -> String {
    title
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .unwrap_or("Untitled guide")
        .to_owned()
}

struct ProjectGuideSettings {
    name: String,
    archived: bool,
    mode: ProjectWorkflowGuideMode,
    guide_id: Option<String>,
    trashed_guide_id: Option<String>,
}

fn project_guide_settings(
    connection: &Connection,
    project_id: &str,
) -> Result<ProjectGuideSettings, Error> {
    connection
        .query_row(
            "SELECT name, archived, workflow_guide_mode, workflow_guide_id, trashed_workflow_guide_id
             FROM projects WHERE id = ?1",
            [project_id],
            |row| Ok(ProjectGuideSettings {
                name: row.get(0)?,
                archived: row.get(1)?,
                mode: row.get(2)?,
                guide_id: row.get(3)?,
                trashed_guide_id: row.get(4)?,
            }),
        )
        .optional()?
        .ok_or_else(|| Error::ProjectNotFound(project_id.to_owned()))
}

fn workspace_guide_id(connection: &Connection) -> Result<Option<String>, Error> {
    Ok(connection.query_row(
        "SELECT active_guide_id FROM workspace_instructions WHERE id = ?1",
        [SETTINGS_ID],
        |row| row.get(0),
    )?)
}

fn select_guide(
    workspace_guide_id: Option<String>,
    project: Option<(&str, &ProjectGuideSettings)>,
) -> (Option<String>, EffectiveGuideSource) {
    let Some((id, settings)) = project else {
        return (workspace_guide_id, EffectiveGuideSource::Workspace);
    };
    match settings.mode {
        ProjectWorkflowGuideMode::Inherit => (workspace_guide_id, EffectiveGuideSource::Workspace),
        ProjectWorkflowGuideMode::Guide => (
            settings.guide_id.clone(),
            EffectiveGuideSource::Project {
                project_id: id.to_owned(),
                project_name: settings.name.clone(),
            },
        ),
        ProjectWorkflowGuideMode::None => (
            None,
            EffectiveGuideSource::ProjectNone {
                project_id: id.to_owned(),
                project_name: settings.name.clone(),
            },
        ),
    }
}

pub(crate) fn selected_guide_on(
    connection: &Connection,
    project_id: Option<&str>,
) -> Result<(Option<String>, EffectiveGuideSource, Option<String>), Error> {
    let workspace_id = workspace_guide_id(connection)?;
    let project = project_id
        .map(|id| project_guide_settings(connection, id).map(|settings| (id, settings)))
        .transpose()?;
    let (id, source) = select_guide(
        workspace_id.clone(),
        project.as_ref().map(|(id, settings)| (*id, settings)),
    );
    Ok((id, source, workspace_id))
}

fn markdown_code(text: &str) -> String {
    let width = text.split(|c| c != '`').map(str::len).max().unwrap_or(0) + 1;
    let fence = "`".repeat(width);
    if text.contains('`') {
        format!("{fence} {text} {fence}")
    } else {
        format!("{fence}{text}{fence}")
    }
}

fn workflow_guide_outline(connection: &Connection) -> Result<String, Error> {
    let mut statement = connection.prepare("SELECT name FROM tags ORDER BY name")?;
    let tags = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .map(|tag| tag.map(|name| markdown_code(&name)))
        .collect::<Result<Vec<_>, _>>()?;
    let tags = if tags.is_empty() {
        "- No tags in this Workspace yet.".to_owned()
    } else {
        format!("- Tags in this Workspace: {}.", tags.join(", "))
    };
    Ok(format!(
        "## Ticket types\n\n- **Bug**: something that worked and now doesn't.\n- **Feature**: new behaviour someone asked for.\n\n\
         ## Tags\n\n{tags}\n\n\
         ## Workflows by type\n\n### Bug\n\n1. Reproduce it, then fix it with a test.\n\n### Feature\n\n1. Read the linked Document before you start.\n\n\
         ## Reporting to ticketd\n\n- Set **In progress** when you start and **In review** when you hand off.\n\
         - Post an Activity when you find something or get stuck.\n- Record the branch and pull request as evidence."
    ))
}

impl Workspace {
    /// The Settings list and selection, from one snapshot.
    pub fn instructions(&self) -> Result<WorkspaceInstructions, Error> {
        static WORKSPACE_GUIDES_SQL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        static WORKSPACE_TOPICS_SQL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        self.read(|workspace| {
            let (active_guide_id, trashed_guide_id): (Option<String>, Option<String>) = workspace
                .connection
                .prepare_cached(
                    "SELECT active_guide_id, trashed_guide_id FROM workspace_instructions WHERE id = ?1",
                )?
                .query_row([SETTINGS_ID], |row| Ok((row.get(0)?, row.get(1)?)))?;
            let guides_sql = WORKSPACE_GUIDES_SQL.get_or_init(|| {
                let columns = summary_columns();
                format!(
                    "SELECT {columns} FROM documents d WHERE d.role = 'workflow_guide' AND d.trashed = 0 ORDER BY lower(d.title), d.id"
                )
            });
            let guides = {
                let mut statement = workspace.connection.prepare_cached(guides_sql)?;
                statement
                    .query_map([], |row| summary_from_row(row, None))?
                    .collect::<Result<_, _>>()?
            };
            let trashed_guide = trashed_guide_id
                .map(|id| workspace.document_row(&id))
                .transpose()?;
            let topics_sql = WORKSPACE_TOPICS_SQL.get_or_init(|| {
                let columns = summary_columns();
                format!(
                    "SELECT {columns}, d.trashed AS doc_trashed
                     FROM documents d
                     WHERE d.role IS NOT NULL
                       AND d.role <> 'workflow_guide'
                       AND d.project_id IS NULL"
                )
            });
            let mut ws_topics: std::collections::HashMap<
                InstructionTopic,
                (DocumentSummary, bool, String),
            > = std::collections::HashMap::new();
            {
                let mut statement = workspace.connection.prepare_cached(topics_sql)?;
                let mut rows = statement.query([])?;
                while let Some(row) = rows.next()? {
                    let summary = summary_from_row(row, None)?;
                    if let Some(DocumentRole::Instructions(topic)) = summary.role {
                        let body: String = row.get(3)?;
                        let trashed: bool = row.get("doc_trashed")?;
                        let first_line = crate::derive_heading(&body).unwrap_or_default();
                        ws_topics.insert(topic, (summary, trashed, first_line));
                    }
                }
            }
            let topics = InstructionTopic::ALL
                .into_iter()
                .filter_map(|topic| {
                    let (document, trashed, first_line) = ws_topics.remove(&topic)?;
                    Some(TopicInstructions {
                        topic,
                        document,
                        trashed,
                        first_line,
                    })
                })
                .collect();
            Ok(WorkspaceInstructions {
                guides,
                active_guide_id,
                trashed_guide,
                topics,
            })
        })
    }

    /// One Project's Workflow guide choice, effective guide, and all topic slots, from one snapshot.
    pub fn project_instructions(&self, project_id: &str) -> Result<ProjectInstructions, Error> {
        static PROJECT_TOPICS_SQL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        self.read(|workspace| {
            let settings = project_guide_settings(&workspace.connection, project_id)?;
            let (effective_guide_id, _) = select_guide(
                workspace_guide_id(&workspace.connection)?,
                Some((project_id, &settings)),
            );
            let trashed_guide = settings
                .trashed_guide_id
                .map(|id| workspace.document_row(&id))
                .transpose()?;
            let effective_guide = effective_guide_id
                .map(|id| workspace.document_row(&id))
                .transpose()?;
            let mut ws_topics: std::collections::HashMap<InstructionTopic, Option<String>> =
                std::collections::HashMap::new();
            {
                let mut stmt = workspace.connection.prepare_cached(
                    "SELECT role, body
                     FROM documents
                     WHERE role IS NOT NULL
                       AND role <> 'workflow_guide'
                       AND project_id IS NULL
                       AND trashed = 0",
                )?;
                let mut rows = stmt.query([])?;
                while let Some(row) = rows.next()? {
                    let role: DocumentRole = row.get(0)?;
                    if let DocumentRole::Instructions(topic) = role {
                        let body: String = row.get(1)?;
                        ws_topics.insert(topic, crate::derive_heading(&body));
                    }
                }
            }
            let project_topics_sql = PROJECT_TOPICS_SQL.get_or_init(|| {
                let columns = summary_columns();
                format!(
                    "SELECT {columns}, d.trashed AS doc_trashed
                     FROM documents d
                     WHERE d.project_id = ?1
                       AND d.project_id IS NOT NULL
                       AND d.role IS NOT NULL
                       AND d.role <> 'workflow_guide'"
                )
            });
            let mut project_topics: std::collections::HashMap<
                InstructionTopic,
                (DocumentSummary, bool, String),
            > = std::collections::HashMap::new();
            {
                let mut stmt = workspace.connection.prepare_cached(project_topics_sql)?;
                let mut rows = stmt.query([project_id])?;
                while let Some(row) = rows.next()? {
                    let summary = summary_from_row(row, None)?;
                    if let Some(DocumentRole::Instructions(topic)) = summary.role {
                        let body: String = row.get(3)?;
                        let trashed: bool = row.get("doc_trashed")?;
                        let first_line = crate::derive_heading(&body).unwrap_or_default();
                        project_topics.insert(topic, (summary, trashed, first_line));
                    }
                }
            }
            let mut topics = Vec::with_capacity(InstructionTopic::ALL.len());
            for topic in InstructionTopic::ALL {
                let (workspace_has_instructions, workspace_first_line) =
                    match ws_topics.remove(&topic) {
                        Some(first_line) => (true, first_line),
                        None => (false, None),
                    };
                let slot = match project_topics.remove(&topic) {
                    Some((document, trashed, first_line)) => ProjectTopicSlot {
                        topic,
                        instruction_mode: document.instruction_mode,
                        document: Some(document),
                        trashed,
                        first_line,
                        workspace_has_instructions,
                        workspace_first_line,
                    },
                    None => ProjectTopicSlot {
                        topic,
                        document: None,
                        instruction_mode: None,
                        trashed: false,
                        first_line: String::new(),
                        workspace_has_instructions,
                        workspace_first_line,
                    },
                };
                topics.push(slot);
            }
            Ok(ProjectInstructions {
                project_id: project_id.to_owned(),
                project_name: settings.name,
                archived: settings.archived,
                guide_mode: settings.mode,
                guide_id: settings.guide_id,
                trashed_guide,
                effective_guide,
                topics,
            })
        })
    }

    /// Per-Project instruction override summaries in Project list order (`name, id`).
    pub fn project_instructions_summaries(
        &self,
        include_archived: bool,
    ) -> Result<Vec<ProjectInstructionsSummary>, Error> {
        self.read(|workspace| {
            let mut statement = workspace.connection.prepare_cached(
                "SELECT p.id,
                        p.name,
                        p.archived,
                        p.workflow_guide_mode,
                        p.workflow_guide_id,
                        CASE WHEN g.id IS NOT NULL
                             THEN coalesce(nullif(trim(g.title), ''), 'Untitled guide')
                        END,
                        p.trashed_workflow_guide_id IS NOT NULL,
                        COALESCE(t.topic_count, 0),
                        COALESCE(t.trashed_topic_count, 0)
                 FROM projects p
                 LEFT JOIN documents g ON g.id = p.workflow_guide_id
                 LEFT JOIN (
                     SELECT project_id,
                            SUM(CASE WHEN trashed = 0 THEN 1 ELSE 0 END) AS topic_count,
                            SUM(CASE WHEN trashed = 1 THEN 1 ELSE 0 END) AS trashed_topic_count
                     FROM documents
                     WHERE project_id IS NOT NULL
                       AND role IS NOT NULL
                       AND role <> 'workflow_guide'
                     GROUP BY project_id
                 ) t ON t.project_id = p.id
                 WHERE (?1 OR p.archived = 0)
                 ORDER BY p.name, p.id",
            )?;
            let summaries = statement
                .query_map([include_archived], |row| {
                    Ok(ProjectInstructionsSummary {
                        project_id: row.get(0)?,
                        project_name: row.get(1)?,
                        archived: row.get(2)?,
                        guide_mode: row.get(3)?,
                        guide_id: row.get(4)?,
                        guide_title: row.get(5)?,
                        has_trashed_guide: row.get(6)?,
                        topic_count: row.get(7)?,
                        trashed_topic_count: row.get(8)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(summaries)
        })
    }

    /// Set a Project's Workflow guide choice (`inherit`, `guide(id)`, or `none`).
    /// Refuses mutations on archived Projects.
    pub fn choose_project_workflow_guide(
        &mut self,
        project_id: &str,
        choice: &ProjectWorkflowGuideChoice,
    ) -> Result<(), Error> {
        self.in_write_scope(|workspace| {
            crate::projects::ensure_active(&workspace.connection, project_id)?;
            let (mode, guide_id): (&str, Option<&str>) = match choice {
                ProjectWorkflowGuideChoice::Inherit => ("inherit", None),
                ProjectWorkflowGuideChoice::None => ("none", None),
                ProjectWorkflowGuideChoice::Guide(id) => {
                    workspace.live_workflow_guide(id)?;
                    ("guide", Some(id.as_str()))
                }
            };
            crate::sync::cancel_waiting_project_guide(&workspace.connection, project_id)?;
            workspace.connection.execute(
                "UPDATE projects
                 SET workflow_guide_mode = ?2,
                     workflow_guide_id = ?3,
                     trashed_workflow_guide_id = NULL
                 WHERE id = ?1
                   AND (workflow_guide_mode <> ?2
                        OR workflow_guide_id IS NOT ?3
                        OR trashed_workflow_guide_id IS NOT NULL)",
                params![project_id, mode, guide_id],
            )?;
            Ok(())
        })
    }

    pub fn active_workflow_guide(&self) -> Result<Option<Document>, Error> {
        self.read(|workspace| {
            workspace_guide_id(&workspace.connection)?
                .map(|id| workspace.show_document(&id))
                .transpose()
        })
    }

    pub fn topic_instructions(&self, topic: InstructionTopic) -> Result<Option<Document>, Error> {
        self.read(|workspace| {
            let document = topic_document_id(&workspace.connection, topic)?
                .map(|id| workspace.show_document(&id))
                .transpose()?;
            Ok(document.filter(|document| !document.trashed))
        })
    }

    /// A Project's live (non-trashed) topic instruction Document, if one exists.
    pub fn project_topic_instructions(
        &self,
        project_id: &str,
        topic: InstructionTopic,
    ) -> Result<Option<Document>, Error> {
        self.read(|workspace| {
            crate::projects::find(&workspace.connection, project_id)?;
            let document =
                scoped_topic_document_id(&workspace.connection, Some(project_id), topic)?
                    .map(|id| workspace.show_document(&id))
                    .transpose()?;
            Ok(document.filter(|document| !document.trashed))
        })
    }

    /// A Project's topic instruction slot, including when the Document is in Trash so callers
    /// can distinguish a trashed slot (to restore) from an empty slot (to create).
    pub fn read_project_topic_slot(
        &self,
        project_id: &str,
        topic: InstructionTopic,
    ) -> Result<Option<InstructionDocument>, Error> {
        self.read(|workspace| {
            crate::projects::find(&workspace.connection, project_id)?;
            let document =
                scoped_topic_document_id(&workspace.connection, Some(project_id), topic)?
                    .map(|id| workspace.show_document(&id))
                    .transpose()?;
            document.map(InstructionDocument::new).transpose()
        })
    }

    pub fn read_instruction(
        &self,
        target: InstructionTarget<'_>,
    ) -> Result<Option<InstructionDocument>, Error> {
        let document = match target {
            InstructionTarget::ActiveGuide => self.active_workflow_guide()?,
            InstructionTarget::WorkflowGuide(id) => Some(self.live_workflow_guide(id)?),
            InstructionTarget::Topic(topic) => self.topic_instructions(topic)?,
            InstructionTarget::ProjectTopic { project_id, topic } => {
                self.project_topic_instructions(project_id, topic)?
            }
        };
        document.map(InstructionDocument::new).transpose()
    }

    /// Replace only the Markdown of a live instruction Document. Resolve the
    /// target and verify its identity and revision under the same write lock.
    pub fn edit_instruction(
        &mut self,
        target: InstructionTarget<'_>,
        expected_id: &str,
        expected_revision: &str,
        body: String,
    ) -> Result<InstructionDocument, Error> {
        self.edit_instruction_with_mode(target, expected_id, expected_revision, body, None)
    }

    /// Replace the Markdown (and optionally the `instruction_mode` for a Project topic)
    /// of a live instruction Document under one write lock.
    pub fn edit_instruction_with_mode(
        &mut self,
        target: InstructionTarget<'_>,
        expected_id: &str,
        expected_revision: &str,
        body: String,
        mode: Option<InstructionMode>,
    ) -> Result<InstructionDocument, Error> {
        self.in_write_scope(|workspace| {
            match target {
                InstructionTarget::ProjectTopic { project_id, .. } => {
                    crate::projects::ensure_active(&workspace.connection, project_id)?;
                }
                _ if mode.is_some() => {
                    return Err(Error::InvalidInstructionMode(
                        "instruction mode only applies to Project topic instructions".into(),
                    ));
                }
                _ => {}
            }
            let current = workspace
                .read_instruction(target)?
                .filter(|current| current.document.id == expected_id)
                .ok_or(Error::InstructionTargetChanged)?;
            if current.revision != expected_revision {
                return Err(Error::DocumentChanged(current.document.id));
            }
            let mut saved = workspace.change_document(
                &current.document.id,
                DocumentPatch {
                    body: Some(body),
                    ..DocumentPatch::default()
                },
            )?;
            if let Some(mode) = mode {
                update_instruction_mode(&workspace.connection, &saved.id, mode)?;
                saved = workspace.show_document(&saved.id)?;
            }
            InstructionDocument::new(saved)
        })
    }

    /// Create a Project-scoped topic instruction Document. Refuses archived Projects and
    /// rejects duplicates (including when the existing slot is in Trash) with the existing ID.
    pub fn create_project_topic_instructions(
        &mut self,
        project_id: &str,
        topic: InstructionTopic,
        body: &str,
        mode: InstructionMode,
    ) -> Result<Document, Error> {
        self.in_write_scope(|workspace| {
            crate::projects::ensure_active(&workspace.connection, project_id)?;
            if let Some(existing_id) =
                scoped_topic_document_id(&workspace.connection, Some(project_id), topic)?
            {
                let trashed: bool = workspace.connection.query_row(
                    "SELECT trashed FROM documents WHERE id = ?1",
                    [&existing_id],
                    |row| row.get(0),
                )?;
                return Err(Error::TopicInstructionsAlreadyExist {
                    topic,
                    id: existing_id,
                    trashed,
                });
            }
            workspace.create_document_with_role_in_project(
                Some(topic.title()),
                None,
                body,
                Some(DocumentRole::Instructions(topic)),
                Some(project_id),
                Some(mode),
            )
        })
    }

    /// Switch a live Project topic instruction Document between `append` and `replace`.
    /// Refuses archived Projects and trashed or missing topic Documents.
    pub fn set_project_topic_mode(
        &mut self,
        project_id: &str,
        topic: InstructionTopic,
        mode: InstructionMode,
    ) -> Result<Document, Error> {
        self.set_project_topic_mode_on(project_id, topic, mode, None)
    }

    pub(crate) fn set_project_topic_mode_on(
        &mut self,
        project_id: &str,
        topic: InstructionTopic,
        mode: InstructionMode,
        expected_document_id: Option<&str>,
    ) -> Result<Document, Error> {
        self.in_write_scope(|workspace| {
            crate::projects::ensure_active(&workspace.connection, project_id)?;
            let id = scoped_topic_document_id(&workspace.connection, Some(project_id), topic)?;
            if expected_document_id.is_some_and(|expected| id.as_deref() != Some(expected)) {
                return Err(Error::InstructionTargetChanged);
            }
            let id = id.ok_or_else(|| {
                Error::DocumentNotFound(format!(
                    "{} instructions for project {project_id}",
                    topic.as_str()
                ))
            })?;
            let current = workspace.show_document(&id)?;
            if current.trashed {
                return Err(Error::DocumentTrashed(id));
            }
            update_instruction_mode(&workspace.connection, &id, mode)?;
            workspace.show_document(&id)
        })
    }

    /// The Workspace topics agents can read, without reading their Document bodies.
    pub fn instruction_topics(&self) -> Result<Vec<InstructionTopic>, Error> {
        let mut statement = self.connection.prepare(
            "SELECT role FROM documents WHERE role IS NOT NULL AND role <> 'workflow_guide' AND project_id IS NULL AND trashed = 0",
        )?;
        let roles = statement
            .query_map([], |row| row.get::<_, DocumentRole>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(InstructionTopic::ALL
            .into_iter()
            .filter(|topic| roles.contains(&DocumentRole::Instructions(*topic)))
            .collect())
    }

    /// Resolve the effective Workflow guide for a Workspace (`None`) or Project (`Some(id)`) scope.
    pub fn effective_workflow_guide(
        &self,
        project_id: Option<&str>,
    ) -> Result<EffectiveWorkflowGuide, Error> {
        self.read(|workspace| {
            let (guide_id, source, workspace_id) =
                selected_guide_on(&workspace.connection, project_id)?;
            let (guide, workspace_guide_title) = if guide_id == workspace_id {
                let workspace_guide = workspace_id
                    .as_deref()
                    .map(|id| workspace.show_document(id))
                    .transpose()?;
                let workspace_guide_title = workspace_guide
                    .as_ref()
                    .map(|guide| guide_display_title(guide.title.as_deref()));
                (workspace_guide, workspace_guide_title)
            } else {
                let workspace_guide_title = match workspace_id.as_deref() {
                    Some(id) => {
                        let title = workspace
                            .connection
                            .prepare_cached("SELECT title FROM documents WHERE id = ?1")?
                            .query_row([id], |row| row.get::<_, Option<String>>(0))
                            .optional()?
                            .ok_or_else(|| Error::DocumentNotFound(id.to_owned()))?;
                        Some(guide_display_title(title.as_deref()))
                    }
                    None => None,
                };
                let guide = guide_id
                    .as_deref()
                    .map(|id| workspace.show_document(id))
                    .transpose()?;
                (guide, workspace_guide_title)
            };
            let guide = guide.filter(|document| {
                !document.trashed && document.role == Some(DocumentRole::WorkflowGuide)
            });
            Ok(EffectiveWorkflowGuide {
                guide,
                source,
                workspace_guide_title,
            })
        })
    }

    /// Resolve the effective instructions for `topic` in Workspace (`None`) or Project (`Some(id)`) scope.
    pub fn effective_topic_instructions(
        &self,
        project_id: Option<&str>,
        topic: InstructionTopic,
    ) -> Result<EffectiveTopicInstructions, Error> {
        self.read(|workspace| {
            let ws_doc = workspace.topic_instructions(topic)?;
            let Some(project_id) = project_id else {
                return Ok(EffectiveTopicInstructions {
                    topic,
                    project_id: None,
                    project_name: None,
                    project_archived: false,
                    workspace: ws_doc,
                    project: None,
                    mode: None,
                    replaces_workspace: false,
                });
            };
            let project = crate::projects::find(&workspace.connection, project_id)?;
            let proj_doc = workspace.project_topic_instructions(project_id, topic)?;
            let mode = proj_doc.as_ref().and_then(|doc| doc.instruction_mode);
            let replaces_workspace =
                ws_doc.is_some() && proj_doc.is_some() && mode == Some(InstructionMode::Replace);
            let effective_ws = if replaces_workspace { None } else { ws_doc };
            Ok(EffectiveTopicInstructions {
                topic,
                project_id: Some(project.id),
                project_name: Some(project.name),
                project_archived: project.archived,
                workspace: effective_ws,
                project: proj_doc,
                mode,
                replaces_workspace,
            })
        })
    }

    /// Every topic that has effective instructions (Workspace or Project) in display order.
    pub fn effective_instruction_topics(
        &self,
        project_id: Option<&str>,
    ) -> Result<Vec<InstructionTopic>, Error> {
        Ok(self
            .effective_topic_entries(project_id)?
            .into_iter()
            .map(|entry| entry.topic)
            .collect())
    }

    /// Every topic that has effective instructions for the scope, with Workspace presence and
    /// Project `instruction_mode` metadata (without reading Document bodies).
    pub fn effective_topic_entries(
        &self,
        project_id: Option<&str>,
    ) -> Result<Vec<EffectiveTopicEntry>, Error> {
        self.read(|workspace| {
            if let Some(project_id) = project_id {
                crate::projects::find(&workspace.connection, project_id)?;
            }
            let mut ws_stmt = workspace.connection.prepare(
                "SELECT role FROM documents
                 WHERE role IS NOT NULL AND role <> 'workflow_guide'
                   AND project_id IS NULL AND trashed = 0",
            )?;
            let ws_roles = ws_stmt
                .query_map([], |row| row.get::<_, DocumentRole>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let mut proj_modes: std::collections::HashMap<InstructionTopic, InstructionMode> =
                std::collections::HashMap::new();
            if let Some(project_id) = project_id {
                let mut proj_stmt = workspace.connection.prepare(
                    "SELECT role, instruction_mode FROM documents
                     WHERE role IS NOT NULL AND role <> 'workflow_guide'
                       AND project_id = ?1 AND trashed = 0",
                )?;
                for row in proj_stmt.query_map([project_id], |row| {
                    Ok((
                        row.get::<_, DocumentRole>(0)?,
                        row.get::<_, Option<InstructionMode>>(1)?,
                    ))
                })? {
                    let (role, mode) = row?;
                    if let DocumentRole::Instructions(topic) = role {
                        proj_modes.insert(topic, mode.unwrap_or_default());
                    }
                }
            }
            Ok(InstructionTopic::ALL
                .into_iter()
                .filter_map(|topic| {
                    let has_workspace = ws_roles.contains(&DocumentRole::Instructions(topic));
                    let project_mode = proj_modes.get(&topic).copied();
                    (has_workspace || project_mode.is_some()).then_some(EffectiveTopicEntry {
                        topic,
                        has_workspace,
                        project_mode,
                    })
                })
                .collect())
        })
    }

    pub(crate) fn create_workflow_guide(&mut self) -> Result<Document, Error> {
        let first: bool = self.connection.query_row(
            "SELECT NOT EXISTS (SELECT 1 FROM documents WHERE role = 'workflow_guide' AND trashed = 0)",
            [],
            |row| row.get(0),
        )?;
        let body = workflow_guide_outline(&self.connection)?;
        let document = self.create_document_with_role(
            Some("Untitled guide"),
            None,
            &body,
            Some(DocumentRole::WorkflowGuide),
        )?;
        if first {
            self.choose_workflow_guide(Some(&document.id))?;
        }
        Ok(document)
    }

    pub(crate) fn create_topic_instructions(
        &mut self,
        topic: InstructionTopic,
    ) -> Result<Document, Error> {
        if let Some(id) = topic_document_id(&self.connection, topic)? {
            let document = self.show_document(&id)?;
            if document.trashed {
                return Err(Error::DocumentTrashed(id));
            }
            return Ok(document);
        }
        self.create_document_with_role(
            Some(topic.title()),
            None,
            topic.starter(),
            Some(DocumentRole::Instructions(topic)),
        )
    }

    pub(crate) fn choose_workflow_guide(&mut self, id: Option<&str>) -> Result<(), Error> {
        if let Some(id) = id {
            self.live_workflow_guide(id)?;
        }
        self.connection.execute(
            "UPDATE workspace_instructions SET active_guide_id = ?2, trashed_guide_id = NULL
             WHERE id = ?1 AND (active_guide_id IS NOT ?2 OR trashed_guide_id IS NOT NULL)",
            params![SETTINGS_ID, id],
        )?;
        Ok(())
    }

    /// Stop only the guide the caller named. A newer selection takes precedence.
    pub(crate) fn stop_workflow_guide(&mut self, id: &str) -> Result<(), Error> {
        self.connection.execute(
            "UPDATE workspace_instructions SET active_guide_id = NULL
             WHERE id = ?1 AND active_guide_id = ?2",
            params![SETTINGS_ID, id],
        )?;
        Ok(())
    }

    pub(crate) fn duplicate_workflow_guide(&mut self, id: &str) -> Result<Document, Error> {
        let guide = self.live_workflow_guide(id)?;
        let title = guide
            .title
            .as_deref()
            .filter(|title| !title.trim().is_empty())
            .unwrap_or(&guide.heading);
        let title = format!("{title} copy");
        self.create_document_with_role(
            Some(&title),
            guide.summary.as_deref(),
            &guide.body,
            Some(DocumentRole::WorkflowGuide),
        )
    }

    pub(crate) fn trash_workflow_guide(&mut self, id: &str) -> Result<(bool, Vec<String>), Error> {
        self.live_workflow_guide(id)?;
        let was_active = self.connection.query_row(
            "SELECT active_guide_id IS ?2 FROM workspace_instructions WHERE id = ?1",
            params![SETTINGS_ID, id],
            |row| row.get(0),
        )?;
        let mut statement = self
            .connection
            .prepare("SELECT id FROM projects WHERE workflow_guide_id = ?1 ORDER BY id")?;
        let project_ids = statement
            .query_map([id], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        self.set_document_trashed(id, true)?;
        Ok((was_active, project_ids))
    }

    pub(crate) fn undo_trash_workflow_guide(
        &mut self,
        id: &str,
        was_active: bool,
        project_ids: &[String],
    ) -> Result<Document, Error> {
        // Restoring the Document clears the Trash markers. Read them first so an
        // Undo only reselects the guide on Projects still carrying this choice
        // (including archived Projects whose choice was cleared when the shared guide was trashed).
        let projects = {
            let mut statement = self.connection.prepare(
                "SELECT id FROM projects WHERE trashed_workflow_guide_id = ?1
                 AND id IN (SELECT value FROM json_each(?2))",
            )?;
            statement
                .query_map(params![id, serde_json::to_string(project_ids)?], |row| {
                    row.get::<_, String>(0)
                })?
                .collect::<Result<Vec<_>, _>>()?
        };
        let guide = self.set_document_trashed(id, false)?;
        if guide.role != Some(DocumentRole::WorkflowGuide) {
            return Err(Error::NotWorkflowGuide(id.to_owned()));
        }
        if was_active {
            self.choose_workflow_guide(Some(id))?;
        }
        for project_id in projects {
            crate::sync::cancel_waiting_project_guide(&self.connection, &project_id)?;
            self.connection.execute(
                "UPDATE projects
                 SET workflow_guide_mode = 'guide',
                     workflow_guide_id = ?2,
                     trashed_workflow_guide_id = NULL
                 WHERE id = ?1",
                params![project_id, id],
            )?;
        }
        Ok(guide)
    }

    fn live_workflow_guide(&self, id: &str) -> Result<Document, Error> {
        let document = self.show_document(id)?;
        if document.trashed {
            return Err(Error::DocumentTrashed(id.to_owned()));
        }
        if document.role != Some(DocumentRole::WorkflowGuide) {
            return Err(Error::NotWorkflowGuide(id.to_owned()));
        }
        Ok(document)
    }
}

fn update_instruction_mode(
    connection: &Connection,
    id: &str,
    mode: InstructionMode,
) -> Result<(), Error> {
    connection.execute(
        "UPDATE documents
         SET instruction_mode = ?2,
             updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE id = ?1 AND instruction_mode IS NOT ?2",
        params![id, mode.as_str()],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_role_claims_keep_the_lower_guid_even_in_trash_and_preserve_both_documents() {
        for lower_arrives_first in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
            let mut documents = [
                workspace
                    .create_document(Some("First"), "The first body")
                    .unwrap(),
                workspace
                    .create_document(Some("Second"), "The second body")
                    .unwrap(),
            ];
            documents.sort_by(|a, b| a.id.cmp(&b.id));
            let [lower, higher] = &documents;
            workspace.set_document_trashed(&lower.id, true).unwrap();
            let (first, second) = if lower_arrives_first {
                (lower, higher)
            } else {
                (higher, lower)
            };
            let topic = InstructionTopic::Tickets;
            let role = Some(DocumentRole::Instructions(topic));
            let loser = workspace
                .in_write_scope(|workspace| {
                    assign_document_role(&workspace.connection, &first.id, role, None, None)?;
                    assign_document_role(&workspace.connection, &second.id, role, None, None)
                })
                .unwrap();

            assert_eq!(loser.as_deref(), Some(higher.id.as_str()));
            assert!(workspace.topic_instructions(topic).unwrap().is_none());
            let rows = workspace.instructions().unwrap().topics;
            assert_eq!(rows[0].document.id, lower.id);
            assert!(rows[0].trashed);
            assert_eq!(workspace.show_document(&lower.id).unwrap().body, lower.body);
            let demoted = workspace.show_document(&higher.id).unwrap();
            assert_eq!(demoted.role, None);
            assert_eq!(demoted.body, higher.body);
        }
    }

    #[test]
    fn project_topic_role_claims_tie_break_per_project_without_affecting_workspace_or_other_projects()
     {
        for lower_arrives_first in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
            let alpha_dir = dir.path().join("alpha");
            let beta_dir = dir.path().join("beta");
            std::fs::create_dir_all(&alpha_dir).unwrap();
            std::fs::create_dir_all(&beta_dir).unwrap();
            let alpha = workspace
                .create_project("Alpha", alpha_dir.to_str().unwrap())
                .unwrap();
            let beta = workspace
                .create_project("Beta", beta_dir.to_str().unwrap())
                .unwrap();

            let ws_doc = workspace
                .create_document(Some("Instructions for tickets"), "Workspace tickets")
                .unwrap();
            let beta_doc = workspace
                .create_document(Some("Instructions for tickets"), "Beta tickets")
                .unwrap();
            let mut docs = [
                workspace
                    .create_document(Some("Instructions for tickets"), "Alpha first")
                    .unwrap(),
                workspace
                    .create_document(Some("Instructions for tickets"), "Alpha second")
                    .unwrap(),
            ];
            docs.sort_by(|a, b| a.id.cmp(&b.id));
            let [lower, higher] = &docs;
            workspace.set_document_trashed(&lower.id, true).unwrap();
            let (first, second) = if lower_arrives_first {
                (lower, higher)
            } else {
                (higher, lower)
            };
            let topic = InstructionTopic::Tickets;
            let role = Some(DocumentRole::Instructions(topic));

            let loser = workspace
                .in_write_scope(|workspace| {
                    assign_document_role(&workspace.connection, &ws_doc.id, role, None, None)?;
                    assign_document_role(
                        &workspace.connection,
                        &beta_doc.id,
                        role,
                        Some(&beta.id),
                        Some(InstructionMode::Replace),
                    )?;
                    assign_document_role(
                        &workspace.connection,
                        &first.id,
                        role,
                        Some(&alpha.id),
                        Some(InstructionMode::Append),
                    )?;
                    assign_document_role(
                        &workspace.connection,
                        &second.id,
                        role,
                        Some(&alpha.id),
                        Some(InstructionMode::Replace),
                    )
                })
                .unwrap();

            assert_eq!(loser.as_deref(), Some(higher.id.as_str()));
            let winner = workspace.show_document(&lower.id).unwrap();
            assert_eq!(winner.role, role);
            assert_eq!(winner.project_id.as_deref(), Some(alpha.id.as_str()));
            assert!(winner.trashed);
            let demoted = workspace.show_document(&higher.id).unwrap();
            assert_eq!(demoted.role, None);
            assert_eq!(demoted.project_id, None);
            assert_eq!(demoted.instruction_mode, None);
            assert_eq!(demoted.body, higher.body);
            // Workspace and Beta topic docs were untouched.
            assert_eq!(workspace.show_document(&ws_doc.id).unwrap().role, role);
            assert_eq!(
                workspace
                    .show_document(&beta_doc.id)
                    .unwrap()
                    .project_id
                    .as_deref(),
                Some(beta.id.as_str())
            );
        }
    }
}
