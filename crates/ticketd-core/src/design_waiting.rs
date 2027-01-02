//! Comments on a Design that wait: what the person wrote beside a part and has not sent.
//! They belong to the person and the Design, not to a window, and stay on this computer.
//!
//! A waiting comment has the ID its Discussion will have, or, for a reply, the ID of the
//! Discussion it answers. So pins, the message that carries it and `design reply` use one
//! ID from the start. It becomes shared in the write that records that the harness
//! confirmed that message, and never before (ADR 0084).

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension as _, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::chats::journal::workspace_generation;
use crate::format::{ChangeToken::Unchanged, Storage, Table, named::Migration};
use crate::{Discussion, DiscussionSource, Error, FileLocator, FileRevisionRef, Workspace};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "artifacts.design_waiting_comments",
        requires: &["artifacts.design_messages"],
        apply: |tx| {
            Ok(tx.execute_batch(
                "CREATE TABLE design_waiting_comments (
                     -- The ID its Discussion will have; for a reply, the Discussion.
                     discussion_id TEXT PRIMARY KEY,
                     artifact_id TEXT NOT NULL,
                     reply INTEGER NOT NULL,
                     version_id TEXT NOT NULL,
                     -- The place as it will be shared.
                     pinned TEXT NOT NULL,
                     words TEXT NOT NULL,
                     note INTEGER NOT NULL,
                     revision INTEGER NOT NULL DEFAULT 1,
                     -- The request of the Send that carries it, while one does.
                     sent_with TEXT
                 );
                 CREATE INDEX design_waiting_comments_design
                   ON design_waiting_comments(artifact_id);",
            )?)
        },
        tables: &[Table::omitted(
            "design_waiting_comments",
            "device-local comments that wait to be sent",
            Unchanged,
        )],
    }],
};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Where on a version a new comment sits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignSpot {
    pub member: String,
    pub locator: FileLocator,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// What a window keeps of a comment that waits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignDraft {
    pub artifact_id: String,
    /// The version on screen.
    pub version_id: String,
    /// None for a new comment.
    pub discussion_id: Option<String>,
    /// Where it sits; none for a reply, which sits where its Discussion does.
    pub spot: Option<DesignSpot>,
    pub words: String,
    /// "Only a note": nobody is asked.
    pub note: bool,
    /// The revision this window last saw, 0 for none. Where another window has written
    /// since, both texts are kept.
    pub revision: u32,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The Send that carries a comment and has not arrived yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignSending {
    pub chat_id: String,
    /// It is not certain that the message arrived: the person decides in the Chat.
    pub unconfirmed: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A comment that waits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignWaiting {
    pub discussion_id: String,
    pub artifact_id: String,
    pub version_id: String,
    pub version_number: Option<u32>,
    pub member: String,
    pub locator: FileLocator,
    pub words: String,
    pub note: bool,
    /// A reply in a Discussion that is already shared.
    pub reply: bool,
    pub revision: u32,
    /// While on its way it cannot be changed.
    pub sending: Option<DesignSending>,
    /// The Design, version or File it is about is gone: it can be copied or deleted.
    pub gone: bool,
}

struct Row {
    discussion_id: String,
    artifact_id: String,
    reply: bool,
    version_id: String,
    pinned: FileRevisionRef,
    words: String,
    note: bool,
    revision: u32,
    sent_with: Option<String>,
}

const ROWS: &str = "SELECT discussion_id, artifact_id, reply, version_id, pinned, words, note,
    revision, sent_with FROM design_waiting_comments";

fn read_rows(conn: &Connection, filter: &str, value: &str) -> Result<Vec<Row>, Error> {
    let mut statement = conn.prepare_cached(&format!("{ROWS} WHERE {filter} ORDER BY rowid"))?;
    let rows = statement.query_map([value], |row| {
        let pinned: String = row.get(4)?;
        let pinned = serde_json::from_str(&pinned).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, error.into())
        })?;
        Ok(Row {
            discussion_id: row.get(0)?,
            artifact_id: row.get(1)?,
            reply: row.get(2)?,
            version_id: row.get(3)?,
            pinned,
            words: row.get(5)?,
            note: row.get(6)?,
            revision: row.get(7)?,
            sent_with: row.get(8)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn find(conn: &Connection, discussion_id: &str) -> Result<Option<Row>, Error> {
    Ok(read_rows(conn, "discussion_id = ?1", discussion_id)?.pop())
}

impl Row {
    fn sending(&self, conn: &Connection) -> Result<Option<DesignSending>, Error> {
        match &self.sent_with {
            Some(request) => crate::design_messages::on_its_way(conn, request),
            None => Ok(None),
        }
    }

    fn refuse_if_on_its_way(&self, conn: &Connection) -> Result<(), Error> {
        if self.sending(conn)?.is_some() {
            return Err(Error::Artifact(
                "this comment is on its way to an Agent and cannot be changed".into(),
            ));
        }
        Ok(())
    }

    fn view(self, workspace: &Workspace) -> Result<DesignWaiting, Error> {
        let conn = &workspace.connection;
        let version: Option<u32> = conn
            .prepare_cached(
                "SELECT number FROM artifact_versions WHERE artifact_id = ?1 AND id = ?2",
            )?
            .query_row([&self.artifact_id, &self.version_id], |row| row.get(0))
            .optional()?;
        let gone = version.is_none()
            || crate::artifacts::release::ensure_retained(conn, &self.version_id).is_err();
        let sending = self.sending(conn)?;
        let member = self
            .pinned
            .artifact
            .map(|spot| spot.member)
            .unwrap_or_default();
        Ok(DesignWaiting {
            discussion_id: self.discussion_id,
            artifact_id: self.artifact_id,
            version_id: self.version_id,
            version_number: version,
            member,
            locator: self.pinned.locator,
            words: self.words,
            note: self.note,
            reply: self.reply,
            revision: self.revision,
            sending,
            gone,
        })
    }
}

/// The number of each comment on a Design, by its Discussion's ID: the one place that gives
/// it. Pins, the conversation and the words an Agent reads all say what this says.
/// Comments count in the order they were made, then those that still wait, so a Send moves
/// none; neither does resolving one. An Agent's question takes no number, and neither does a
/// comment on the Design as a whole, which has no pin.
pub(crate) fn numbers(conn: &Connection, artifact_id: &str) -> Result<HashMap<String, u32>, Error> {
    let mut statement = conn.prepare_cached(
        "SELECT id FROM (
             SELECT d.id AS id, 0 AS waiting, d.created_at AS made, d.rowid AS written
             FROM discussions d JOIN discussion_file_anchors a ON a.discussion_id = d.id
             WHERE d.source_kind = 'artifact' AND d.source_id = ?1
               AND json_extract(a.pinned, '$.locator.kind') <> 'whole'
               AND NOT EXISTS (SELECT 1 FROM design_questions q WHERE q.discussion_id = d.id)
               AND NOT EXISTS (
                   SELECT 1 FROM design_message_comments c
                   JOIN design_messages m ON m.request_id = c.request_id
                   WHERE c.discussion_id = d.id AND m.purpose = 'ask'
               )
             UNION ALL
             SELECT discussion_id, 1, '', rowid FROM design_waiting_comments
             WHERE artifact_id = ?1 AND reply = 0
         ) ORDER BY waiting, made, written",
    )?;
    let ids = statement.query_map([artifact_id], |row| row.get::<_, String>(0))?;
    (1..)
        .zip(ids)
        .map(|(number, id)| Ok((id?, number)))
        .collect()
}

/// Keep both texts where two windows wrote the same comment.
fn merged(theirs: &str, mine: &str) -> String {
    if mine.contains(theirs) {
        mine.to_owned()
    } else if theirs.contains(mine) {
        theirs.to_owned()
    } else {
        format!("{theirs}\n{mine}")
    }
}

/// Whether a comment waits under this ID.
pub(crate) fn waits(conn: &Connection, discussion_id: &str) -> Result<bool, Error> {
    Ok(find(conn, discussion_id)?.is_some())
}

/// The words as a Send carries them, and whether they answer a shared Discussion; none
/// where nothing waits for an Agent under this ID.
pub(crate) fn to_send(
    conn: &Connection,
    artifact_id: &str,
    discussion_id: &str,
) -> Result<Option<(String, bool)>, Error> {
    Ok(find(conn, discussion_id)?
        .filter(|row| !row.note && row.artifact_id == artifact_id)
        .map(|row| (row.words, row.reply)))
}

/// Where a waiting comment or reply sits.
pub(crate) fn place_of(
    conn: &Connection,
    discussion_id: &str,
) -> Result<Option<FileRevisionRef>, Error> {
    Ok(find(conn, discussion_id)?.map(|row| row.pinned))
}

/// The place of the waiting comment that the Send of `request_id` carries.
pub(crate) fn carried_place(
    conn: &Connection,
    request_id: &str,
    discussion_id: &str,
) -> Result<Option<FileRevisionRef>, Error> {
    Ok(find(conn, discussion_id)?
        .filter(|row| row.sent_with.as_deref() == Some(request_id))
        .map(|row| row.pinned))
}

pub(crate) fn sent_with(
    conn: &Connection,
    request_id: &str,
    discussion_id: &str,
) -> Result<(), Error> {
    conn.execute(
        "UPDATE design_waiting_comments SET sent_with = ?1 WHERE discussion_id = ?2 AND note = 0",
        [request_id, discussion_id],
    )?;
    Ok(())
}

/// A request that is sent again takes this waiting comment with it, unless the person
/// has written in it since.
pub(crate) fn sent_again(
    conn: &Connection,
    from: &str,
    to: &str,
    discussion_id: &str,
) -> Result<(), Error> {
    conn.execute(
        "UPDATE design_waiting_comments SET sent_with = ?2
         WHERE sent_with = ?1 AND discussion_id = ?3",
        [from, to, discussion_id],
    )?;
    Ok(())
}

/// The waiting comments whose message the harness has confirmed: those of one
/// submission, or all of them.
pub(crate) fn confirmed(conn: &Connection, attempt_id: Option<&str>) -> Result<Vec<String>, Error> {
    Ok(conn
        .prepare_cached(
            "SELECT w.discussion_id FROM design_waiting_comments w
             JOIN design_messages m ON m.request_id = w.sent_with
               AND m.artifact_id = w.artifact_id AND m.purpose = 'change'
             WHERE m.generation = ?2 AND EXISTS (
                 SELECT 1 FROM chat_submission_attempts a
                 WHERE a.message_id = m.message_id AND (?1 IS NULL OR a.id = ?1)
                   AND (a.delivery = 'acknowledged' OR a.turn_id IS NOT NULL)
                   AND a.delivery NOT IN ('not_delivered', 'rejected'))
             ORDER BY w.rowid",
        )?
        .query_map(params![attempt_id, workspace_generation(conn)?], |row| {
            row.get(0)
        })?
        .collect::<Result<_, _>>()?)
}

/// Make shared what the harness has confirmed. Runs in the caller's write.
pub(crate) fn publish_confirmed(conn: &Connection, attempt_id: Option<&str>) -> Result<(), Error> {
    for id in confirmed(conn, attempt_id)? {
        if let Some(row) = find(conn, &id)? {
            publish(conn, &row)?;
        }
    }
    Ok(())
}

/// Turn a waiting comment into its Discussion, or its entry in one.
fn publish(conn: &Connection, row: &Row) -> Result<(), Error> {
    let exists = crate::discussions::exists(conn, &row.discussion_id)?;
    // A reply whose Discussion is gone stays here, to be copied or deleted.
    if row.reply && !exists {
        return Ok(());
    }
    if row.reply || !exists {
        crate::discussions::artifacts::publish_comment(
            conn,
            &row.discussion_id,
            &row.artifact_id,
            (!row.reply).then_some(&row.pinned),
            &row.words,
        )?;
    }
    conn.execute(
        "DELETE FROM design_waiting_comments WHERE discussion_id = ?1",
        [&row.discussion_id],
    )?;
    Ok(())
}

impl Workspace {
    /// What waits on a Design, oldest first.
    pub fn design_waiting(&self, artifact_id: &str) -> Result<Vec<DesignWaiting>, Error> {
        self.read(|workspace| {
            read_rows(&workspace.connection, "artifact_id = ?1", artifact_id)?
                .into_iter()
                .map(|row| row.view(workspace))
                .collect()
        })
    }

    /// The number of each comment on a Design.
    pub fn design_comment_numbers(&self, artifact_id: &str) -> Result<HashMap<String, u32>, Error> {
        self.read(|workspace| numbers(&workspace.connection, artifact_id))
    }

    /// Keep what a window holds of a comment. The answer carries the ID and revision the
    /// window writes to next.
    pub fn keep_design_comment(&mut self, draft: &DesignDraft) -> Result<DesignWaiting, Error> {
        let words = crate::discussions::comment_body(&draft.words)?;
        self.in_immediate_write(|workspace| {
            let conn = &workspace.connection;
            let known = match &draft.discussion_id {
                Some(id) => find(conn, id)?,
                None => None,
            };
            let id = match known {
                Some(row) => {
                    workspace.rewrite(&row, draft, words)?;
                    row.discussion_id
                }
                None => workspace.add_waiting(draft, words)?,
            };
            let row = find(&workspace.connection, &id)?
                .ok_or_else(|| Error::Artifact("the comment is not here".into()))?;
            row.view(workspace)
        })
    }

    fn rewrite(&mut self, row: &Row, draft: &DesignDraft, words: &str) -> Result<(), Error> {
        let conn = &self.connection;
        row.refuse_if_on_its_way(conn)?;
        if row.artifact_id != draft.artifact_id {
            return Err(Error::Artifact("this comment is on another Design".into()));
        }
        let words = if draft.revision == row.revision {
            words.to_owned()
        } else {
            merged(&row.words, words)
        };
        crate::discussions::comment_body(&words)?;
        let held = row.pinned.artifact.as_ref().map(|spot| &spot.member);
        let moved = draft.spot.as_ref().filter(|spot| {
            !row.reply && (spot.locator != row.pinned.locator || Some(&spot.member) != held)
        });
        let pinned = match moved {
            // The comment keeps the version it was made on.
            Some(spot) => crate::discussions::artifacts::pin(
                conn,
                &row.artifact_id,
                &row.version_id,
                &spot.member,
                &spot.locator,
            )?,
            None => row.pinned.clone(),
        };
        conn.execute(
            "UPDATE design_waiting_comments
             SET words = ?2, note = ?3, pinned = ?4, revision = revision + 1, sent_with = NULL
             WHERE discussion_id = ?1",
            params![
                row.discussion_id,
                words,
                draft.note,
                serde_json::to_string(&pinned)?
            ],
        )?;
        Ok(())
    }

    fn add_waiting(&mut self, draft: &DesignDraft, words: &str) -> Result<String, Error> {
        let conn = &self.connection;
        let shared = match &draft.discussion_id {
            Some(id) => crate::discussions::exists(conn, id)?,
            None => false,
        };
        let (id, pinned, reply) = match (&draft.discussion_id, &draft.spot) {
            (Some(id), None) if shared => {
                let discussion = self.discussion(id, 1, 0)?.discussion;
                let file = discussion.file.filter(|_| {
                    discussion.source == DiscussionSource::artifact(&draft.artifact_id)
                });
                let Some(file) = file else {
                    return Err(Error::Artifact("this comment is not on this Design".into()));
                };
                if discussion.resolved_at.is_some() {
                    return Err(Error::Artifact("reopen a closed comment to reply".into()));
                }
                (id.clone(), file.pinned, true)
            }
            (id, Some(spot)) => {
                let pinned = crate::discussions::artifacts::pin(
                    conn,
                    &draft.artifact_id,
                    &draft.version_id,
                    &spot.member,
                    &spot.locator,
                )?;
                // An ID that is given comes back from Undo. One that was shared
                // meanwhile is taken, so these words are a new comment.
                let id = match id {
                    Some(id) if !shared && Uuid::parse_str(id).is_ok() => id.clone(),
                    _ => Uuid::new_v4().to_string(),
                };
                (id, pinned, false)
            }
            _ => return Err(Error::Artifact("this comment is not here any more".into())),
        };
        conn.execute(
            "INSERT INTO design_waiting_comments
                 (discussion_id, artifact_id, reply, version_id, pinned, words, note)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                id,
                draft.artifact_id,
                reply,
                draft.version_id,
                serde_json::to_string(&pinned)?,
                words,
                draft.note
            ],
        )?;
        Ok(id)
    }

    /// The bin. Returns what was there, so that Undo can keep it again; none where
    /// nothing waited.
    pub fn delete_design_comment(
        &mut self,
        discussion_id: &str,
    ) -> Result<Option<DesignWaiting>, Error> {
        self.in_immediate_write(|workspace| {
            let Some(row) = find(&workspace.connection, discussion_id)? else {
                return Ok(None);
            };
            row.refuse_if_on_its_way(&workspace.connection)?;
            workspace.connection.execute(
                "DELETE FROM design_waiting_comments WHERE discussion_id = ?1",
                [discussion_id],
            )?;
            row.view(workspace).map(Some)
        })
    }

    /// "Only a note": share it now, without asking anyone.
    pub fn keep_design_note(&mut self, discussion_id: &str) -> Result<Discussion, Error> {
        self.in_immediate_write(|workspace| {
            let conn = &workspace.connection;
            if let Some(row) = find(conn, discussion_id)? {
                row.refuse_if_on_its_way(conn)?;
                publish(conn, &row)?;
            }
            Ok(workspace.discussion(discussion_id, 1, 0)?.discussion)
        })
    }
}
