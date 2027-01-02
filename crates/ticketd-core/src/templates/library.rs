//! Your own templates and drafts. They stay on this computer: what travels is the file.

use rusqlite::{OptionalExtension, Row, Transaction, params};
use serde::Serialize;
use uuid::Uuid;

use crate::format::named::Migration;
use crate::format::{ChangeToken::Moves, Storage, Table};
use crate::{Error, Workspace};

use super::{Template, TemplateMissing, refusal};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "templates.saved",
        requires: &[],
        apply: migrate,
        tables: &[Table::omitted(
            "saved_templates",
            "your templates and drafts stay on this computer; their file is what travels",
            Moves,
        )],
    }],
};

fn migrate(connection: &Transaction<'_>) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE saved_templates (
             id TEXT NOT NULL PRIMARY KEY, body TEXT NOT NULL, draft INTEGER NOT NULL,
             chat_id TEXT, revision INTEGER NOT NULL, updated_at TEXT NOT NULL);",
    )?;
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct SavedTemplate {
    pub id: String,
    /// Still being built; not yet one of yours.
    pub draft: bool,
    /// The Chat that builds this draft.
    pub chat_id: Option<String>,
    /// Goes up with each save. A save names the one it read.
    pub revision: i64,
    pub updated_at: String,
    pub template: Template,
    /// What a draft still needs before it is a finished template.
    pub missing: Vec<TemplateMissing>,
}

const COLUMNS: &str = "id, draft, chat_id, revision, updated_at, body";

fn row(row: &Row<'_>) -> rusqlite::Result<SavedTemplate> {
    let body: String = row.get(5)?;
    let draft: bool = row.get(1)?;
    let read = if draft {
        Template::read_draft
    } else {
        Template::read
    };
    let template = read(body.as_bytes()).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(error))
    })?;
    Ok(SavedTemplate {
        id: row.get(0)?,
        draft,
        chat_id: row.get(2)?,
        revision: row.get(3)?,
        updated_at: row.get(4)?,
        missing: if draft {
            template.missing()
        } else {
            Vec::new()
        },
        template,
    })
}

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";

impl Workspace {
    /// Your templates and drafts, the newest first.
    pub fn saved_templates(&self) -> Result<Vec<SavedTemplate>, Error> {
        self.read(|workspace| {
            Ok(workspace
                .connection
                .prepare_cached(&format!(
                    "SELECT {COLUMNS} FROM saved_templates ORDER BY updated_at DESC, id"
                ))?
                .query_map([], row)?
                .collect::<Result<_, _>>()?)
        })
    }

    pub fn saved_template(&self, id: &str) -> Result<SavedTemplate, Error> {
        self.connection
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM saved_templates WHERE id = ?1"
            ))?
            .query_row([id], row)
            .optional()?
            .ok_or_else(|| refusal("That template is not on this computer."))
    }

    /// The draft that a Chat builds, if it has one.
    pub fn chat_template_draft(&self, chat: &str) -> Result<Option<SavedTemplate>, Error> {
        Ok(self
            .connection
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM saved_templates WHERE draft AND chat_id = ?1"
            ))?
            .query_row([chat], row)
            .optional()?)
    }

    /// Puts a template under Yours. The same one again changes nothing.
    pub fn keep_template(&mut self, template: &Template) -> Result<SavedTemplate, Error> {
        template
            .validate()
            .map_err(|error| refusal(error.to_string()))?;
        let body = template.write()?;
        self.in_immediate_write(|workspace| {
            let existing = workspace
                .connection
                .prepare_cached("SELECT id FROM saved_templates WHERE NOT draft AND body = ?1")?
                .query_row([&body], |row| row.get::<_, String>(0))
                .optional()?;
            let id = match existing {
                Some(id) => id,
                None => {
                    let id = Uuid::new_v4().to_string();
                    workspace.connection.execute(
                        &format!(
                            "INSERT INTO saved_templates (id, body, draft, chat_id, revision, updated_at)
                             VALUES (?1, ?2, 0, NULL, 1, {NOW})"
                        ),
                        params![id, body],
                    )?;
                    id
                }
            };
            workspace.saved_template(&id)
        })
    }

    /// Saves a draft, finished or not: a new one without `draft`, else the one at
    /// `revision`. Refused when somebody else, such as its Chat, saved it since. It adds
    /// nothing to the Workspace.
    pub fn save_template_draft(
        &mut self,
        draft: Option<(&str, i64)>,
        chat: Option<&str>,
        template: &Template,
    ) -> Result<SavedTemplate, Error> {
        let body = template.write()?;
        self.in_immediate_write(|workspace| {
            let id = match draft {
                None => {
                    let id = Uuid::new_v4().to_string();
                    workspace.connection.execute(
                        &format!(
                            "INSERT INTO saved_templates (id, body, draft, chat_id, revision, updated_at)
                             VALUES (?1, ?2, 1, ?3, 1, {NOW})"
                        ),
                        params![id, body, chat],
                    )?;
                    id
                }
                Some((id, revision)) => {
                    let saved = workspace.connection.execute(
                        &format!(
                            "UPDATE saved_templates SET body = ?3, revision = revision + 1,
                                 updated_at = {NOW}
                             WHERE id = ?1 AND revision = ?2 AND draft"
                        ),
                        params![id, revision, body],
                    )?;
                    if saved == 0 {
                        return Err(refusal(
                            "The draft changed since you read it. Read it again, then make your change.",
                        ));
                    }
                    id.to_owned()
                }
            };
            workspace.saved_template(&id)
        })
    }

    /// Removes one of your templates or drafts. A file you shared stays where it is.
    pub fn delete_saved_template(&mut self, id: &str) -> Result<(), Error> {
        self.in_immediate_write(|workspace| {
            workspace
                .connection
                .execute("DELETE FROM saved_templates WHERE id = ?1", [id])?;
            Ok(())
        })
    }
}
