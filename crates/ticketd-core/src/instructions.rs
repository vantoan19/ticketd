use crate::documents::{summary_columns, summary_from_row};
use crate::{Document, DocumentPatch, DocumentSummary, Error, Workspace};
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ValueRef};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstructionTopic {
    Tickets,
    Updates,
    Documents,
    Files,
    Evidence,
    Plans,
}

impl InstructionTopic {
    pub const ALL: [Self; 6] = [
        Self::Tickets,
        Self::Updates,
        Self::Documents,
        Self::Files,
        Self::Evidence,
        Self::Plans,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tickets => "tickets",
            Self::Updates => "updates",
            Self::Documents => "documents",
            Self::Files => "files",
            Self::Evidence => "evidence",
            Self::Plans => "plans",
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
                "- Attach before and after screenshots for UI changes.\n- Name files after what they show.\n- Never attach secrets or customer data."
            }
            Self::Evidence => {
                "- Record the branch and the pull request.\n- Record each check you ran, with its result.\n- Say when you skipped a check, and why."
            }
            Self::Plans => {
                "- One Plan per feature, with its spec as a Document.\n- Break work into tickets an agent can finish in a day.\n- Mark what blocks what."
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

/// Which saved instructions a caller intends to read or edit.
pub enum InstructionTarget<'a> {
    ActiveGuide,
    WorkflowGuide(&'a str),
    Topic(InstructionTopic),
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

/// Assign a role to a Document inside a locked write. If two Documents claim the same
/// topic, the lower GUID keeps it even in Trash. Return the losing ID so sync can
/// publish the demotion if the losing Document was a different record.
pub(crate) fn assign_document_role(
    connection: &Connection,
    id: &str,
    role: Option<DocumentRole>,
) -> Result<Option<String>, Error> {
    let mut key = role.map(DocumentRole::as_str);
    let mut loser = None;
    if let Some(DocumentRole::Instructions(topic)) = role
        && let Some(other) = topic_document_id(connection, topic)?
        && other != id
    {
        if other.as_str() < id {
            key = None;
            loser = Some(id.to_owned());
        } else {
            write_role(connection, &other, None)?;
            loser = Some(other);
        }
    }
    write_role(connection, id, key)?;
    Ok(loser)
}

fn write_role(connection: &Connection, id: &str, key: Option<&str>) -> Result<(), Error> {
    connection.execute(
        "UPDATE documents SET role = ?2, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?1 AND role IS NOT ?2",
        params![id, key],
    )?;
    Ok(())
}

fn topic_document_id(
    connection: &Connection,
    topic: InstructionTopic,
) -> Result<Option<String>, Error> {
    Ok(connection
        .query_row(
            "SELECT id FROM documents WHERE role = ?1",
            [topic.as_str()],
            |row| row.get(0),
        )
        .optional()?)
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
        self.read(|workspace| {
            let (active_guide_id, trashed_guide_id): (Option<String>, Option<String>) =
                workspace.connection.query_row(
                    "SELECT active_guide_id, trashed_guide_id FROM workspace_instructions WHERE id = ?1",
                    [SETTINGS_ID],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?;
            let columns = summary_columns();
            let mut statement = workspace.connection.prepare(&format!(
                "SELECT {columns} FROM documents d WHERE d.role = 'workflow_guide' AND d.trashed = 0 ORDER BY lower(d.title), d.id"
            ))?;
            let guides = statement
                .query_map([], |row| summary_from_row(row, None))?
                .collect::<Result<_, _>>()?;
            let trashed_guide = trashed_guide_id
                .map(|id| workspace.document_row(&id))
                .transpose()?;
            let mut topics = Vec::new();
            for topic in InstructionTopic::ALL {
                if let Some(id) = topic_document_id(&workspace.connection, topic)? {
                    let document = workspace.show_document(&id)?;
                    topics.push(TopicInstructions {
                        topic,
                        document: workspace.document_row(&id)?,
                        trashed: document.trashed,
                        first_line: crate::derive_heading(&document.body).unwrap_or_default(),
                    });
                }
            }
            Ok(WorkspaceInstructions {
                guides,
                active_guide_id,
                trashed_guide,
                topics,
            })
        })
    }

    pub fn active_workflow_guide(&self) -> Result<Option<Document>, Error> {
        self.read(|workspace| {
            let id: Option<String> = workspace.connection.query_row(
                "SELECT active_guide_id FROM workspace_instructions WHERE id = ?1",
                [SETTINGS_ID],
                |row| row.get(0),
            )?;
            id.map(|id| workspace.show_document(&id)).transpose()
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

    pub fn read_instruction(
        &self,
        target: InstructionTarget<'_>,
    ) -> Result<Option<InstructionDocument>, Error> {
        let document = match target {
            InstructionTarget::ActiveGuide => self.active_workflow_guide()?,
            InstructionTarget::WorkflowGuide(id) => Some(self.live_workflow_guide(id)?),
            InstructionTarget::Topic(topic) => self.topic_instructions(topic)?,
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
        self.in_write_scope(|workspace| {
            let current = workspace
                .read_instruction(target)?
                .filter(|current| current.document.id == expected_id)
                .ok_or(Error::InstructionTargetChanged)?;
            if current.revision != expected_revision {
                return Err(Error::DocumentChanged(current.document.id));
            }
            let saved = workspace.change_document(
                &current.document.id,
                DocumentPatch {
                    body: Some(body),
                    ..DocumentPatch::default()
                },
            )?;
            InstructionDocument::new(saved)
        })
    }

    /// The topics agents can read, without reading their Document bodies.
    pub fn instruction_topics(&self) -> Result<Vec<InstructionTopic>, Error> {
        let mut statement = self.connection.prepare(
            "SELECT role FROM documents WHERE role IS NOT NULL AND role <> 'workflow_guide' AND trashed = 0",
        )?;
        let roles = statement
            .query_map([], |row| row.get::<_, DocumentRole>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(InstructionTopic::ALL
            .into_iter()
            .filter(|topic| roles.contains(&DocumentRole::Instructions(*topic)))
            .collect())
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

    pub(crate) fn choose_workflow_guide(&self, id: Option<&str>) -> Result<(), Error> {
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
    pub(crate) fn stop_workflow_guide(&self, id: &str) -> Result<(), Error> {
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

    pub(crate) fn trash_workflow_guide(&mut self, id: &str) -> Result<bool, Error> {
        self.live_workflow_guide(id)?;
        let was_active = self.connection.query_row(
            "SELECT active_guide_id IS ?2 FROM workspace_instructions WHERE id = ?1",
            params![SETTINGS_ID, id],
            |row| row.get(0),
        )?;
        self.set_document_trashed(id, true)?;
        Ok(was_active)
    }

    pub(crate) fn undo_trash_workflow_guide(
        &mut self,
        id: &str,
        was_active: bool,
    ) -> Result<Document, Error> {
        let guide = self.set_document_trashed(id, false)?;
        if guide.role != Some(DocumentRole::WorkflowGuide) {
            return Err(Error::NotWorkflowGuide(id.to_owned()));
        }
        if was_active {
            self.choose_workflow_guide(Some(id))?;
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
                    assign_document_role(&workspace.connection, &first.id, role)?;
                    assign_document_role(&workspace.connection, &second.id, role)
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
}
