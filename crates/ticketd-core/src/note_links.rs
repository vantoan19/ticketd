//! The tickets and Documents made from a note (ADR 0065).
//!
//! A link belongs to its note, so it stays through moves, Trash and Undo, and
//! it travels in the note's sync file.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{Error, Workspace, write_scope};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteLinkKind {
    Ticket,
    Document,
}

impl NoteLinkKind {
    fn name(self) -> &'static str {
        match self {
            Self::Ticket => "ticket",
            Self::Document => "document",
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// What a note shows about one record made from it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NoteLink {
    pub note_id: String,
    pub kind: NoteLinkKind,
    /// The ticket's or Document's ID.
    pub record_id: String,
    /// A ticket's reference, or a Document's heading.
    pub label: String,
    pub title: String,
    /// A ticket's status; none for a Document.
    pub status: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_status: Option<crate::ProjectStatusRef>,
    pub trashed: bool,
}

impl Workspace {
    /// The links of every note on a board, each note's tickets before
    /// its Documents: the same order on every desktop.
    /// A record that has not arrived by sync yet is not listed.
    pub fn board_note_links(&self, board_id: &str) -> Result<Vec<NoteLink>, Error> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT l.note_id, l.kind = 'ticket', l.record_id,
                    COALESCE(t.reference, {heading}), COALESCE(t.title, {heading}),
                    t.status, COALESCE(t.trashed, d.trashed), {own}
             FROM note_links l
             JOIN notes n ON n.id = l.note_id
             LEFT JOIN tickets t ON l.kind = 'ticket' AND t.id = l.record_id
             LEFT JOIN documents d ON l.kind = 'document' AND d.id = l.record_id
             WHERE n.board_id = ?1 AND NOT n.withdrawn AND COALESCE(t.id, d.id) IS NOT NULL
             ORDER BY l.kind DESC, t.reference, d.created_at, l.record_id",
            heading = crate::documents::HEADING,
            own = crate::statuses::ref_sql("t")
        ))?;
        Ok(statement
            .query_map([board_id], |row| {
                Ok(NoteLink {
                    note_id: row.get(0)?,
                    kind: if row.get(1)? {
                        NoteLinkKind::Ticket
                    } else {
                        NoteLinkKind::Document
                    },
                    record_id: row.get(2)?,
                    label: row.get(3)?,
                    title: row.get(4)?,
                    status: row.get(5)?,
                    project_status: row.get(7)?,
                    trashed: row.get(6)?,
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    /// Link a note to a ticket (reference or ID) or a Document (ID), or take the
    /// link away. Neither record changes, and repeating it changes nothing.
    pub fn set_note_link(
        &mut self,
        note_id: &str,
        record: &str,
        linked: bool,
    ) -> Result<(), Error> {
        write_scope::run(&self.connection, |tx| {
            // A note taken back or in Trash keeps and takes its links.
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM notes WHERE id = ?1)",
                [note_id],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(Error::NoteNotFound(note_id.to_owned()));
            }
            let document: Option<String> = tx
                .query_row("SELECT id FROM documents WHERE id = ?1", [record], |row| {
                    row.get(0)
                })
                .optional()?;
            let (kind, id) = match document {
                Some(id) => (NoteLinkKind::Document, id),
                None => (NoteLinkKind::Ticket, tx.even_if_trashed(record)?),
            };
            let sql = if linked {
                "INSERT OR IGNORE INTO note_links (note_id, kind, record_id) VALUES (?1, ?2, ?3)"
            } else {
                "DELETE FROM note_links WHERE note_id = ?1 AND kind = ?2 AND record_id = ?3"
            };
            tx.execute(sql, params![note_id, kind.name(), id])?;
            Ok(())
        })
    }
}

/// The notes of a board that show a link under their text.
pub(crate) fn linked_notes(c: &Connection, board_id: &str) -> Result<Vec<String>, Error> {
    let mut statement = c.prepare(
        "SELECT DISTINCT l.note_id FROM note_links l
         JOIN notes n ON n.id = l.note_id WHERE n.board_id = ?1",
    )?;
    Ok(statement
        .query_map([board_id], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}
