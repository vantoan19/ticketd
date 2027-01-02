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
    migrations: &[
        Migration {
            id: "templates.saved",
            requires: &[],
            apply: migrate,
            tables: &[Table::omitted(
                "saved_templates",
                "your templates and drafts stay on this computer; their file is what travels",
                Moves,
            )],
        },
        super::builder::MIGRATION,
    ],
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
    /// The draft as it was before the changes its Chat made and nobody decided on.
    pub before: Option<Template>,
    /// What a draft still needs before it is a finished template.
    pub missing: Vec<TemplateMissing>,
}

const COLUMNS: &str = "id, draft, chat_id, revision, updated_at, body, before_chat";

fn row(row: &Row<'_>) -> rusqlite::Result<SavedTemplate> {
    let body: String = row.get(5)?;
    let draft: bool = row.get(1)?;
    let read = if draft {
        Template::read_draft
    } else {
        Template::read
    };
    let unreadable = |column| {
        move |error| {
            rusqlite::Error::FromSqlConversionFailure(
                column,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        }
    };
    let template = read(body.as_bytes()).map_err(unreadable(5))?;
    let before = row
        .get::<_, Option<String>>(6)?
        .map(|body| Template::read_draft(body.as_bytes()).map_err(unreadable(6)))
        .transpose()?;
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
        before,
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
        self.in_immediate_write(|workspace| workspace.write_draft(draft, chat, &body))
    }

    /// A person's save from the builder's window: the draft, and what it is still
    /// compared with. `None` once every change of the Chat is decided.
    pub fn review_template_draft(
        &mut self,
        draft: (&str, i64),
        template: &Template,
        before: Option<&Template>,
    ) -> Result<SavedTemplate, Error> {
        let body = template.write()?;
        let before = before.map(Template::write).transpose()?;
        self.in_immediate_write(|workspace| {
            let saved = workspace.write_draft(Some(draft), None, &body)?;
            workspace.connection.execute(
                "UPDATE saved_templates SET before_chat = ?2 WHERE id = ?1",
                params![saved.id, before],
            )?;
            workspace.saved_template(&saved.id)
        })
    }

    fn write_draft(
        &mut self,
        draft: Option<(&str, i64)>,
        chat: Option<&str>,
        body: &str,
    ) -> Result<SavedTemplate, Error> {
        // The Chat the connection acts for counts, whatever the caller says.
        let acting = super::builder::acting_builder(&self.connection)?;
        let chat = acting.as_deref().or(chat);
        super::builder::check_save(&self.connection, chat, draft.map(|(id, _)| id))?;
        let id = match draft {
            None => {
                let id = Uuid::new_v4().to_string();
                self.connection.execute(
                    &format!(
                        "INSERT INTO saved_templates (id, body, draft, chat_id, revision, updated_at)
                         VALUES (?1, ?2, 1, ?3, 1, {NOW})"
                    ),
                    params![id, body, chat],
                )?;
                id
            }
            Some((id, revision)) => {
                // A Chat's save keeps what was there before its first change.
                let saved = self.connection.execute(
                    &format!(
                        "UPDATE saved_templates SET
                             before_chat = CASE WHEN ?4 THEN coalesce(before_chat, body)
                                 ELSE before_chat END,
                             body = ?3, revision = revision + 1, updated_at = {NOW}
                         WHERE id = ?1 AND revision = ?2 AND draft"
                    ),
                    params![id, revision, body, chat.is_some()],
                )?;
                if saved == 0 {
                    return Err(refusal(
                        "The draft changed since you read it. Read it again, then make your change.",
                    ));
                }
                id.to_owned()
            }
        };
        self.saved_template(&id)
    }

    /// Removes one of your templates or drafts. A file you shared stays where it is.
    /// Answers what it removed, if it could be read, so that Undo can put it back.
    pub fn delete_saved_template(&mut self, id: &str) -> Result<Option<SavedTemplate>, Error> {
        self.in_immediate_write(|workspace| {
            super::builder::refuse_builder(&workspace.connection)?;
            let removed = workspace.saved_template(id).ok();
            workspace
                .connection
                .execute("DELETE FROM saved_templates WHERE id = ?1", [id])?;
            Ok(removed)
        })
    }

    /// Puts a deleted draft back as it was: the same draft, with its Chat and the changes
    /// nobody has decided on. A builder's Chat stays limited to it all along, since that
    /// is kept beside the drafts and not on them.
    pub fn restore_template_draft(
        &mut self,
        id: &str,
        revision: i64,
        chat: Option<&str>,
        template: &Template,
        before: Option<&Template>,
    ) -> Result<(), Error> {
        let body = template.write()?;
        let before = before.map(Template::write).transpose()?;
        self.in_immediate_write(|workspace| {
            super::builder::refuse_builder(&workspace.connection)?;
            // One revision on, so that a save read before the delete is still refused.
            let restored = workspace.connection.execute(
                &format!(
                    "INSERT INTO saved_templates
                         (id, body, draft, chat_id, revision, updated_at, before_chat)
                     VALUES (?1, ?2, 1, ?3, ?4 + 1, {NOW}, ?5)
                     ON CONFLICT(id) DO NOTHING"
                ),
                params![id, body, chat, revision, before],
            )?;
            if restored == 0 {
                return Err(refusal("That draft is already there."));
            }
            Ok(())
        })
    }
}
