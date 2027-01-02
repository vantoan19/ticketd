//! A Chat that continues another with an Agent on a different Chat app. A Chat never
//! changes its app, so the Agent answers in a new one that names the Chat it follows.
//! Its first message carries what was visibly said there, for the person to review or
//! leave out; no session, setting or saved fact of the earlier Chat comes along.

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::{NEW_DISCUSSION, THREAD_CHARS, chat::Recipient};
use crate::chats::{
    UNSENT_CHAT_INPUT,
    addressing::quoted,
    handover::{CLOSED_OPENING, PENDING_OPENING},
};
use crate::format::{ChangeToken::Moves, Storage, Table, named::Migration};
use crate::harnesses::{HARNESS_DESCRIPTORS, find_descriptor};
use crate::{ChatLink, ContextSection, ContextSectionKind, Error, Workspace};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "participation.chat_follow_ups",
        requires: &["participation.chat_requests"],
        apply: |tx| {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS chat_follow_ups (
                   chat_id TEXT NOT NULL PRIMARY KEY, follows_chat_id TEXT NOT NULL,
                   through INTEGER NOT NULL, request_id TEXT NOT NULL,
                   agent_id TEXT NOT NULL, agent_name TEXT NOT NULL);
                 CREATE INDEX IF NOT EXISTS chat_follow_ups_follows
                   ON chat_follow_ups(follows_chat_id);",
            )?;
            Ok(())
        },
        tables: &[Table::omitted(
            "chat_follow_ups",
            "which of this device's Chats continues another with an Agent",
            Moves,
        )],
    }],
};

/// A Chat on the other side of a follow-up, and the Agent it was started for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatFollowUp {
    pub chat_id: String,
    pub title: Option<String>,
    pub agent_name: String,
}

pub(super) struct Followed {
    chat_id: String,
    through: i64,
    request_id: String,
    pub(super) to: Recipient,
}

impl Workspace {
    /// Exactly what the first message of a Chat continuing `chat_id` with this Agent
    /// would supply, in order. Reads only.
    pub fn preview_chat_follow_up(
        &self,
        chat_id: &str,
        agent_id: &str,
        text: &str,
        adding: &[ChatLink],
        excluded: &[String],
    ) -> Result<Vec<ContextSection>, Error> {
        self.read(|workspace| {
            let agent = workspace.agent(agent_id)?;
            let project = workspace
                .resolve_chat_project_with(chat_id, adding)?
                .map(|project| project.id);
            let mut sections = workspace.guest_sections(
                &agent,
                project.as_deref(),
                agent.runs_with.harness.as_str(),
                text,
                excluded,
            )?;
            let through = workspace.last_chat_position(chat_id)?;
            sections.extend(workspace.earlier_chat(chat_id, through, excluded)?);
            // A Chat not created yet has no ID to name.
            workspace.as_sent(NEW_DISCUSSION, agent.id, sections)
        })
    }

    /// Records that the new Chat `chat_id` continues `follows` with this Agent, or with
    /// its harness alone where there is none, and addresses its first input, saved later under `request_id`. Repeating it changes
    /// nothing. It starts nothing.
    pub fn begin_chat_follow_up(
        &mut self,
        request_id: &str,
        chat_id: &str,
        follows: &str,
        agent_id: Option<&str>,
        excluded: &[String],
    ) -> Result<(), Error> {
        self.in_write_scope(|workspace| {
            if let Some(known) = workspace.chat_followed(chat_id)? {
                if known.chat_id != follows
                    || known.to.agent_id != agent_id.unwrap_or_default()
                    || known.request_id != request_id
                {
                    return Err(Error::RequestConflict(request_id.to_owned()));
                }
                return Ok(());
            }
            // With no saved Agent the harness answers, under its own name.
            let name = match agent_id {
                Some(id) => workspace.agent(id)?.name,
                None => {
                    let harness = workspace.chat(chat_id)?.harness;
                    find_descriptor(HARNESS_DESCRIPTORS, &harness)
                        .map_or(harness.clone(), |found| found.name.to_owned())
                }
            };
            let through = workspace.last_chat_position(follows)?;
            workspace.connection.execute(
                "INSERT INTO chat_follow_ups
                   (chat_id, follows_chat_id, through, request_id, agent_id, agent_name)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    chat_id,
                    follows,
                    through,
                    request_id,
                    agent_id.unwrap_or_default(),
                    name
                ],
            )?;
            Ok(())
        })?;
        self.prepare_chat_input(request_id, chat_id, agent_id, excluded)
    }

    pub(super) fn chat_followed(&self, chat_id: &str) -> Result<Option<Followed>, Error> {
        Ok(self
            .connection
            .query_row(
                "SELECT follows_chat_id, through, request_id, agent_id, agent_name
                 FROM chat_follow_ups WHERE chat_id = ?1",
                [chat_id],
                |row| {
                    Ok(Followed {
                        chat_id: row.get(0)?,
                        through: row.get(1)?,
                        request_id: row.get(2)?,
                        to: Recipient {
                            agent_id: row.get(3)?,
                            agent_name: row.get(4)?,
                        },
                    })
                },
            )
            .optional()?)
    }

    /// What the opening input of a follow-up carries of the earlier Chat; `None` for
    /// every other input.
    pub(super) fn carried_chat(
        &self,
        chat_id: &str,
        request_id: &str,
        excluded: &[String],
    ) -> Result<Option<ContextSection>, Error> {
        match self.chat_followed(chat_id)? {
            Some(followed) if followed.request_id == request_id => {
                self.earlier_chat(&followed.chat_id, followed.through, excluded)
            }
            _ => Ok(None),
        }
    }

    /// The Chat this one continues, and those that continue it, oldest first. Chats in
    /// Trash are left out.
    pub(super) fn chat_follow_ups(
        &self,
        chat_id: &str,
    ) -> Result<(Option<ChatFollowUp>, Vec<ChatFollowUp>), Error> {
        let read = |other: &str, this: &str| -> Result<Vec<ChatFollowUp>, Error> {
            Ok(self
                .connection
                .prepare(&format!(
                    "SELECT c.id, c.title, f.agent_name FROM chat_follow_ups f
                     JOIN chats c ON c.id = f.{other}
                     WHERE f.{this} = ?1 AND c.trashed = 0 ORDER BY f.rowid"
                ))?
                .query_map([chat_id], |row| {
                    Ok(ChatFollowUp {
                        chat_id: row.get(0)?,
                        title: row.get(1)?,
                        agent_name: row.get(2)?,
                    })
                })?
                .collect::<Result<_, _>>()?)
        };
        Ok((
            read("follows_chat_id", "chat_id")?.pop(),
            read("chat_id", "follows_chat_id")?,
        ))
    }

    pub(crate) fn last_chat_position(&self, chat_id: &str) -> Result<i64, Error> {
        Ok(self.connection.query_row(
            "SELECT COALESCE(MAX(position), 0) FROM chat_messages WHERE chat_id = ?1",
            [chat_id],
            |row| row.get(0),
        )?)
    }

    /// The messages and finished replies of a Chat as the person sees them, newest kept.
    pub(crate) fn earlier_chat(
        &self,
        chat_id: &str,
        through: i64,
        excluded: &[String],
    ) -> Result<Option<ContextSection>, Error> {
        let id = format!("chat:{chat_id}:earlier");
        if excluded.contains(&id) {
            return Ok(None);
        }
        // What came before a handoff was reviewed then and is not carried again.
        let since = crate::chats::handover::since_handover(&self.connection, chat_id)?;
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT m.id, m.role = 'user', m.text, m.position FROM chat_messages m
             WHERE m.chat_id = ?1 AND m.position <= ?2 AND m.position >= ?3
               AND m.sub_agent_id IS NULL
               AND m.complete = 1 AND trim(m.text) <> '' AND NOT ({UNSENT_CHAT_INPUT})
               AND NOT {PENDING_OPENING} AND NOT {CLOSED_OPENING}
             ORDER BY m.position DESC"
        ))?;
        let mut rows = statement.query(params![chat_id, through, since])?;
        let mut room = THREAD_CHARS;
        let mut tail: Vec<(String, bool, String, i64)> = Vec::new();
        while let Some(row) = rows.next()? {
            let text = row.get_ref(2)?.as_str().map_err(rusqlite::Error::from)?;
            let cut: String = text.chars().take(room).collect();
            room -= cut.chars().count();
            tail.push((row.get(0)?, row.get(1)?, cut, row.get(3)?));
            if room == 0 {
                break;
            }
        }
        drop(rows);
        drop(statement);
        if tail.is_empty() {
            return Ok(None);
        }
        tail.reverse();
        let has_replies = tail.iter().any(|(_, by_person, _, _)| !by_person);
        let asked_by_message: std::collections::HashMap<String, String> = if has_replies {
            self.chat_agent_inputs(chat_id)?
                .into_iter()
                .map(|input| (input.message_id, input.agent_name))
                .collect()
        } else {
            std::collections::HashMap::new()
        };
        let mut answering: Option<&str> = if let Some((_, false, _, first_pos)) = tail.first() {
            let preceding_user: Option<String> = self
                .connection
                .prepare_cached(&format!(
                    "SELECT m.id FROM chat_messages m
                     WHERE m.chat_id = ?1 AND m.position < ?2 AND m.role = 'user'
                       AND m.sub_agent_id IS NULL AND m.complete = 1
                       AND trim(m.text) <> '' AND NOT ({UNSENT_CHAT_INPUT})
                       AND NOT {PENDING_OPENING} AND NOT {CLOSED_OPENING}
                     ORDER BY m.position DESC LIMIT 1"
                ))?
                .query_row(params![chat_id, first_pos], |row| row.get(0))
                .optional()?;
            preceding_user
                .as_deref()
                .and_then(|msg_id| asked_by_message.get(msg_id))
                .map(String::as_str)
        } else {
            None
        };
        let mut kept = Vec::with_capacity(tail.len());
        for (message_id, by_person, cut, _) in &tail {
            let who = if *by_person {
                answering = asked_by_message.get(message_id).map(String::as_str);
                "The person"
            } else {
                answering.unwrap_or("The reply")
            };
            kept.push(format!("{who}:\n{}", quoted(cut)));
        }
        let shortened = if room == 0 {
            ", and older text is left out"
        } else {
            ""
        };
        Ok(Some(ContextSection::new(
            id,
            ContextSectionKind::TaskContext,
            format!(
                "What was said in the Chat this one continues. You were not in it{shortened}:\
                 \n\n{}",
                kept.join("\n\n")
            ),
        )))
    }
}
