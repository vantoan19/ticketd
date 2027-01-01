//! Everything said about a Design, as one conversation with a chapter for each version.
//!
//! Nothing is stored: a page is put together from the versions, the records beside the
//! Chat messages, the versions Chats saved, and the Discussions. A Chat message stays in
//! its Chat and is read from there, one message at a time, never a whole Chat.
//!
//! The index of a page is made from a few small reads of the Design's own rows. Only the
//! entries on the page are read in full.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension as _, params};
use serde::{Deserialize, Serialize};

use super::{
    Sent, sent_columns, sent_rows, states,
    work::{kept_by_stopped_turn, turn_of},
};
use crate::chats::addressing::{ParticipantKey, continued_turns, final_words, turns_answering};
use crate::format::{Storage, named::Migration};
use crate::{
    AgentRequestState, ArtifactType, ChatTurnState, DesignQuestion, Error, FileRevisionRef,
    RecordOrigin, Workspace,
};

/// A page holds this many entries where nothing else is asked.
const PAGE: u32 = 30;
const MOST: u32 = 500;
/// A message or an answer is cut here.
const TEXT_CHARS: usize = 19_000;
/// How many entries of one comment are read.
const ENTRIES: u32 = 50;
/// The screens a change is pictured with.
const PICTURED: usize = 3;

/// A turn's messages and words are looked up by turn, which a Chat with thousands of
/// messages needs an index for.
pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "chats.turn_lookup",
        requires: &[],
        apply: |tx| {
            Ok(tx.execute_batch(
                "CREATE INDEX IF NOT EXISTS chat_messages_turn
                     ON chat_messages(chat_id, turn_id, position);
                 CREATE INDEX IF NOT EXISTS chat_tools_turn
                     ON chat_tools(chat_id, turn_id, position);
                 CREATE INDEX IF NOT EXISTS chat_submission_attempts_turn
                     ON chat_submission_attempts(turn_id);",
            )?)
        },
        tables: &[],
    }],
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesignTalkFilter {
    #[default]
    All,
    /// What still waits for someone.
    Open,
    Resolved,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct DesignTalkQuery {
    pub artifact_id: String,
    #[serde(default)]
    pub filter: DesignTalkFilter,
    /// The page before this cursor: older entries.
    #[serde(default)]
    pub before: Option<String>,
    /// Everything from this cursor on, to read again what is already shown.
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignTalkPage {
    /// Oldest first.
    pub entries: Vec<DesignTalkEntry>,
    /// Where older entries begin; none where this page reaches the start.
    pub before: Option<String>,
    /// Every version, oldest first.
    pub chapters: Vec<DesignTalkChapter>,
    /// How many comments and requests still wait for someone.
    pub open: u32,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignTalkChapter {
    pub version_id: String,
    pub number: u32,
    /// What the version changed.
    pub note: Option<String>,
    pub at: String,
    /// Absent for the person.
    pub by: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignTalkEntry {
    /// The same for the same entry on every read.
    pub key: String,
    pub cursor: String,
    /// The chapter it stands in; none for work that has no version yet.
    pub version_id: Option<String>,
    pub at: String,
    pub body: DesignTalkBody,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DesignTalkBody {
    // The chapter's own place, so that a version with nothing said has one.
    Chapter,
    Message {
        message: Box<DesignTalkMessage>,
    },
    // A comment, a note or a question that no message holds.
    Comment {
        comment: Box<DesignTalkComment>,
    },
    Approved {
        by: Option<String>,
    },
    Restored {
        from: Option<u32>,
        by: Option<String>,
    },
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// One message of the person, with what came back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignTalkMessage {
    pub chat_id: String,
    pub chat_title: Option<String>,
    pub message_id: Option<String>,
    /// Absent for a message that only links to the Design, or that is found through a
    /// version: it was written in its Chat.
    pub request_id: Option<String>,
    /// Typed words. Absent where the comments say it all, or the Chat is not there.
    pub words: Option<String>,
    /// The Chat is in the Trash, so the words stay there.
    pub trashed: bool,
    /// The names of the pictures and other files that went along.
    pub attachments: Vec<String>,
    pub pins: Vec<DesignTalkPin>,
    /// Where words typed on the canvas were pinned.
    pub about: Option<FileRevisionRef>,
    /// Absent for a message that no request records.
    pub state: Option<AgentRequestState>,
    pub answer: Option<DesignTalkAnswer>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignTalkAnswer {
    pub by: String,
    /// When its turn ended, the time the Chat shows for it.
    pub at: Option<String>,
    /// The saved Agent that answers; none for the Chat's own harness.
    pub agent_id: Option<String>,
    /// The harness that answers, for its mark.
    pub harness: String,
    /// The last words of the turn.
    pub text: Option<String>,
    pub change: Option<DesignTalkChange>,
    /// The stopped turn left unfinished work behind.
    pub kept: bool,
    /// A question the Agent asked on the way.
    pub question: Option<DesignQuestion>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The version an answer led to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignTalkChange {
    pub version_id: String,
    pub number: u32,
    pub before_version_id: Option<String>,
    /// The first screens it changed or added.
    pub screens: Vec<DesignTalkScreen>,
    /// How many more there are.
    pub more: u32,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignTalkScreen {
    pub id: String,
    pub title: String,
    pub added: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A comment as a message or a chapter holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignTalkPin {
    pub discussion_id: String,
    /// As they were sent.
    pub words: String,
    /// Where it sits; none while only its words are here.
    pub pinned: Option<FileRevisionRef>,
    pub resolved: bool,
    /// Its Discussion exists, so it can be opened and resolved.
    pub shared: bool,
    /// The Agent's answer to this comment.
    pub reply: Option<String>,
    /// Said under it apart from that.
    pub more: Vec<DesignTalkReply>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignTalkReply {
    /// Absent for the person.
    pub by: Option<String>,
    pub text: String,
    pub at: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignTalkComment {
    pub pin: DesignTalkPin,
    /// The Agent that wrote it; none for the person.
    pub by: Option<String>,
    pub question: Option<DesignQuestion>,
}

/// Where an entry stands: its chapter's number and version, when, and which it is.
/// Work without a version yet comes after every chapter.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Place(u32, String, String, String);

impl Place {
    fn cursor(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    fn read(cursor: &str) -> Result<Self, Error> {
        serde_json::from_str(cursor).map_err(|_| Error::Artifact("that page is not there".into()))
    }
}

struct Version {
    id: String,
    number: u32,
    note: Option<String>,
    predecessor: Option<String>,
    restored_from: Option<String>,
    origin: RecordOrigin,
}

struct Chat {
    title: Option<String>,
    harness: String,
    trashed: bool,
}

/// One message of the person, before its words are read.
struct Said {
    chat_id: String,
    message_id: String,
    at: String,
    sent: Option<Sent>,
    /// The record is of a message that only links to the Design.
    mention: bool,
    /// The turn that answers it, and how it stands.
    turn: Option<(String, ChatTurnState)>,
    state: Option<AgentRequestState>,
    /// The version it led to.
    version: Option<String>,
    question: Option<DesignQuestion>,
}

enum What {
    Chapter,
    Message(usize),
    Comment(String),
    Approved(Option<String>),
    Restored(Option<u32>, Option<String>),
}

struct Item {
    place: Place,
    what: What,
    open: bool,
    resolved: bool,
}

/// A Discussion on the Design, as the index reads it.
struct Noted {
    id: String,
    created_at: String,
    resolved: bool,
    version: Option<String>,
}

impl Workspace {
    /// One page of the conversation about a Design.
    pub fn design_conversation(&self, query: &DesignTalkQuery) -> Result<DesignTalkPage, Error> {
        self.read(|workspace| workspace.talk_page(query))
    }

    fn talk_page(&self, query: &DesignTalkQuery) -> Result<DesignTalkPage, Error> {
        let conn = &self.connection;
        let artifact_id = &query.artifact_id;
        if self.artifact(artifact_id, None)?.artifact_type != ArtifactType::Design {
            return Err(Error::Artifact("only a Design has a conversation".into()));
        }
        let versions = versions(conn, artifact_id)?;
        let by_id: HashMap<&str, &Version> = versions
            .iter()
            .map(|version| (version.id.as_str(), version))
            .collect();
        let chapter = |version: Option<&str>| -> (u32, String) {
            version
                .and_then(|id| by_id.get(id))
                .map_or((u32::MAX, String::new()), |version| {
                    (version.number, version.id.clone())
                })
        };
        let discussions = discussions(conn, artifact_id)?;
        let resolved: HashMap<&str, bool> = discussions
            .iter()
            .map(|discussion| (discussion.id.as_str(), discussion.resolved))
            .collect();

        let (mut said, carried) = self.said(artifact_id, &by_id)?;
        // A question stands in the answer of the message its Chat was working on.
        let mut attached: HashSet<String> = HashSet::new();
        let mut questions = self.design_questions(artifact_id)?;
        let question_turns: HashMap<String, String> = conn
            .prepare_cached(
                "SELECT discussion_id, turn_id FROM design_questions
                 WHERE artifact_id = ?1 AND turn_id IS NOT NULL",
            )?
            .query_map([artifact_id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        for question in &questions {
            let Some(chat) = question.chat_id.as_deref() else {
                continue;
            };
            let turn = question_turns.get(&question.discussion_id);
            let found = said
                .iter_mut()
                .filter(|said| {
                    said.chat_id == chat
                        && match turn {
                            Some(turn) => {
                                let agent = said
                                    .sent
                                    .as_ref()
                                    .and_then(|sent| sent.sent_to.as_deref())
                                    .map(|to| ParticipantKey::parse(to).agent_id);
                                agent == question.agent_id.as_deref()
                                    && said.turn.as_ref().is_some_and(|(id, _)| id == turn)
                            }
                            // Older questions only recorded their Chat and time.
                            None => said.at <= question.asked_at,
                        }
                })
                .max_by(|a, b| a.at.cmp(&b.at));
            if let Some(said) = found.filter(|said| said.question.is_none()) {
                attached.insert(question.discussion_id.clone());
                said.question = Some(question.clone());
            }
        }

        let mut items = Vec::new();
        for version in &versions {
            let (number, id) = chapter(Some(&version.id));
            items.push(Item {
                place: Place(number, id.clone(), String::new(), format!("v:{id}")),
                what: What::Chapter,
                open: false,
                resolved: false,
            });
            if let Some(from) = &version.restored_from {
                let at = version.origin.created_at.clone();
                items.push(Item {
                    place: Place(number, id.clone(), at, format!("r:{id}")),
                    what: What::Restored(
                        by_id.get(from.as_str()).map(|from| from.number),
                        version.origin.agent(),
                    ),
                    open: false,
                    resolved: false,
                });
            }
        }
        for (id, version_id, origin) in approvals(conn, artifact_id)? {
            let (number, version_id) = chapter(Some(&version_id));
            items.push(Item {
                place: Place(
                    number,
                    version_id,
                    origin.created_at.clone(),
                    format!("a:{id}"),
                ),
                what: What::Approved(origin.agent()),
                open: false,
                resolved: false,
            });
        }
        let mut typed_discussions = HashSet::new();
        let mut open_messages = 0;
        for (index, message) in said.iter().enumerate() {
            let mut pins = Vec::new();
            let mut plain = true;
            if let Some(sent) = &message.sent {
                plain = !sent.answer && (sent.ask || message.mention);
                if sent.ask && !sent.answer && !sent.new {
                    typed_discussions.extend(
                        sent.comments(conn)?
                            .into_iter()
                            .map(|(comment, _)| comment.discussion_id),
                    );
                } else if !sent.ask {
                    pins = sent.comments(conn)?;
                }
            }
            let awaiting_answer =
                message.state != Some(AgentRequestState::Answered) && message.version.is_none();
            open_messages += usize::from(plain && awaiting_answer);
            let asked_open = message
                .question
                .as_ref()
                .is_some_and(|question| question.open);
            let waits = matches!(
                message.state,
                Some(
                    AgentRequestState::Waiting
                        | AgentRequestState::Working
                        | AgentRequestState::Unconfirmed
                )
            );
            let open = asked_open
                || if pins.is_empty() {
                    awaiting_answer
                } else {
                    pins.iter().any(|(comment, _)| {
                        !resolved
                            .get(comment.discussion_id.as_str())
                            .copied()
                            .unwrap_or(false)
                    })
                };
            let has_resolved_pin = pins
                .iter()
                .any(|(comment, _)| resolved.get(comment.discussion_id.as_str()) == Some(&true));
            let resolved = !open
                || has_resolved_pin
                || message
                    .question
                    .as_ref()
                    .is_some_and(|question| !question.open);
            let looked_at = message.sent.as_ref().map(|sent| sent.version_id.as_str());
            // Work that still goes on, or waits, has no chapter yet.
            let version = message
                .version
                .as_deref()
                .or_else(|| looked_at.filter(|_| !waits));
            let (number, version) = chapter(version);
            items.push(Item {
                place: Place(
                    number,
                    version,
                    message.at.clone(),
                    format!("m:{}", message.message_id),
                ),
                what: What::Message(index),
                open,
                resolved,
            });
        }
        for discussion in &discussions {
            if carried.contains(&discussion.id) || attached.contains(&discussion.id) {
                continue;
            }
            // A comment on the whole Design belongs to what was current when it was made.
            let version = discussion.version.as_deref().or_else(|| {
                versions
                    .iter()
                    .filter(|version| version.origin.created_at <= discussion.created_at)
                    .max_by_key(|version| version.number)
                    .map(|version| version.id.as_str())
            });
            let (number, version) = chapter(version);
            items.push(Item {
                place: Place(
                    number,
                    version,
                    discussion.created_at.clone(),
                    format!("c:{}", discussion.id),
                ),
                what: What::Comment(discussion.id.clone()),
                open: !discussion.resolved,
                resolved: discussion.resolved,
            });
        }

        let open = open_messages
            + discussions
                .iter()
                .filter(|discussion| {
                    !discussion.resolved && !typed_discussions.contains(&discussion.id)
                })
                .count();
        items.retain(|item| match query.filter {
            DesignTalkFilter::All => true,
            DesignTalkFilter::Open => item.open,
            DesignTalkFilter::Resolved => item.resolved,
        });
        items.sort_by(|a, b| a.place.cmp(&b.place));

        let limit = query.limit.unwrap_or(PAGE).clamp(1, MOST) as usize;
        let (start, end) = match (&query.from, &query.before) {
            (Some(from), _) => {
                let from = Place::read(from)?;
                (items.partition_point(|item| item.place < from), items.len())
            }
            (None, before) => {
                let end = match before {
                    Some(before) => {
                        let before = Place::read(before)?;
                        items.partition_point(|item| item.place < before)
                    }
                    None => items.len(),
                };
                (end.saturating_sub(limit), end)
            }
        };
        let page = &items[start..end];

        let chats = chats(conn, said.iter().map(|said| said.chat_id.as_str()))?;
        let mut entries = Vec::with_capacity(page.len());
        // Said under a comment: it is shown at the last place the comment stands.
        let mut last_place: HashMap<&str, &str> = HashMap::new();
        for item in &items {
            if let What::Message(index) = item.what
                && let Some(sent) = &said[index].sent
                && !sent.ask
            {
                for (comment, _) in sent.comments(conn)? {
                    let known = discussions.iter().find(|d| d.id == comment.discussion_id);
                    if let Some(known) = known {
                        last_place.insert(&known.id, &said[index].message_id);
                    }
                }
            }
        }
        for item in page {
            let body = match &item.what {
                What::Chapter => DesignTalkBody::Chapter,
                What::Approved(by) => DesignTalkBody::Approved { by: by.clone() },
                What::Restored(from, by) => DesignTalkBody::Restored {
                    from: *from,
                    by: by.clone(),
                },
                What::Comment(id) => {
                    let question = questions
                        .iter()
                        .position(|question| &question.discussion_id == id)
                        .map(|at| questions.swap_remove(at));
                    DesignTalkBody::Comment {
                        comment: Box::new(self.talk_comment(id, question)?),
                    }
                }
                What::Message(index) => DesignTalkBody::Message {
                    message: Box::new(self.talk_message(
                        artifact_id,
                        &said[*index],
                        chats.get(&said[*index].chat_id),
                        &by_id,
                        &last_place,
                        query.filter,
                    )?),
                },
            };
            let Place(number, version, at, key) = &item.place;
            entries.push(DesignTalkEntry {
                key: key.clone(),
                cursor: item.place.cursor(),
                version_id: (*number != u32::MAX).then(|| version.clone()),
                at: at.clone(),
                body,
            });
        }
        let before = (start > 0)
            .then(|| page.first().map(|item| item.place.cursor()))
            .flatten();
        let mut chapters: Vec<DesignTalkChapter> = versions
            .iter()
            .map(|version| DesignTalkChapter {
                version_id: version.id.clone(),
                number: version.number,
                note: version.note.clone(),
                at: version.origin.created_at.clone(),
                by: version.origin.agent(),
            })
            .collect();
        chapters.sort_by(|a, b| (a.number, &a.version_id).cmp(&(b.number, &b.version_id)));
        Ok(DesignTalkPage {
            entries,
            before,
            chapters,
            open: u32::try_from(open).unwrap_or(u32::MAX),
        })
    }

    /// The messages that belong to the conversation, and the comments they hold.
    fn said(
        &self,
        artifact_id: &str,
        versions: &HashMap<&str, &Version>,
    ) -> Result<(Vec<Said>, HashSet<String>), Error> {
        let conn = &self.connection;
        let sent = sent_rows(
            conn,
            concat!(
                sent_columns!(),
                "WHERE artifact_id = ?1 AND message_id IS NOT NULL ORDER BY rowid"
            ),
            &[&artifact_id],
        )?;
        let mentions: HashSet<String> = conn
            .prepare_cached(
                "SELECT request_id FROM design_messages
                 WHERE artifact_id = ?1 AND purpose = 'mention'",
            )?
            .query_map([artifact_id], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        let states = states(conn, &sent)?;
        let messages = json(sent.iter().map(|sent| sent.message_id.as_str()))?;
        let times: HashMap<String, String> = conn
            .prepare_cached(
                "SELECT id, created_at FROM chat_messages
                 WHERE id IN (SELECT value FROM json_each(?1))",
            )?
            .query_map([&messages], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;

        let mut said: Vec<Said> = Vec::new();
        let mut carried = HashSet::new();
        // Which message each turn answers, to give a saved version its message.
        let mut of_turn: HashMap<String, usize> = HashMap::new();
        for (sent, state) in sent.into_iter().zip(states) {
            let (Some(state), Some(at)) = (state, times.get(&sent.message_id)) else {
                continue;
            };
            let mention = mentions.contains(&sent.request_id);
            if !sent.answer {
                carried.extend(
                    sent.comments(conn)?
                        .into_iter()
                        .map(|(comment, _)| comment.discussion_id),
                );
            }
            let turn = turn_of(conn, &sent.message_id)?.map(|(id, _, state)| (id, state));
            if let Some((turn, _)) = &turn {
                for id in turns_answering(conn, &sent.chat_id, turn)? {
                    of_turn.insert(id, said.len());
                }
                of_turn.insert(turn.clone(), said.len());
            }
            let version = sent.result().flatten().map(str::to_owned);
            said.push(Said {
                chat_id: sent.chat_id.clone(),
                message_id: sent.message_id.clone(),
                at: at.clone(),
                state: Some(state),
                mention,
                turn,
                version,
                question: None,
                sent: Some(sent),
            });
        }

        // The versions Chats on this computer saved: older requests, and work that was
        // asked for in the Chat itself.
        let credits: Vec<(String, String, String)> = conn
            .prepare_cached(
                "SELECT c.version_id, c.chat_id, c.turn_id FROM artifact_versions v
                 JOIN chat_artifact_versions c ON c.version_id = v.id
                 WHERE v.artifact_id = ?1 AND c.turn_id IS NOT NULL
                 ORDER BY v.number, v.id",
            )?
            .query_map([artifact_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?
            .collect::<Result<_, _>>()?;
        for (version, chat, turn) in credits {
            let chain = turns_answering(conn, &chat, &turn)?;
            let mut found = chain.iter().find_map(|turn| of_turn.get(turn).copied());
            if found.is_none() {
                // The message the oldest of these turns was sent, which started it.
                for turn in chain.iter().rev() {
                    let message: Option<(String, String)> = conn
                        .prepare_cached(
                            "SELECT m.id, m.created_at FROM chat_submission_attempts a
                             JOIN chat_messages m ON m.id = a.message_id
                             WHERE a.turn_id = ?1 AND m.chat_id = ?2 AND m.role = 'user'
                             ORDER BY a.rowid LIMIT 1",
                        )?
                        .query_row([turn, &chat], |row| Ok((row.get(0)?, row.get(1)?)))
                        .optional()?;
                    if let Some((message_id, at)) = message {
                        found = Some(said.len());
                        let state = self.turn_state(&chat, &turn_now(conn, turn)?)?;
                        said.push(Said {
                            chat_id: chat.clone(),
                            message_id,
                            at,
                            sent: None,
                            mention: false,
                            turn: Some(state),
                            state: None,
                            version: None,
                            question: None,
                        });
                        break;
                    }
                }
                if let Some(found) = found {
                    for turn in &chain {
                        of_turn.insert(turn.clone(), found);
                    }
                }
            }
            let Some(found) = found else { continue };
            let message = &mut said[found];
            let newer = |id: &str| versions.get(id).map(|version| version.number);
            if message
                .version
                .as_deref()
                .is_none_or(|known| newer(&version) > newer(known))
            {
                message.version = Some(version);
            }
        }
        Ok((said, carried))
    }

    fn turn_state(&self, chat_id: &str, turn_id: &str) -> Result<(String, ChatTurnState), Error> {
        let state = self
            .connection
            .prepare_cached("SELECT state FROM chat_turns WHERE id = ?1 AND chat_id = ?2")?
            .query_row([turn_id, chat_id], |row| crate::chats::named(row, 0))?;
        Ok((turn_id.to_owned(), state))
    }

    fn talk_message(
        &self,
        artifact_id: &str,
        said: &Said,
        chat: Option<&Chat>,
        versions: &HashMap<&str, &Version>,
        last_place: &HashMap<&str, &str>,
        filter: DesignTalkFilter,
    ) -> Result<DesignTalkMessage, Error> {
        let conn = &self.connection;
        let trashed = chat.is_none_or(|chat| chat.trashed);
        let record = said.sent.as_ref().filter(|_| !said.mention);
        let comments = record
            .map(|sent| sent.comments(conn))
            .transpose()?
            .unwrap_or_default();
        let text: String = conn
            .prepare_cached("SELECT text FROM chat_messages WHERE id = ?1")?
            .query_row([&said.message_id], |row| row.get(0))?;

        let mut words = Some(cut(&text));
        let mut pins = Vec::new();
        let mut about = None;
        match record {
            Some(sent) if sent.answer => {
                words = comments.first().map(|(_, words)| words.clone());
            }
            Some(sent) if sent.ask => {
                if !sent.new {
                    about = Some(self.ask_looked(sent)?.pinned);
                }
            }
            Some(sent) => {
                words = typed_words(&text).map(|words| cut(&words));
                for (comment, words) in &comments {
                    let id = comment.discussion_id.as_str();
                    let here = last_place.get(id) == Some(&said.message_id.as_str());
                    pins.push(
                        self.talk_pin(
                            id,
                            Some(words.clone()),
                            comment
                                .reply_entry_id
                                .as_deref()
                                .filter(|_| !comment.general),
                            comment.reply_entry_id.as_deref(),
                            here,
                            self.talk_pinned(&sent.request_id, id)?,
                        )?,
                    );
                }
            }
            None => {}
        }

        let includes = |resolved: bool| match filter {
            DesignTalkFilter::All => true,
            DesignTalkFilter::Open => !resolved,
            DesignTalkFilter::Resolved => resolved,
        };
        pins.retain(|pin| includes(pin.resolved));
        let turn = said.turn.as_ref();
        let settled = turn.is_some_and(|(_, state)| *state == ChatTurnState::Completed);
        let waits = matches!(
            said.state,
            Some(AgentRequestState::Waiting | AgentRequestState::Unconfirmed)
        );
        let answer = match turn.filter(|_| !waits) {
            Some((turn, _)) => {
                let text = if settled {
                    final_words(conn, &said.chat_id, turn)?.map(|(_, text)| cut(&text))
                } else {
                    None
                };
                let change = said
                    .version
                    .as_deref()
                    .and_then(|id| versions.get(id))
                    .map(|version| self.talk_change(artifact_id, version))
                    .transpose()?;
                let harness = chat.map_or_else(String::new, |chat| chat.harness.clone());
                let agent_id = said
                    .sent
                    .as_ref()
                    .and_then(|sent| sent.sent_to.as_deref())
                    .map(|to| ParticipantKey::parse(to).agent_id.to_owned());
                let by = match said.sent.as_ref().filter(|_| !said.mention) {
                    Some(sent) => self.answerer_name(sent)?,
                    None => self.harness_name(&harness),
                };
                let at = conn
                    .prepare_cached("SELECT ended_at FROM chat_turns WHERE id = ?1")?
                    .query_row([turn], |row| row.get(0))?;
                let kept = said.state == Some(AgentRequestState::Stopped)
                    && kept_by_stopped_turn(conn, artifact_id, &said.chat_id, turn)?;
                Some(DesignTalkAnswer {
                    by,
                    at,
                    agent_id,
                    harness,
                    text: text.filter(|_| !trashed),
                    change,
                    kept,
                    question: said
                        .question
                        .clone()
                        .filter(|question| includes(!question.open)),
                })
            }
            None => None,
        };
        let attachments = if trashed {
            Vec::new()
        } else {
            crate::chats::attachments::list(conn, &said.message_id)?
                .into_iter()
                .map(|file| file.name)
                .collect()
        };
        Ok(DesignTalkMessage {
            attachments,
            chat_id: said.chat_id.clone(),
            chat_title: chat.and_then(|chat| chat.title.clone()),
            message_id: Some(said.message_id.clone()),
            request_id: record.map(|sent| sent.request_id.clone()),
            words: words.filter(|words| !trashed && !words.is_empty()),
            trashed,
            pins,
            about,
            state: said.state,
            answer,
        })
    }

    fn talk_change(&self, artifact_id: &str, version: &Version) -> Result<DesignTalkChange, Error> {
        let mut screens = Vec::new();
        if let Some(changes) = self.design_changes(artifact_id, &version.id)?
            && let crate::ArtifactDesignStatus::Ready { design } =
                self.artifact_design(artifact_id, Some(&version.id))?
        {
            screens = design
                .screens
                .into_iter()
                .filter_map(|screen| {
                    let added = changes.added.contains(&screen.id);
                    (added || changes.changed.contains(&screen.id)).then_some(DesignTalkScreen {
                        id: screen.id,
                        title: screen.title,
                        added,
                    })
                })
                .collect();
        }
        let more = u32::try_from(screens.len().saturating_sub(PICTURED)).unwrap_or(u32::MAX);
        screens.truncate(PICTURED);
        Ok(DesignTalkChange {
            version_id: version.id.clone(),
            number: version.number,
            before_version_id: version.predecessor.clone(),
            screens,
            more,
        })
    }

    /// Where a comment of a request sits.
    fn talk_pinned(
        &self,
        request_id: &str,
        discussion_id: &str,
    ) -> Result<Option<FileRevisionRef>, Error> {
        let stored: Option<String> = self
            .connection
            .prepare_cached("SELECT pinned FROM discussion_file_anchors WHERE discussion_id = ?1")?
            .query_row([discussion_id], |row| row.get(0))
            .optional()?;
        match stored {
            Some(pinned) => Ok(Some(serde_json::from_str(&pinned)?)),
            None => {
                crate::design_waiting::carried_place(&self.connection, request_id, discussion_id)
            }
        }
    }

    /// A comment with what was said under it. `words` are what was sent; without them
    /// the comment's first entry. `answered` is the entry that holds the Agent's reply
    /// to this comment, `replied` that or its general answer.
    fn talk_pin(
        &self,
        discussion_id: &str,
        words: Option<String>,
        answered: Option<&str>,
        replied: Option<&str>,
        with_more: bool,
        pinned: Option<FileRevisionRef>,
    ) -> Result<DesignTalkPin, Error> {
        let conn = &self.connection;
        let resolved: Option<bool> = conn
            .prepare_cached("SELECT resolved_at IS NOT NULL FROM discussions WHERE id = ?1")?
            .query_row([discussion_id], |row| row.get(0))
            .optional()?;
        let mut statement = conn.prepare_cached(
            "SELECT id, body, editing_agent, created_at FROM discussion_entries
             WHERE discussion_id = ?1 ORDER BY created_at, id LIMIT ?2",
        )?;
        let entries: Vec<(String, String, Option<String>, String)> = statement
            .query_map(params![discussion_id, ENTRIES], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?
            .collect::<Result<_, _>>()?;
        let reply = answered.and_then(|id| {
            entries
                .iter()
                .find(|(entry, ..)| entry == id)
                .map(|(_, body, ..)| cut(body))
        });
        let words = words.unwrap_or_else(|| {
            entries
                .first()
                .map(|(_, body, ..)| cut(body))
                .unwrap_or_default()
        });
        let more = if with_more {
            // What messages took along and what Agents answered them stands there.
            let sent: HashSet<String> = conn
                .prepare_cached(
                    "SELECT words FROM design_message_comments WHERE discussion_id = ?1
                     UNION ALL
                     SELECT e.body FROM design_message_comments c
                     JOIN discussion_entries e ON e.id = c.reply_entry_id
                     WHERE c.discussion_id = ?1",
                )?
                .query_map([discussion_id], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            entries
                .into_iter()
                .enumerate()
                .filter(|(at, (id, body, ..))| {
                    *at > 0 && Some(id.as_str()) != replied && !sent.contains(body)
                })
                .map(|(_, (_, body, by, at))| DesignTalkReply {
                    by,
                    text: cut(&body),
                    at,
                })
                .collect()
        } else {
            Vec::new()
        };
        Ok(DesignTalkPin {
            discussion_id: discussion_id.to_owned(),
            words,
            pinned,
            resolved: resolved.unwrap_or(false),
            shared: resolved.is_some(),
            reply,
            more,
        })
    }

    fn talk_comment(
        &self,
        discussion_id: &str,
        question: Option<DesignQuestion>,
    ) -> Result<DesignTalkComment, Error> {
        let by: Option<String> = self
            .connection
            .prepare_cached(
                "SELECT editing_agent FROM discussion_entries WHERE discussion_id = ?1
                 ORDER BY created_at, id LIMIT 1",
            )?
            .query_row([discussion_id], |row| row.get(0))
            .optional()?
            .flatten();
        let pinned = self.talk_pinned("", discussion_id)?;
        let mut pin = self.talk_pin(discussion_id, None, None, None, true, pinned)?;
        if let Some(question) = &question {
            pin.words = question.question.clone();
        }
        Ok(DesignTalkComment { pin, by, question })
    }

    fn harness_name(&self, harness: &str) -> String {
        crate::harnesses::find_descriptor(crate::harnesses::HARNESS_DESCRIPTORS, harness)
            .map_or_else(|| harness.to_owned(), |found| found.name.to_owned())
    }
}

/// The turn that now stands for `turn`: after Continue, the later one.
fn turn_now(conn: &Connection, turn: &str) -> Result<String, Error> {
    let turn = turn.to_owned();
    Ok(continued_turns(conn, std::slice::from_ref(&turn))?
        .remove(&turn)
        .unwrap_or(turn))
}

/// What the person typed above the list of changes that a Send writes into the Chat.
fn typed_words(text: &str) -> Option<String> {
    let list = ["Make this change to ", "Make these "]
        .iter()
        .filter_map(|start| {
            text.rmatch_indices(start)
                .map(|(at, _)| at)
                .find(|&at| at == 0 || text[..at].ends_with('\n'))
        })
        .max();
    let typed = match list {
        Some(at) => &text[..at],
        None => text,
    };
    Some(typed.trim().to_owned()).filter(|typed| !typed.is_empty())
}

fn cut(text: &str) -> String {
    match text.char_indices().nth(TEXT_CHARS) {
        Some((at, _)) => format!(
            "{}\n\n(Cut here. Open the Chat for all of it.)",
            &text[..at]
        ),
        None => text.to_owned(),
    }
}

fn json<'a>(values: impl Iterator<Item = &'a str>) -> Result<String, Error> {
    Ok(serde_json::to_string(&values.collect::<Vec<_>>())?)
}

fn versions(conn: &Connection, artifact_id: &str) -> Result<Vec<Version>, Error> {
    let mut statement = conn.prepare_cached(
        "SELECT id, number, note, predecessor_id, restored_from_id, origin
         FROM artifact_versions WHERE artifact_id = ?1",
    )?;
    let mut rows = statement.query([artifact_id])?;
    let mut versions = Vec::new();
    while let Some(row) = rows.next()? {
        versions.push(Version {
            id: row.get(0)?,
            number: row.get(1)?,
            note: row.get(2)?,
            predecessor: row.get(3)?,
            restored_from: row.get(4)?,
            origin: serde_json::from_str(&row.get::<_, String>(5)?)?,
        });
    }
    Ok(versions)
}

fn approvals(
    conn: &Connection,
    artifact_id: &str,
) -> Result<Vec<(String, String, RecordOrigin)>, Error> {
    let mut statement = conn.prepare_cached(
        "SELECT a.id, a.version_id, a.origin FROM artifact_versions v
         JOIN artifact_acceptances a ON a.version_id = v.id
         WHERE v.artifact_id = ?1",
    )?;
    let mut rows = statement.query([artifact_id])?;
    let mut found = Vec::new();
    while let Some(row) = rows.next()? {
        found.push((
            row.get(0)?,
            row.get(1)?,
            serde_json::from_str(&row.get::<_, String>(2)?)?,
        ));
    }
    Ok(found)
}

fn discussions(conn: &Connection, artifact_id: &str) -> Result<Vec<Noted>, Error> {
    Ok(conn
        .prepare_cached(
            "SELECT d.id, d.created_at, d.resolved_at IS NOT NULL,
                    json_extract(f.pinned, '$.artifact.version_id')
             FROM discussions d
             LEFT JOIN discussion_file_anchors f ON f.discussion_id = d.id
             WHERE d.source_kind = 'artifact' AND d.source_id = ?1",
        )?
        .query_map([artifact_id], |row| {
            Ok(Noted {
                id: row.get(0)?,
                created_at: row.get(1)?,
                resolved: row.get(2)?,
                version: row.get(3)?,
            })
        })?
        .collect::<Result<_, _>>()?)
}

fn chats<'a>(
    conn: &Connection,
    ids: impl Iterator<Item = &'a str>,
) -> Result<HashMap<String, Chat>, Error> {
    Ok(conn
        .prepare_cached(
            "SELECT id, title, harness, trashed FROM chats
             WHERE id IN (SELECT value FROM json_each(?1))",
        )?
        .query_map([json(ids)?], |row| {
            Ok((
                row.get(0)?,
                Chat {
                    title: row.get(1)?,
                    harness: row.get(2)?,
                    trashed: row.get(3)?,
                },
            ))
        })?
        .collect::<Result<_, _>>()?)
}

#[cfg(test)]
mod tests {
    use super::typed_words;

    #[test]
    fn the_typed_words_of_a_send_are_those_above_its_list_of_changes() {
        for (text, typed) in [
            ("Make this change to Checkout v3:\n1. Bigger", None),
            (
                "Both on Payment.\n\nMake these 2 changes to Checkout v3:\n1. A\n2. B",
                Some("Both on Payment."),
            ),
            (
                "Could you Make these bolder",
                Some("Could you Make these bolder"),
            ),
        ] {
            assert_eq!(typed_words(text).as_deref(), typed, "{text:?}");
        }
    }
}
