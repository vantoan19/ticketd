use chrono::{Local, NaiveDate};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    PlanningHelper, TodayAction, TodayBucket, TodayChange, TodayTodo, invalid, load_tick,
    load_todo,
    planning::{begin_planning_turn_in, planning_changed},
};
use crate::format::{ChangeToken, Table, named::Migration};
use crate::{
    ChatInteractionKind, ChatItem, ChatLinkKind, Error, Ticket, TicketPatch, Workspace,
    WriteRequest, WriteResult, write_scope,
};

pub(crate) const MIGRATION: Migration = Migration {
    id: "today.conversation",
    requires: &["today.planning"],
    apply: |tx| {
        tx.execute_batch(
            "CREATE TABLE today_planning_messages (
                turn_id TEXT PRIMARY KEY REFERENCES today_planning_turns(id) ON DELETE CASCADE,
                message TEXT NOT NULL, before_position INTEGER NOT NULL, direct INTEGER NOT NULL,
                next_step TEXT, undone INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE today_planning_actions (
                id TEXT PRIMARY KEY, turn_id TEXT NOT NULL REFERENCES today_planning_turns(id) ON DELETE CASCADE,
                action TEXT NOT NULL, state TEXT NOT NULL, outcome TEXT
            );
            CREATE TABLE today_chat_suggestions (
                id TEXT PRIMARY KEY, chat_id TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
                day TEXT NOT NULL, target TEXT NOT NULL, reason TEXT NOT NULL,
                recipient TEXT NOT NULL, helper_name TEXT NOT NULL, state TEXT NOT NULL,
                turn_id TEXT REFERENCES today_planning_turns(id) ON DELETE CASCADE, todo_id TEXT NOT NULL
            );",
        )?;
        Ok(())
    },
    tables: &[
        Table::omitted(
            "today_planning_messages",
            "the device-local planning conversation",
            ChangeToken::Unchanged,
        ),
        Table::omitted(
            "today_planning_actions",
            "requests for the local Chat host",
            ChangeToken::Unchanged,
        ),
        Table::omitted(
            "today_chat_suggestions",
            "local suggestions from other Chats",
            ChangeToken::Unchanged,
        ),
    ],
};

pub(super) const SUGGESTION_REVISIONS: Migration = Migration {
    id: "today.suggestion_revisions",
    requires: &["today.conversation"],
    apply: |tx| {
        tx.execute(
            "ALTER TABLE today_chat_suggestions ADD COLUMN todo_revision TEXT",
            [],
        )?;
        Ok(())
    },
    tables: &[],
};

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PlanningAction {
    Give {
        row: String,
        revision: String,
        to: PlanningHelper,
    },
    Answer {
        chat: String,
        question: String,
        text: String,
    },
}

#[derive(Serialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum PlanningTicketWrite {
    Create {
        title: String,
        project_id: Option<String>,
        plan_id: Option<String>,
        fields: std::collections::BTreeMap<String, serde_json::Value>,
    },
    Change {
        reference: String,
        patch: Box<TicketPatch>,
    },
}

impl PlanningTicketWrite {
    fn authorized_by(&self, message: &str) -> Result<bool, Error> {
        match self {
            Self::Create {
                title,
                project_id,
                plan_id,
                fields,
            } => {
                let Some(requested) = directive(
                    message,
                    &[
                        "create a ticket called ",
                        "create ticket called ",
                        "create ticket ",
                        "create a ticket ",
                        "make a ticket ",
                    ],
                ) else {
                    return Ok(false);
                };
                Ok(project_id.is_none()
                    && plan_id.is_none()
                    && fields.is_empty()
                    && planning_value(requested) == title)
            }
            Self::Change { reference, patch } => {
                let Some((requested, edit)) = directive(message, &["change ", "edit ", "update "])
                    .and_then(|value| value.split_once(char::is_whitespace))
                else {
                    return Ok(false);
                };
                if !requested.eq_ignore_ascii_case(reference) {
                    return Ok(false);
                }
                let mut expected = TicketPatch::default();
                if let Some(value) = directive(edit, &["title to "]) {
                    expected.title = Some(planning_value(value).to_owned());
                } else if let Some(value) = directive(edit, &["body to "]) {
                    expected.body = Some(planning_value(value).to_owned());
                } else if let Some(value) = directive(edit, &["status to "]) {
                    expected.project_status = Some(planning_value(value).to_owned());
                } else {
                    return Ok(false);
                }
                Ok(serde_json::to_value(&expected)? == serde_json::to_value(patch)?)
            }
        }
    }
}

fn planning_value(value: &str) -> &str {
    let value = value.trim();
    value
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .or_else(|| {
            value
                .strip_prefix('“')
                .and_then(|inner| inner.strip_suffix('”'))
        })
        .unwrap_or(value)
}

#[derive(Debug, Serialize)]
pub struct PlanningQuestion {
    pub chat_id: String,
    pub chat_title: String,
    pub reference: Option<String>,
    pub id: String,
    pub prompt: String,
}

#[derive(Default, Serialize)]
pub struct PlanningConversation {
    pub reply: Option<String>,
    pub options: Vec<String>,
    pub next_step: Option<String>,
    pub changes: Vec<String>,
    pub actions: Vec<String>,
    pub can_undo: bool,
}

#[derive(Serialize)]
pub struct PlanningUndo {
    pub restored: usize,
    pub skipped: usize,
}

pub(super) fn planning_writer(connection: &Connection) -> Result<Option<(String, String)>, Error> {
    let ready: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_temp_master WHERE name = 'today_planning_writer')",
        [],
        |row| row.get(0),
    )?;
    if !ready {
        return Ok(None);
    }
    Ok(connection
        .query_row("SELECT chat, claim FROM today_planning_writer", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?)
}

impl Workspace {
    pub fn begin_planning_message(
        &mut self,
        chat: &str,
        message: &str,
        direct: bool,
    ) -> Result<String, Error> {
        let message = message.trim();
        if message.is_empty() || message.len() > 16_000 {
            return Err(invalid("write a planning message under 16,000 bytes"));
        }
        self.in_immediate_write(|workspace| {
            crate::chats::handover::require_unheld(&workspace.connection, chat)?;
            let claim = begin_planning_turn_in(&workspace.connection, chat)?;
            workspace.connection.execute(
                "INSERT INTO today_planning_messages(turn_id, message, direct, before_position)
                 SELECT ?1, ?2, ?3, COALESCE(MAX(position), 0) FROM chat_messages WHERE chat_id = ?4",
                params![claim, message, direct, chat],
            )?;
            Ok(claim)
        })
    }

    pub fn active_planning_message(
        &self,
        chat: &str,
        claim: &str,
    ) -> Result<Option<String>, Error> {
        if !self.planning_has_claim(chat, claim)? {
            return Err(invalid("this planning turn is no longer active"));
        }
        Ok(self
            .connection
            .query_row(
                "SELECT message FROM today_planning_messages WHERE turn_id = ?1",
                [claim],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn act_for_planning_turn(&self, chat: &str, claim: &str) -> Result<(), Error> {
        self.active_planning_message(chat, claim)?;
        self.connection.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS today_planning_writer (chat TEXT NOT NULL, claim TEXT NOT NULL);
             DELETE FROM today_planning_writer;",
        )?;
        self.connection.execute(
            "INSERT INTO today_planning_writer VALUES(?1, ?2)",
            params![chat, claim],
        )?;
        Ok(())
    }

    pub(crate) fn check_planning_write(&self, request: &WriteRequest) -> Result<(), Error> {
        let Some((chat, claim)) = planning_writer(&self.connection)? else {
            return Ok(());
        };
        if self.active_planning_message(&chat, &claim)?.is_some()
            && matches!(
                request,
                WriteRequest::Today {
                    action: TodayAction::Add { .. }
                        | TodayAction::Change { .. }
                        | TodayAction::Done { .. }
                        | TodayAction::Remove { .. }
                }
            )
        {
            Ok(())
        } else {
            Err(invalid("this write is unavailable in the planning turn"))
        }
    }

    pub fn planning_ticket_write(
        &mut self,
        chat: &str,
        claim: &str,
        write: PlanningTicketWrite,
    ) -> Result<Ticket, Error> {
        self.in_immediate_write(|workspace| {
            let request = workspace.direct_planning_request(chat, claim)?;
            let canonical = serde_json::to_string(&write)?;
            if !write.authorized_by(&request)? {
                return Err(invalid(
                    "ask the person to name the exact ticket and change in their message",
                ));
            }

            let request_id = format!("planning-ticket:{claim}");
            if let Some(WriteResult::Ticket(saved)) =
                write_scope::replay_outcome(&workspace.connection, &request_id, &canonical)?
            {
                return Ok(saved);
            }
            let (before, saved) = match write {
                PlanningTicketWrite::Create {
                    title,
                    project_id,
                    plan_id,
                    fields,
                } => (
                    None,
                    workspace.create_ticket_with_fields(
                        &title,
                        project_id.as_deref(),
                        plan_id.as_deref(),
                        fields,
                    )?,
                ),
                PlanningTicketWrite::Change { reference, patch } => (
                    Some(workspace.show_ticket(&reference)?),
                    workspace.change_ticket(&reference, *patch)?,
                ),
            };
            write_scope::save_outcome(
                &workspace.connection,
                &request_id,
                &canonical,
                &WriteResult::Ticket(saved.clone()),
            )?;
            if before.as_ref() != Some(&saved) {
                let verb = if before.is_some() {
                    "Changed"
                } else {
                    "Created"
                };
                let outcome = format!("{verb} {} · {}", saved.reference, saved.title);
                let receipt = serde_json::json!({ "kind": "ticket", "ticket": saved.id });
                workspace.connection.execute(
                    "INSERT INTO today_planning_actions VALUES(?1, ?2, ?3, 'finished', ?4)",
                    params![
                        Uuid::new_v4().to_string(),
                        claim,
                        receipt.to_string(),
                        outcome
                    ],
                )?;
            }
            Ok(saved)
        })
    }

    fn direct_planning_request(&self, chat: &str, claim: &str) -> Result<String, Error> {
        if !self.planning_has_claim(chat, claim)? {
            return Err(invalid("this planning turn is no longer active"));
        }
        self.connection
            .query_row(
                "SELECT message FROM today_planning_messages WHERE turn_id = ?1 AND direct = 1",
                [claim],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| invalid("the person must request this in their own planning message"))
    }

    pub fn record_planning_options(
        &mut self,
        chat: &str,
        claim: &str,
        question: &str,
        options: &[String],
    ) -> Result<(), Error> {
        if options.len() > 6
            || options
                .iter()
                .any(|s| s.trim().is_empty() || s.len() > 200 || s.contains('\n'))
        {
            return Err(invalid("offer up to six short answers on one line each"));
        }
        if question.contains('\n') {
            return Err(invalid("write the question on one line"));
        }
        // Questions are one value so older suggestion turns and conversation turns read them the same way.
        let question = std::iter::once(question.trim())
            .chain(options.iter().map(|value| value.trim()))
            .collect::<Vec<_>>()
            .join("\n");
        self.record_planning_question(chat, claim, &question)
    }

    pub fn record_planning_next(
        &mut self,
        chat: &str,
        claim: &str,
        step: &str,
    ) -> Result<(), Error> {
        let step = step.trim();
        if step.is_empty() || step.len() > 160 || step.contains('\n') {
            return Err(invalid("give the list edit a short label"));
        }
        self.in_immediate_write(|workspace| {
            if workspace.active_planning_message(chat, claim)?.is_none() {
                return Err(invalid(
                    "a list edit can only be offered in a planning conversation",
                ));
            }
            workspace.connection.execute(
                "UPDATE today_planning_messages SET next_step = ?2 WHERE turn_id = ?1",
                params![claim, step],
            )?;
            Ok(())
        })
    }

    pub fn planning_conversation(
        &self,
        turn: &super::PlanningTurn,
    ) -> Result<PlanningConversation, Error> {
        let mut result = PlanningConversation {
            options: turn
                .question
                .as_deref()
                .into_iter()
                .flat_map(|question| question.lines().skip(1).map(str::to_owned))
                .collect(),
            ..PlanningConversation::default()
        };
        if turn.message.is_none() {
            return Ok(result);
        }
        let (position, next_step, undone): (i64, Option<String>, bool) = self.connection.query_row(
            "SELECT before_position, next_step, undone FROM today_planning_messages WHERE turn_id = ?1",
            [&turn.id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        if turn.state == "finished" {
            result.next_step = next_step;
            let mut query = self.connection.prepare_cached(
                "SELECT text FROM chat_messages WHERE chat_id = ?1 AND position > ?2 AND role = 'assistant'
                 AND complete = 1 AND sub_agent_id IS NULL AND native_sub_agent_run_id IS NULL
                 ORDER BY position DESC LIMIT 1",
            )?;
            result.reply = query
                .query_row(params![turn.chat_id, position], |row| row.get(0))
                .optional()?;
        }
        let changes = if undone {
            Vec::new()
        } else {
            self.today_changes_for_turn(&turn.chat_id, &turn.id)?
        };
        result.changes = changes
            .iter()
            .map(|(_, change)| change_label(change))
            .collect();
        result.can_undo = !undone && !changes.is_empty() && turn.state != "working";
        let mut queries = self.connection.prepare_cached(
            "SELECT outcome FROM today_planning_actions WHERE turn_id = ?1 AND outcome IS NOT NULL ORDER BY rowid",
        )?;
        result.actions = queries
            .query_map([&turn.id], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(result)
    }

    /// The button/menu label comes from the persisted turn, never caller-supplied prompt text.
    pub fn planning_choice(
        &self,
        day: NaiveDate,
        claim: &str,
        option: Option<usize>,
    ) -> Result<(PlanningHelper, String), Error> {
        let turn = self
            .latest_planning_turn(day)?
            .filter(|turn| turn.id == claim && turn.state == "finished")
            .ok_or_else(|| invalid("that planning reply is no longer current"))?;
        let saved = self.planning_conversation(&turn)?;
        let message = if let Some(option) = option {
            saved.options.get(option).cloned()
        } else {
            saved.next_step
        }
        .ok_or_else(|| invalid("that planning choice is no longer available"))?;
        Ok((turn.helper, message))
    }

    pub fn planning_questions(&self) -> Result<Vec<PlanningQuestion>, Error> {
        let mut query = self.connection.prepare_cached(
            "SELECT DISTINCT c.id FROM chats c JOIN chat_interactions i ON i.chat_id = c.id
             WHERE c.trashed = 0 AND c.archived = 0 AND i.kind = 'question' AND i.state = 'pending'
               AND c.id NOT IN (SELECT chat_id FROM today_planning_chats) ORDER BY c.id",
        )?;
        let ids = query
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut questions = Vec::new();
        for chat_id in ids {
            let chat = self.chat(&chat_id)?;
            let reference = chat
                .links
                .iter()
                .find(|link| link.kind == ChatLinkKind::Ticket)
                .map(|link| self.show_ticket(&link.id).map(|ticket| ticket.reference))
                .transpose()?;
            for item in self.chat_pending_interactions(&chat_id)? {
                if let ChatItem::Interaction(request) = item
                    && request.kind == ChatInteractionKind::Question
                {
                    questions.push(PlanningQuestion {
                        chat_id: chat_id.clone(),
                        reference: reference.clone(),
                        chat_title: chat.title.clone().unwrap_or_else(|| "Chat".to_owned()),
                        id: request.id,
                        prompt: request.prompt,
                    });
                }
            }
        }
        Ok(questions)
    }

    pub fn request_planning_answer(
        &mut self,
        chat: &str,
        claim: &str,
        id: Uuid,
        row: &str,
        text: &str,
    ) -> Result<(), Error> {
        self.in_immediate_write(|workspace| {
            let message = workspace.direct_planning_request(chat, claim)?;
            let Some((target, answer)) = directive(&message, &["answer ", "reply to ", "tell "])
                .and_then(|tail| tail.split_once(':'))
                .filter(|(_, answer)| {
                    !text.trim().is_empty() && text.len() <= 16_000 && answer.trim() == text.trim()
                })
            else {
                return Err(invalid(
                    "ask the person to name the Chat and supply the answer after a colon",
                ));
            };
            let questions = workspace.planning_questions()?;
            let by_request = questions
                .iter()
                .find(|question| alias(target) == question.id);
            let mut by_chat = questions.iter().filter(|question| {
                same_words(target, &question.chat_id)
                    || question
                        .reference
                        .as_deref()
                        .is_some_and(|reference| same_words(target, reference))
            });
            let question = by_request
                .or_else(|| match by_chat.next() {
                    Some(first) => by_chat.next().is_none().then_some(first),
                    None => unique(
                        questions
                            .iter()
                            .filter(|question| same_words(target, &question.chat_title)),
                    ),
                })
                .filter(|question| {
                    question.id == row
                        || question.chat_id == row
                        || question
                            .reference
                            .as_deref()
                            .is_some_and(|reference| reference.eq_ignore_ascii_case(row))
                })
                .ok_or_else(|| {
                    invalid("ask the person to name a single pending question by its request ID")
                })?;
            let text = answer.trim().to_owned();
            workspace.save_planning_action(
                claim,
                id,
                &PlanningAction::Answer {
                    chat: question.chat_id.clone(),
                    question: question.id.clone(),
                    text,
                },
            )
        })
    }

    pub fn request_planning_give(
        &mut self,
        chat: &str,
        claim: Option<&str>,
        id: Uuid,
        row: &str,
        recipient: &str,
    ) -> Result<bool, Error> {
        self.in_immediate_write(|workspace| {
            let to = if crate::harnesses::descriptor(recipient).is_some() {
                PlanningHelper::App {
                    id: recipient.to_owned(),
                }
            } else {
                PlanningHelper::Agent {
                    id: workspace.find_agent(recipient)?.id,
                }
            };
            let todo = workspace.today_todo_for_start(row)?;
            if let Some(claim) = claim {
                if !workspace.planning_has_claim(chat, claim)? {
                    return Err(invalid("this planning turn is no longer active"));
                }
                let direct: Option<String> = workspace.connection.query_row(
                    "SELECT message FROM today_planning_messages WHERE turn_id = ?1 AND direct = 1",
                    [claim], |row| row.get(0),
                ).optional()?;
                if let Some(message) = direct {
                    let requested =
                        directive(&message, &["give ", "start ", "assign ", "delegate "]).and_then(
                            |tail| {
                                tail.rsplit_once(" to ")
                                    .or_else(|| tail.rsplit_once(" with "))
                            },
                        );
                    let allowed = if let Some((target, recipient)) = requested {
                        workspace.authorizes_todo_target(target, &todo)?
                            && workspace.authorizes_recipient(recipient, &to)?
                    } else {
                        false
                    };
                    if allowed {
                        workspace.save_planning_action(
                            claim,
                            id,
                            &PlanningAction::Give {
                                row: todo.id,
                                revision: todo.revision,
                                to,
                            },
                        )?;
                        return Ok(true);
                    }
                }
                if workspace.active_planning_message(chat, claim)?.is_none() {
                    return Err(invalid("a suggestion-only turn must use today suggest"));
                }
            } else if workspace.is_today_planning_chat(chat)? {
                return Err(invalid("this planning turn is no longer active"));
            }
            let original = workspace.chat(chat)?;
            if original.trashed || original.archived {
                return Err(invalid("the suggesting Chat is unavailable"));
            }
            let day = workspace.today_day(Local::now())?;
            let name = crate::harnesses::descriptor(&original.harness)
                .map_or(original.harness.as_str(), |app| app.name);
            let recipient = match &to {
                PlanningHelper::Agent { id } | PlanningHelper::App { id } => id,
            };
            let target = serde_json::to_string(&todo.target)?;
            let changed = workspace.connection.execute(
                "INSERT INTO today_chat_suggestions
                 SELECT ?1, ?2, ?3, ?4, 'Suggested agent start', ?5, ?6, 'visible', ?7, ?8, ?9
                 WHERE NOT EXISTS (
                     SELECT 1 FROM today_chat_suggestions WHERE day = ?3 AND recipient = ?5
                       AND ((target = ?4 AND todo_revision = ?9)
                            OR (state = 'skipped' AND (target = ?4 OR todo_id = ?8)))
                 ) ON CONFLICT(id) DO NOTHING",
                params![
                    id.to_string(),
                    chat,
                    day.to_string(),
                    target,
                    recipient,
                    name,
                    claim,
                    todo.id,
                    todo.revision
                ],
            )?;
            if changed > 0 {
                planning_changed(&workspace.connection)?;
            }
            Ok(false)
        })
    }

    fn authorizes_todo_target(&self, target: &str, todo: &TodayTodo) -> Result<bool, Error> {
        let explicit = alias(target);
        let stable = if explicit.to_ascii_uppercase().starts_with("T-") {
            explicit.to_ascii_uppercase()
        } else if let Ok(id) = Uuid::parse_str(explicit) {
            id.to_string()
        } else {
            explicit.to_owned()
        };
        match self.find_todo(&stable) {
            Ok(named) => return Ok(named.id == todo.id),
            Err(Error::NotFound(_)) => {}
            Err(error) => return Err(error),
        }
        let source = self.today_source(&todo.target)?;
        if source.missing || source.trashed || !same_words(target, &source.title) {
            return Ok(false);
        }
        let mut query = self.connection.prepare_cached(
            "SELECT payload FROM today_todos
             WHERE id <> ?1 AND json_extract(payload, '$.deleted_at') IS NULL",
        )?;
        let other = query.query_map([&todo.id], |row| row.get::<_, String>(0))?;
        for payload in other {
            let other: TodayTodo = serde_json::from_str(&payload?)?;
            let source = self.today_source(&other.target)?;
            if !source.missing && !source.trashed && same_words(target, &source.title) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn authorizes_recipient(&self, name: &str, recipient: &PlanningHelper) -> Result<bool, Error> {
        let name = alias(name);
        let agents = self.agents()?;
        if let Some(agent) = agents.iter().find(|agent| agent.id == name) {
            return Ok(matches!(recipient, PlanningHelper::Agent { id } if id == &agent.id));
        }
        if let Some(app) = name
            .strip_prefix("app:")
            .and_then(crate::harnesses::descriptor)
        {
            return Ok(matches!(recipient, PlanningHelper::App { id } if id == app.key.as_str()));
        }
        if let Some(handle) = name.strip_prefix('@') {
            let agent = unique(
                agents
                    .iter()
                    .filter(|agent| same_words(handle, &agent.handle)),
            );
            return Ok(
                matches!((agent, recipient), (Some(agent), PlanningHelper::Agent { id }) if id == &agent.id),
            );
        }
        let matches = agents
            .iter()
            .filter(|agent| same_words(name, &agent.name) || same_words(name, &agent.handle))
            .map(|agent| PlanningHelper::Agent {
                id: agent.id.clone(),
            })
            .chain(
                crate::harnesses::HARNESS_DESCRIPTORS
                    .iter()
                    .filter(|app| same_words(name, app.name) || same_words(name, app.key.as_str()))
                    .map(|app| PlanningHelper::App {
                        id: app.key.as_str().to_owned(),
                    }),
            );
        Ok(unique(matches).as_ref() == Some(recipient))
    }

    fn save_planning_action(
        &self,
        claim: &str,
        id: Uuid,
        action: &PlanningAction,
    ) -> Result<(), Error> {
        let value = serde_json::to_string(action)?;
        let existing: Option<(String, String)> = self
            .connection
            .query_row(
                "SELECT turn_id, action FROM today_planning_actions WHERE id = ?1",
                [id.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((earlier, action)) = existing {
            return if earlier == claim && action == value {
                Ok(())
            } else {
                Err(Error::RequestConflict(id.to_string()))
            };
        }
        // Equivalent commands can arrive again with a new ID after a lost CLI response.
        self.connection.execute(
            "INSERT INTO today_planning_actions SELECT ?1, ?2, ?3, 'pending', NULL
             WHERE NOT EXISTS(SELECT 1 FROM today_planning_actions WHERE turn_id = ?2 AND action = ?3)",
            params![id.to_string(), claim, value],
        )?;
        Ok(())
    }

    pub fn take_planning_action(
        &mut self,
        chat: &str,
        claim: &str,
    ) -> Result<Option<(Uuid, PlanningAction)>, Error> {
        self.in_immediate_write(|workspace| {
            if !workspace.planning_has_claim(chat, claim)? {
                return Ok(None);
            }
            let connection = &workspace.connection;
            let next: Option<(String, String)> = connection.query_row(
                "SELECT id, action FROM today_planning_actions WHERE turn_id = ?1 AND state = 'pending' ORDER BY rowid LIMIT 1",
                [claim], |row| Ok((row.get(0)?, row.get(1)?)),
            ).optional()?;
            let Some((id, payload)) = next else { return Ok(None); };
            connection.execute(
                "UPDATE today_planning_actions SET state = 'dispatching' WHERE id = ?1",
                [&id],
            )?;
            Ok(Some((id.parse().map_err(|_| invalid("invalid planning action ID"))?, serde_json::from_str(&payload)?)))
        })
    }

    pub fn finish_planning_action(&mut self, id: Uuid, outcome: &str) -> Result<(), Error> {
        self.connection.execute(
            "UPDATE today_planning_actions SET state = 'finished', outcome = ?2 WHERE id = ?1 AND state = 'dispatching'",
            params![id.to_string(), outcome],
        )?;
        Ok(())
    }

    /// Restore the contiguous changes to each row or tick. A later edit to one value does not block restoring another.
    pub fn undo_planning_changes(
        &mut self,
        chat: &str,
        claim: &str,
    ) -> Result<PlanningUndo, Error> {
        self.in_immediate_write(|workspace| {
            let mut result = PlanningUndo { restored: 0, skipped: 0 };
            let changed = workspace.connection.execute(
                "UPDATE today_planning_messages SET undone = 1 WHERE turn_id = ?1 AND undone = 0
                   AND EXISTS(SELECT 1 FROM today_planning_turns WHERE id = ?1 AND chat_id = ?2 AND state <> 'working')",
                params![claim, chat],
            )?;
            if changed == 0 {
                return Ok(result);
            }
            planning_changed(&workspace.connection)?;
            let mut todos: Vec<TodayChange> = Vec::new();
            let mut ticks: Vec<TodayChange> = Vec::new();
            for (_, change) in workspace.today_changes_for_turn(chat, claim)? {
                if change.previous_todo.as_ref() != Some(&change.todo) {
                    let mut todo = change.clone();
                    todo.tick = None;
                    todo.previous_tick = None;
                    if let Some(earlier) = todos.iter_mut().find(|item| item.todo.id == todo.todo.id) {
                        // Only coalesce a continuous set of writes. Keep any intervening edit.
                        if todo.previous_todo.as_ref() == Some(&earlier.todo) {
                            todo.previous_todo.clone_from(&earlier.previous_todo);
                        }
                        *earlier = todo;
                    } else {
                        todos.push(todo);
                    }
                }
                if let Some(tick) = &change.tick && change.previous_tick.as_ref() != Some(tick) {
                    let mut item = change.clone();
                    item.previous_todo = Some(item.todo.clone());
                    if let Some(earlier) = ticks.iter_mut().find(|item| {
                        item.tick.as_ref().is_some_and(|earlier| earlier.todo_id == tick.todo_id && earlier.day == tick.day)
                    }) {
                        if item.previous_tick == earlier.tick {
                            item.previous_tick.clone_from(&earlier.previous_tick);
                        }
                        *earlier = item;
                    } else {
                        ticks.push(item);
                    }
                }
            }
            for mut change in ticks.into_iter().rev() {
                let Some(tick) = &change.tick else { continue; };
                if load_tick(&workspace.connection, &tick.todo_id, tick.day)?
                    .as_ref().map(|current| &current.revision) != Some(&tick.revision)
                {
                    result.skipped += 1;
                    continue;
                }
                let Some(current) = load_todo(&workspace.connection, &change.todo.id)? else {
                    result.skipped += 1;
                    continue;
                };
                change.previous_todo = Some(current.clone());
                change.todo = current;
                workspace.restore_today_change(change)?;
                result.restored += 1;
            }
            for change in todos.into_iter().rev() {
                if change.previous_todo.is_none() && workspace.latest_tick(&change.todo)?.is_some() {
                    result.skipped += 1;
                    continue;
                }
                match workspace.restore_today_change(change) {
                    Ok(_) => result.restored += 1,
                    Err(Error::TodayUndoChanged) => result.skipped += 1,
                    Err(error) => return Err(error),
                }
            }
            Ok(result)
        })
    }
}

fn alias(value: &str) -> &str {
    value
        .trim()
        .trim_end_matches('.')
        .trim_matches(['"', '\u{201c}', '\u{201d}'])
}

fn same_words(provided: &str, expected: &str) -> bool {
    let clean = |value: &str| alias(value).trim_start_matches('@').to_lowercase();
    clean(provided) == clean(expected)
}

fn unique<T>(mut matches: impl Iterator<Item = T>) -> Option<T> {
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

fn directive<'a>(message: &'a str, verbs: &[&str]) -> Option<&'a str> {
    let message = message.trim();
    let normalized = message.to_ascii_lowercase();
    let normalized = normalized.strip_prefix("please ").unwrap_or(&normalized);
    verbs.iter().find_map(|verb| {
        normalized
            .strip_prefix(*verb)
            .map(|tail| &message[message.len() - tail.len()..])
    })
}

fn change_label(change: &TodayChange) -> String {
    let name = &change.source.title;
    if let Some(tick) = &change.tick
        && change.previous_tick.as_ref() != Some(tick)
    {
        return if tick.done {
            format!("Marked {name} done")
        } else {
            format!("Reopened {name}")
        };
    }
    let Some(previous) = &change.previous_todo else {
        return format!("Added {name}");
    };
    if change.todo.deleted_at.is_some() {
        format!("Removed {name}")
    } else if previous.deleted_at.is_some() {
        format!("Added {name}")
    } else if previous.bucket != change.todo.bucket {
        match change.todo.bucket {
            TodayBucket::Date(day) => format!("Moved {name} to {}", day.format("%A, %b %-d")),
            TodayBucket::Later => format!("Moved {name} to Later"),
        }
    } else if previous.note != change.todo.note || previous.target != change.todo.target {
        format!("Edited {name}")
    } else {
        format!("Reordered {name}")
    }
}
