//! What a saved Agent remembers (ADR 0057). A memory belongs to one Agent, applies to
//! one Project or to all of them, and is recalled only for that Agent in that scope.
//!
//! Saved memories and their corrections travel through Workspace sync. A suggestion the
//! person has not accepted stays on the desktop where it was offered. Forgetting leaves a
//! record without the text, which no older copy can overwrite. Memory text is kept out of
//! Workspace search, lookup and discussion records.

use std::collections::{BTreeSet, HashMap};

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::chats::addressing::ParticipantKey;
use crate::format::{ChangeToken::Moves, Storage, Table, named::Migration};
use crate::{Error, SyncKind, SyncRecord, SyncValue, Workspace};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "agent_memory.create",
        requires: &[],
        apply: |transaction| {
            transaction.execute_batch(
                "CREATE TABLE IF NOT EXISTS agent_memories (id TEXT PRIMARY KEY, agent_id TEXT NOT NULL, project_id TEXT, all_projects INTEGER NOT NULL, text TEXT NOT NULL, source TEXT, forgotten INTEGER NOT NULL DEFAULT 0, alternatives TEXT NOT NULL DEFAULT '[]', created_at TEXT NOT NULL);
                 CREATE TABLE IF NOT EXISTS agent_memory_suggestions (id TEXT PRIMARY KEY, agent_id TEXT NOT NULL, project_id TEXT, all_projects INTEGER NOT NULL, text TEXT NOT NULL, source TEXT, created_at TEXT NOT NULL);",
            )?;
            crate::sync::migrate_agent_memory_capture(transaction)
        },
        tables: &[
            Table::omitted(
                "agent_memories",
                "private to its Agent: travels in backups and Workspace sync only",
                Moves,
            ),
            Table::omitted(
                "agent_memory_suggestions",
                "offered on this desktop and not yet accepted",
                Moves,
            ),
        ],
    }],
};

/// The longest text one memory holds: a short fact, not a note.
pub const MAX_MEMORY_CHARS: usize = 1000;
/// The most facts one question carries, and their size together.
const RECALL_LIMIT: usize = 3;
const RECALL_TOKENS: usize = 600;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Where a memory applies. A Project scope never widens, even while its Project is missing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MemoryScope {
    AllProjects,
    Project { project_id: String },
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryStatus {
    Saved,
    /// Offered and waiting for the person; this desktop only, never recalled.
    Suggested,
    /// Changed differently on two desktops; not recalled until the person edits it.
    Conflicted,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// One side of a change made differently on two desktops.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryVersion {
    pub text: String,
    /// `None` when the other desktop's scope cannot be read.
    pub scope: Option<MemoryScope>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentMemory {
    pub id: String,
    pub agent_id: String,
    /// `None` when the stored scope cannot be read; such a memory is never recalled.
    pub scope: Option<MemoryScope>,
    pub text: String,
    pub status: MemoryStatus,
    /// A `ticketd://` link to where it was taught. It may not open on another desktop.
    pub source: Option<String>,
    pub created_at: String,
    /// Changes with the text or the scope, on every desktop alike.
    pub revision: String,
    /// The competing versions of a conflicted memory.
    pub alternatives: Vec<MemoryVersion>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewAgentMemory {
    pub text: String,
    pub scope: MemoryScope,
    pub source: Option<String>,
}

/// One question's need for memories.
#[derive(Debug, Clone, Copy)]
pub struct MemoryRecall<'a> {
    pub agent_id: &'a str,
    /// The Project the question is asked in, if any.
    pub project_id: Option<&'a str>,
    /// The person's words, matched against memory text on this desktop.
    pub query: &'a str,
    /// Where the question is asked, so that a memory taught there is relevant.
    pub source: Option<&'a str>,
    /// Memories the person removed from this one message.
    pub excluded: &'a [String],
}

/// Whether a Harness can keep the memory it shares across its own sessions out of one
/// session. Saved facts are supplied only where it can; elsewhere they are left out.
pub fn memory_recall_isolated(harness: &str) -> bool {
    // Antigravity has no such switch for a single session.
    matches!(harness, "claude-code" | "codex")
}

/// The columns both tables share, in the order [`row`] reads them.
const SHARED: &str = "id, agent_id, project_id, all_projects, text, source, created_at";

fn scope(project_id: Option<String>, all_projects: bool) -> Option<MemoryScope> {
    match (project_id, all_projects) {
        (Some(project_id), false) => Some(MemoryScope::Project { project_id }),
        (None, true) => Some(MemoryScope::AllProjects),
        _ => None,
    }
}

fn columns(scope: &MemoryScope) -> (Option<&str>, bool) {
    match scope {
        MemoryScope::AllProjects => (None, true),
        MemoryScope::Project { project_id } => (Some(project_id), false),
    }
}

fn revision(text: &str, scope: Option<&MemoryScope>) -> String {
    let content = serde_json::json!([text, scope]).to_string();
    Uuid::new_v5(&Uuid::NAMESPACE_OID, content.as_bytes()).to_string()
}

/// A version as sync carries it: one item of the `alternatives` list.
#[derive(Serialize, Deserialize)]
struct Version {
    text: String,
    project: Option<String>,
    all_projects: bool,
}

fn versions(alternatives: impl IntoIterator<Item = String>) -> Result<Vec<MemoryVersion>, Error> {
    alternatives
        .into_iter()
        .map(|item| {
            let version: Version = serde_json::from_str(&item)
                .map_err(|_| Error::SyncFile("a memory version cannot be read".into()))?;
            Ok(MemoryVersion {
                text: version.text,
                scope: scope(version.project, version.all_projects),
            })
        })
        .collect()
}

fn row(row: &Row<'_>, status: MemoryStatus) -> rusqlite::Result<AgentMemory> {
    let scope = scope(row.get(2)?, row.get(3)?);
    let text: String = row.get(4)?;
    Ok(AgentMemory {
        id: row.get(0)?,
        agent_id: row.get(1)?,
        revision: revision(&text, scope.as_ref()),
        scope,
        text,
        status,
        source: row.get(5)?,
        created_at: row.get(6)?,
        alternatives: Vec::new(),
    })
}

/// Saved memories that are not forgotten, newest first, matching `filter`.
fn saved(connection: &Connection, filter: &str, value: &str) -> Result<Vec<AgentMemory>, Error> {
    let mut statement = connection.prepare(&format!(
        "SELECT {SHARED}, alternatives FROM agent_memories WHERE forgotten = 0 AND {filter} = ?1 ORDER BY created_at DESC, rowid DESC"
    ))?;
    let rows = statement
        .query_map([value], |found| {
            Ok((row(found, MemoryStatus::Saved)?, found.get::<_, String>(7)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(mut memory, alternatives)| {
            let alternatives: Vec<String> = serde_json::from_str(&alternatives)
                .map_err(|_| Error::SyncFile("memory versions cannot be read".into()))?;
            if !alternatives.is_empty() {
                memory.status = MemoryStatus::Conflicted;
                memory.alternatives = versions(alternatives)?;
            }
            Ok(memory)
        })
        .collect()
}

fn suggestions(
    connection: &Connection,
    filter: &str,
    value: &str,
) -> Result<Vec<AgentMemory>, Error> {
    let mut statement = connection.prepare(&format!(
        "SELECT {SHARED} FROM agent_memory_suggestions WHERE {filter} = ?1 ORDER BY created_at DESC, rowid DESC"
    ))?;
    Ok(statement
        .query_map([value], |found| row(found, MemoryStatus::Suggested))?
        .collect::<Result<_, _>>()?)
}

fn not_found(id: &str) -> Error {
    Error::AgentMemoryNotFound(id.to_owned())
}

fn owned_by_an_agent(connection: &Connection, agent_id: &str) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM automation_agents WHERE id = ?1 AND trashed = 0)",
        )?
        .query_row([agent_id], |row| row.get(0))?)
}

fn project_exists(connection: &Connection, id: &str) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM projects WHERE id = ?1)")?
        .query_row([id], |row| row.get(0))?)
}

fn checked<'a>(
    connection: &Connection,
    text: &'a str,
    scope: &MemoryScope,
) -> Result<&'a str, Error> {
    let text = text.trim();
    if text.is_empty() {
        return Err(Error::InvalidAgentMemory("the text is empty".into()));
    }
    if text.chars().count() > MAX_MEMORY_CHARS {
        return Err(Error::InvalidAgentMemory(format!(
            "keep it under {MAX_MEMORY_CHARS} characters"
        )));
    }
    if let MemoryScope::Project { project_id } = scope
        && !project_exists(connection, project_id)?
    {
        return Err(Error::ProjectNotFound(project_id.clone()));
    }
    Ok(text)
}

fn insert(
    connection: &Connection,
    table: &str,
    agent_id: &str,
    new: &NewAgentMemory,
) -> Result<String, Error> {
    if !owned_by_an_agent(connection, agent_id)? {
        return Err(Error::AutomationAgentNotFound(agent_id.to_owned()));
    }
    let text = checked(connection, &new.text, &new.scope)?;
    // A pointer only, so that no remembered or private words ride along in it.
    if let Some(source) = &new.source
        && (!source.starts_with("ticketd://")
            || source.len() > 500
            || source.chars().any(|c| c.is_whitespace() || c.is_control()))
    {
        return Err(Error::InvalidAgentMemory(
            "the source must be a ticketd:// link".into(),
        ));
    }
    let id = Uuid::new_v4().to_string();
    let (project_id, all_projects) = columns(&new.scope);
    connection.execute(
        &format!("INSERT INTO {table} ({SHARED}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, strftime('%Y-%m-%dT%H:%M:%fZ','now'))"),
        params![id, agent_id, project_id, all_projects, text, new.source],
    )?;
    Ok(id)
}

/// Sorted stop-word list for [`terms`] and [`Workspace::recall_agent_memories`].
const COMMON: &[&str] = &[
    "and", "are", "but", "can", "for", "from", "has", "have", "how", "into", "its", "not", "our",
    "should", "that", "the", "their", "then", "there", "these", "they", "this", "use", "was",
    "what", "when", "which", "who", "why", "will", "with", "would", "you", "your",
];

/// Words worth matching: three characters or more, without the commonest ones.
fn terms(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|word| word.chars().count() >= 3 && COMMON.binary_search(&word.as_str()).is_err())
        .collect()
}

/// The same word, or one that continues it, such as "payment" and "payments".
fn same_word(a: &str, b: &str) -> bool {
    a == b || (a.len().min(b.len()) >= 4 && (a.starts_with(b) || b.starts_with(a)))
}

/// Memories belong to their Agent and are managed by the person, so the Harness of a
/// Chat or an Automation run cannot read or change them. It is a guard for well-behaved
/// Harnesses: a tool with the Workspace file can read more.
pub fn owner_memory_access(
    chat_id: Option<&str>,
    automation_run_id: Option<&str>,
) -> Result<(), Error> {
    if chat_id.is_some() || automation_run_id.is_some() {
        return Err(Error::MemoryPrivate);
    }
    Ok(())
}

/// The one thing a Harness may do with memories is offer a fact from a Chat, never from
/// an Automation run. [`Workspace::suggest_home_chat_memory`] takes the Chat from here.
pub fn memory_offering_chat<'a>(
    chat_id: Option<&'a str>,
    automation_run_id: Option<&str>,
) -> Result<&'a str, Error> {
    chat_id
        .filter(|_| automation_run_id.is_none())
        .ok_or(Error::NoHomeChat)
}

impl Workspace {
    /// Remember a fact the person asked to have remembered.
    pub fn save_agent_memory(
        &mut self,
        agent_id: &str,
        new: NewAgentMemory,
    ) -> Result<AgentMemory, Error> {
        self.in_write_scope(|workspace| {
            let id = insert(&workspace.connection, "agent_memories", agent_id, &new)?;
            workspace.agent_memory(&id)
        })
    }

    /// Offer a fact for the person to accept or decline.
    pub fn suggest_agent_memory(
        &mut self,
        agent_id: &str,
        new: NewAgentMemory,
    ) -> Result<AgentMemory, Error> {
        self.in_write_scope(|workspace| {
            let table = "agent_memory_suggestions";
            let id = insert(&workspace.connection, table, agent_id, &new)?;
            workspace.agent_memory(&id)
        })
    }

    /// The offer an Agent makes from a Home Chat, for itself: a guest in another Agent's
    /// Home offers its own. The person decides.
    pub fn suggest_home_chat_memory(
        &mut self,
        chat_id: &str,
        new: NewAgentMemory,
    ) -> Result<AgentMemory, Error> {
        let home = self.home_chat_agent(chat_id)?.ok_or(Error::NoHomeChat)?;
        // Whoever is running now offers it; before a session says who, the one responsible.
        let answering = match self.chat_participant(chat_id)? {
            Some(participant) => Some(ParticipantKey::parse(&participant).agent_id.to_owned()),
            None => self.chat_owner(chat_id)?.agent.map(|agent| agent.id),
        };
        self.suggest_agent_memory(answering.as_deref().unwrap_or(&home), new)
    }

    pub fn accept_agent_memory_suggestion(&mut self, id: &str) -> Result<AgentMemory, Error> {
        self.in_write_scope(|workspace| {
            let connection = &workspace.connection;
            let offered = suggestions(connection, "id", id)?
                .pop()
                .ok_or_else(|| not_found(id))?;
            if let Some(scope) = &offered.scope {
                checked(connection, &offered.text, scope)?;
            }
            connection.execute(
                &format!("INSERT INTO agent_memories ({SHARED}) SELECT {SHARED} FROM agent_memory_suggestions WHERE id = ?1"),
                [id],
            )?;
            connection.execute("DELETE FROM agent_memory_suggestions WHERE id = ?1", [id])?;
            workspace.agent_memory(id)
        })
    }

    pub fn decline_agent_memory_suggestion(&mut self, id: &str) -> Result<(), Error> {
        let removed = self
            .connection
            .execute("DELETE FROM agent_memory_suggestions WHERE id = ?1", [id])?;
        if removed == 0 {
            return Err(not_found(id));
        }
        Ok(())
    }

    /// One saved or suggested memory, for the person who owns it.
    pub fn agent_memory(&self, id: &str) -> Result<AgentMemory, Error> {
        if let Some(memory) = saved(&self.connection, "id", id)?.pop() {
            return Ok(memory);
        }
        suggestions(&self.connection, "id", id)?
            .pop()
            .ok_or_else(|| not_found(id))
    }

    /// Everything one Agent remembers or has offered to, suggestions first.
    pub fn agent_memories(&self, agent_id: &str) -> Result<Vec<AgentMemory>, Error> {
        let mut memories = suggestions(&self.connection, "agent_id", agent_id)?;
        memories.extend(saved(&self.connection, "agent_id", agent_id)?);
        Ok(memories)
    }

    /// Replace a saved memory's text and scope. This also settles a conflicted memory.
    pub fn edit_agent_memory(
        &mut self,
        id: &str,
        text: &str,
        scope: MemoryScope,
    ) -> Result<AgentMemory, Error> {
        self.in_write_scope(|workspace| {
            let connection = &workspace.connection;
            let text = checked(connection, text, &scope)?;
            let (project_id, all_projects) = columns(&scope);
            let changed = connection.execute(
                "UPDATE agent_memories SET text = ?2, project_id = ?3, all_projects = ?4, alternatives = '[]' WHERE id = ?1 AND forgotten = 0",
                params![id, text, project_id, all_projects],
            )?;
            if changed == 0 {
                return Err(not_found(id));
            }
            workspace.agent_memory(id)
        })
    }

    /// Stop remembering for good, keeping only that this memory was forgotten. Returns
    /// what it was, so that Undo can save it again as a new memory.
    pub fn forget_agent_memory(&mut self, id: &str) -> Result<AgentMemory, Error> {
        self.in_write_scope(|workspace| {
            let was = saved(&workspace.connection, "id", id)?
                .pop()
                .ok_or_else(|| not_found(id))?;
            forget_everywhere(&workspace.connection, id)?;
            Ok(was)
        })
    }

    fn memory_project<'a>(&self, id: Option<&'a str>) -> Result<Option<&'a str>, Error> {
        Ok(match id {
            Some(id) if project_exists(&self.connection, id)? => Some(id),
            _ => None,
        })
    }

    /// Whether any `(id, revision)` memory pair a session was given may no longer be
    /// there: it was forgotten, corrected, disputed, or does not apply to `project_id`
    /// any more. Checks all pairs in a single batched query.
    pub(crate) fn any_memory_withdrawn(
        &self,
        memories: &[(&str, &str)],
        project_id: Option<&str>,
    ) -> Result<bool, Error> {
        if memories.is_empty() {
            return Ok(false);
        }
        let project = self.memory_project(project_id)?;
        let mut unique_ids: Vec<&str> = memories.iter().map(|(id, _)| *id).collect();
        unique_ids.sort_unstable();
        unique_ids.dedup();
        let ids_json = serde_json::to_string(&unique_ids)?;
        let mut statement = self.connection.prepare_cached(
            "SELECT id, project_id, all_projects, text
             FROM agent_memories
             WHERE id IN (SELECT value FROM json_each(?1))
               AND forgotten = 0
               AND alternatives = '[]'
               AND ((all_projects = 1 AND project_id IS NULL)
                    OR (all_projects = 0 AND project_id = ?2))",
        )?;
        let mut rows = statement.query(params![ids_json, project])?;
        let mut current: HashMap<String, String> = HashMap::with_capacity(unique_ids.len());
        while let Some(found) = rows.next()? {
            let mem_scope = scope(found.get(1)?, found.get(2)?);
            let text: String = found.get(3)?;
            current.insert(found.get(0)?, revision(&text, mem_scope.as_ref()));
        }
        for &(id, expected_revision) in memories {
            if current.get(id).map(String::as_str) != Some(expected_revision) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The memories to send with one question: this Agent's saved facts in scope that
    /// match it, closest first, up to three within about 600 tokens.
    pub fn recall_agent_memories(
        &self,
        recall: &MemoryRecall<'_>,
    ) -> Result<Vec<AgentMemory>, Error> {
        struct RecallCandidate {
            score: usize,
            id: String,
            agent_id: String,
            scope: Option<MemoryScope>,
            text: String,
            source: Option<String>,
            created_at: String,
        }
        if !owned_by_an_agent(&self.connection, recall.agent_id)? {
            return Ok(Vec::new());
        }
        let project = self.memory_project(recall.project_id)?;
        let asked: Vec<String> = terms(recall.query).into_iter().collect();
        if asked.is_empty() && recall.source.is_none() {
            return Ok(Vec::new());
        }
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {SHARED}
             FROM agent_memories
             WHERE forgotten = 0
               AND alternatives = '[]'
               AND agent_id = ?1
               AND ((all_projects = 1 AND project_id IS NULL)
                    OR (all_projects = 0 AND project_id = ?2))
             ORDER BY created_at DESC, rowid DESC"
        ))?;
        let mut rows = statement.query(params![recall.agent_id, project])?;
        let mut candidates = Vec::new();
        let mut word_buf = String::new();
        let mut matched = vec![false; asked.len()];
        while let Some(found) = rows.next()? {
            let id = found.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?;
            if recall.excluded.iter().any(|excluded| excluded == id) {
                continue;
            }
            let text = found.get_ref(4)?.as_str().map_err(rusqlite::Error::from)?;
            let source = found
                .get_ref(5)?
                .as_str_or_null()
                .map_err(rusqlite::Error::from)?;
            let mut score = usize::from(recall.source.is_some() && source == recall.source);
            if !asked.is_empty() {
                matched.fill(false);
                let mut remaining = asked.len();
                for raw_word in text.split(|c: char| !c.is_alphanumeric()) {
                    if remaining == 0 {
                        break;
                    }
                    word_buf.clear();
                    let char_count = if raw_word.is_ascii() {
                        if raw_word.len() < 3 {
                            continue;
                        }
                        word_buf.push_str(raw_word);
                        word_buf.make_ascii_lowercase();
                        word_buf.len()
                    } else {
                        word_buf.push_str(&raw_word.to_lowercase());
                        word_buf.chars().count()
                    };
                    if char_count < 3 || COMMON.binary_search(&word_buf.as_str()).is_ok() {
                        continue;
                    }
                    for (asked_word, seen) in asked.iter().zip(matched.iter_mut()) {
                        if !*seen && same_word(asked_word, word_buf.as_str()) {
                            *seen = true;
                            score += 1;
                            remaining -= 1;
                        }
                    }
                }
            }
            if score == 0 {
                continue;
            }
            let mem_scope = scope(found.get(2)?, found.get(3)?);
            candidates.push(RecallCandidate {
                score,
                id: id.to_owned(),
                agent_id: found.get(1)?,
                scope: mem_scope,
                text: text.to_owned(),
                source: source.map(str::to_owned),
                created_at: found.get(6)?,
            });
        }
        // Stable, so equal matches stay newest first.
        candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.score));
        let mut spent = 0;
        Ok(candidates
            .into_iter()
            .filter(|candidate| {
                // About four characters to a token.
                let tokens = candidate.text.chars().count().div_ceil(4);
                let fits = spent + tokens <= RECALL_TOKENS;
                if fits {
                    spent += tokens;
                }
                fits
            })
            .take(RECALL_LIMIT)
            .map(|candidate| {
                let rev = revision(&candidate.text, candidate.scope.as_ref());
                AgentMemory {
                    id: candidate.id,
                    agent_id: candidate.agent_id,
                    scope: candidate.scope,
                    text: candidate.text,
                    status: MemoryStatus::Saved,
                    source: candidate.source,
                    created_at: candidate.created_at,
                    revision: rev,
                    alternatives: Vec::new(),
                }
            })
            .collect())
    }
}

fn forget(connection: &Connection, id: &str) -> Result<(), Error> {
    connection.execute(
        "UPDATE agent_memories SET forgotten = 1, text = '', project_id = NULL, all_projects = 0, source = NULL, alternatives = '[]' WHERE id = ?1",
        [id],
    )?;
    Ok(())
}

fn is_forgotten(connection: &Connection, id: &str) -> Result<bool, Error> {
    Ok(connection
        .query_row(
            "SELECT forgotten FROM agent_memories WHERE id = ?1",
            [id],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(false))
}

/// Whether sync may keep this copy of a record. It may not once the memory is
/// forgotten here, even if a file with its text was on its way meanwhile.
pub(crate) fn may_keep(connection: &Connection, record: &SyncRecord) -> Result<bool, Error> {
    Ok(record.kind != SyncKind::AgentMemory
        || forgotten(record)
        || !is_forgotten(connection, &record.id)?)
}

/// Also clears the copies that sync keeps, which hold the text too.
fn forget_everywhere(connection: &Connection, id: &str) -> Result<(), Error> {
    forget(connection, id)?;
    connection.execute(
        "UPDATE sync_files SET content = NULL, wanted = NULL, applied = NULL WHERE kind = 'agent_memory' AND id = ?1",
        [id],
    )?;
    crate::sync::engine::clear_displaced_record(connection, SyncKind::AgentMemory, id)
}

/// Forget what every deleted Agent remembered or offered to. An Agent can be deleted on
/// one desktop while another still teaches it, so sync repeats this once files arrived:
/// it is an ordinary local change that then travels to the other desktops.
pub(crate) fn forget_deleted_agents(connection: &Connection) -> Result<(), Error> {
    const GONE: &str = "agent_id IN (SELECT id FROM automation_agents WHERE trashed = 1)";
    let memories = connection
        .prepare_cached(&format!(
            "SELECT id FROM agent_memories WHERE forgotten = 0 AND {GONE}"
        ))?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let has_suggestions: bool = connection
        .prepare_cached(&format!(
            "SELECT EXISTS(SELECT 1 FROM agent_memory_suggestions WHERE {GONE})"
        ))?
        .query_row([], |row| row.get(0))?;
    if memories.is_empty() && !has_suggestions {
        return Ok(());
    }
    for id in memories {
        forget_everywhere(connection, &id)?;
    }
    if has_suggestions {
        connection.execute(
            &format!("DELETE FROM agent_memory_suggestions WHERE {GONE}"),
            [],
        )?;
    }
    Ok(())
}

fn forgotten(record: &SyncRecord) -> bool {
    record.fields.get("forgotten") == Some(&SyncValue::Flag(true))
}

const ALTERNATIVES: &str = "alternatives";

/// What a memory says and where it applies, as one value: two desktops' changes to it
/// are never combined field by field.
fn content(record: &SyncRecord) -> String {
    let text = |name| crate::sync_files::text(&record.fields, name).map(str::to_owned);
    serde_json::json!(Version {
        text: text("body").unwrap_or_default(),
        project: text("project"),
        all_projects: record.fields.get("all_projects") == Some(&SyncValue::Flag(true)),
    })
    .to_string()
}

fn alternatives(record: Option<&SyncRecord>) -> BTreeSet<String> {
    match record.and_then(|record| record.fields.get(ALTERNATIVES)) {
        Some(SyncValue::Set(items)) => items.clone(),
        _ => BTreeSet::new(),
    }
}

/// Merge two versions of a memory. Forgetting wins over everything. A memory changed
/// differently on both sides keeps both versions, which every desktop then holds back
/// from recall until the person edits it.
pub(crate) fn merge(
    base: Option<&SyncRecord>,
    local: &SyncRecord,
    remote: &SyncRecord,
) -> SyncRecord {
    if forgotten(local) || forgotten(remote) {
        let mut tombstone = local.clone();
        tombstone
            .fields
            .retain(|name, _| matches!(name.as_str(), "agent" | "created_at"));
        tombstone.fields.extend([
            ("all_projects".into(), SyncValue::Flag(false)),
            ("forgotten".into(), SyncValue::Flag(true)),
            ("body".into(), SyncValue::Text(String::new())),
        ]);
        return tombstone;
    }
    let (before, ours, theirs) = (base.map(content), content(local), content(remote));
    let changed_apart =
        ours != theirs && before.as_ref() != Some(&ours) && before.as_ref() != Some(&theirs);
    let mut merged = if before.as_ref() == Some(&ours) {
        remote.clone()
    } else {
        local.clone()
    };
    // As for any set: an addition is kept, and a version one side settled goes away.
    let (b, l, r) = (
        alternatives(base),
        alternatives(Some(local)),
        alternatives(Some(remote)),
    );
    let mut open: BTreeSet<String> = l
        .union(&r)
        .filter(|item| !b.contains(*item) || (l.contains(*item) && r.contains(*item)))
        .cloned()
        .collect();
    if changed_apart {
        open.extend([ours, theirs]);
    }
    if open.is_empty() {
        merged.fields.remove(ALTERNATIVES);
    } else {
        merged
            .fields
            .insert(ALTERNATIVES.into(), SyncValue::Set(open));
    }
    merged
}

/// Make the Workspace hold a memory that arrived, unless it was forgotten here: no
/// older copy brings a forgotten memory back.
pub(crate) fn apply(connection: &Connection, record: &SyncRecord) -> Result<(), Error> {
    if is_forgotten(connection, &record.id)? {
        return Ok(());
    }
    let text = |name| crate::sync_files::text(&record.fields, name);
    let open = alternatives(Some(record));
    versions(open.iter().cloned())?;
    let open = serde_json::to_string(&open).map_err(|error| Error::SyncFile(error.to_string()))?;
    connection.execute(
        "INSERT INTO agent_memories (id, agent_id, project_id, all_projects, text, source, alternatives, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(id) DO UPDATE SET agent_id = excluded.agent_id, project_id = excluded.project_id, all_projects = excluded.all_projects, text = excluded.text, source = excluded.source, alternatives = excluded.alternatives",
        params![
            record.id,
            text("agent"),
            text("project"),
            record.fields.get("all_projects") == Some(&SyncValue::Flag(true)),
            text("body").unwrap_or(""),
            text("source"),
            open,
            text("created_at"),
        ],
    )?;
    if forgotten(record) {
        forget(connection, &record.id)?;
    }
    Ok(())
}
