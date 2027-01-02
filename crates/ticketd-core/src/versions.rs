//! Local version history of tickets and Documents: the previous row is saved whenever a
//! field a person would compare changes, whichever write path or incoming sync changed it.

use crate::format::{ChangeToken::Unchanged, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[Table::omitted(
    "record_versions",
    "device-local earlier versions, kept for 30 days",
    Unchanged,
)]);

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde::{Deserialize, Serialize};

use crate::{
    DocumentPatch, Error, ProjectStatusRef, Status, TicketPatch, Workspace, relationships, statuses,
};

/// How long an earlier version is kept after a newer one replaced it.
const RETENTION_DAYS: i64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordKind {
    Ticket,
    Document,
}

impl RecordKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Ticket => "ticket",
            Self::Document => "document",
        }
    }
}

/// One earlier version in a record's history, without its content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionSummary {
    pub id: i64,
    /// UTC time the change that replaced this version was saved.
    pub replaced_at: String,
    /// The fields that change altered: `title`, `body`, `status`, `trashed`.
    pub changed: Vec<String>,
    /// The desktop whose change replaced this version, when it arrived by sync;
    /// `None` for a change made on this device.
    pub device: Option<String>,
}

/// An earlier version of a ticket or Document, for comparison with the current record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    pub id: i64,
    pub kind: RecordKind,
    /// The GUID of the ticket or Document.
    pub record_id: String,
    pub replaced_at: String,
    pub changed: Vec<String>,
    /// The desktop whose change replaced this version, when it arrived by sync;
    /// `None` for a change made on this device.
    pub device: Option<String>,
    /// A Document may have no title; a ticket always has one.
    pub title: Option<String>,
    pub body: String,
    /// Tickets only.
    pub status: Option<Status>,
    /// Tickets only, when the version showed a status of its Project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_status: Option<ProjectStatusRef>,
    pub trashed: bool,
}

pub(crate) fn migrate(tx: &Transaction<'_>) -> Result<(), Error> {
    // ponytail: every saved change keeps a full copy of the body, so a long Document
    // autosaved for 30 days stores many copies. Thin out bursts if size becomes a problem.
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS record_versions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            kind TEXT NOT NULL CHECK (kind IN ('ticket', 'document')),
            record_id TEXT NOT NULL,
            replaced_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
            changed TEXT NOT NULL,
            title TEXT,
            body TEXT NOT NULL,
            status TEXT,
            trashed INTEGER NOT NULL,
            device TEXT);
        CREATE INDEX IF NOT EXISTS record_versions_record ON record_versions(kind, record_id);
        DROP TRIGGER IF EXISTS record_version_ticket;
        DROP TRIGGER IF EXISTS record_version_document;
        CREATE TRIGGER record_version_ticket AFTER UPDATE ON tickets
        WHEN OLD.title IS NOT NEW.title OR OLD.body IS NOT NEW.body
            OR OLD.status IS NOT NEW.status OR OLD.trashed IS NOT NEW.trashed
        BEGIN
            INSERT INTO record_versions (kind, record_id, changed, title, body, status, trashed, device)
            VALUES ('ticket', OLD.id, trim(
                CASE WHEN OLD.title IS NOT NEW.title THEN 'title ' ELSE '' END
                || CASE WHEN OLD.body IS NOT NEW.body THEN 'body ' ELSE '' END
                || CASE WHEN OLD.status IS NOT NEW.status THEN 'status ' ELSE '' END
                || CASE WHEN OLD.trashed IS NOT NEW.trashed THEN 'trashed' ELSE '' END),
                OLD.title, OLD.body, OLD.status, OLD.trashed, (SELECT origin FROM sync_capture));
        END;
        CREATE TRIGGER record_version_document AFTER UPDATE ON documents
        WHEN OLD.title IS NOT NEW.title OR OLD.body IS NOT NEW.body
            OR OLD.trashed IS NOT NEW.trashed
        BEGIN
            INSERT INTO record_versions (kind, record_id, changed, title, body, trashed, device)
            VALUES ('document', OLD.id, trim(
                CASE WHEN OLD.title IS NOT NEW.title THEN 'title ' ELSE '' END
                || CASE WHEN OLD.body IS NOT NEW.body THEN 'body ' ELSE '' END
                || CASE WHEN OLD.trashed IS NOT NEW.trashed THEN 'trashed' ELSE '' END),
                OLD.title, OLD.body, OLD.trashed, (SELECT origin FROM sync_capture));
        END;",
    )?;
    Ok(())
}

fn changed_fields(changed: &str) -> Vec<String> {
    changed.split_whitespace().map(str::to_owned).collect()
}

pub(crate) fn latest_document_trash_was_synced(
    connection: &Connection,
    id: &str,
) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT trashed = 0 AND device IS NOT NULL FROM record_versions
             WHERE kind = 'document' AND record_id = ?1
               AND instr(' ' || changed || ' ', ' trashed ') > 0
             ORDER BY id DESC LIMIT 1",
        )?
        .query_row([id], |row| row.get(0))
        .optional()?
        .unwrap_or(false))
}

const VERSION_COLUMNS: &str =
    "v.id, v.kind, v.record_id, v.replaced_at, v.changed, v.title, v.body,
    v.status, v.trashed, v.device,
    (SELECT json_object('id', s.id, 'name', s.name, 'color', s.color)
     FROM project_statuses s WHERE s.id = v.project_status_id)";

fn version_from_row(row: &Row<'_>) -> Result<Version, Error> {
    let kind: String = row.get(1)?;
    let changed: String = row.get(4)?;
    let status: Option<String> = row.get(7)?;
    Ok(Version {
        id: row.get(0)?,
        kind: if kind == "ticket" {
            RecordKind::Ticket
        } else {
            RecordKind::Document
        },
        record_id: row.get(2)?,
        replaced_at: row.get(3)?,
        changed: changed_fields(&changed),
        title: row.get(5)?,
        body: row.get(6)?,
        status: status.map(|status| status.parse()).transpose()?,
        trashed: row.get(8)?,
        device: row.get(9)?,
        project_status: row.get(10)?,
    })
}

fn read(connection: &Connection, id: i64) -> Result<Version, Error> {
    let mut statement = connection.prepare_cached(&format!(
        "SELECT {VERSION_COLUMNS} FROM record_versions v WHERE v.id = ?1"
    ))?;
    let mut rows = statement.query([id])?;
    match rows.next()? {
        Some(row) => version_from_row(row),
        None => Err(Error::NotFound(format!("version {id}"))),
    }
}

impl Workspace {
    /// The earlier versions of a ticket (by Ticket reference) or Document (by id), newest
    /// first. The current version is the record itself and is not listed.
    pub fn versions(
        &self,
        kind: RecordKind,
        reference: &str,
    ) -> Result<Vec<VersionSummary>, Error> {
        self.read(|_| {
        let record_id = match kind {
            RecordKind::Ticket => relationships::id(&self.connection, reference)?,
            RecordKind::Document => self.show_document(reference)?.id,
        };
        let mut statement = self.connection.prepare_cached(
            "SELECT id, replaced_at, changed, device FROM record_versions WHERE kind = ?1 AND record_id = ?2 ORDER BY id DESC",
        )?;
        let versions = statement
            .query_map(params![kind.as_str(), record_id], |row| {
                Ok(VersionSummary {
                    id: row.get(0)?,
                    replaced_at: row.get(1)?,
                    changed: changed_fields(&row.get::<_, String>(2)?),
                    device: row.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(versions)
        })
    }

    /// Every earlier version of a ticket (by Ticket reference) or Document (by id) with its
    /// content, newest first, loaded in a single query.
    pub fn versions_with_content(
        &self,
        kind: RecordKind,
        reference: &str,
    ) -> Result<Vec<Version>, Error> {
        self.read(|_| {
            let record_id = match kind {
                RecordKind::Ticket => relationships::id(&self.connection, reference)?,
                RecordKind::Document => self.show_document(reference)?.id,
            };
            let mut statement = self.connection.prepare_cached(&format!(
                "SELECT {VERSION_COLUMNS}
                 FROM record_versions v
                 WHERE v.kind = ?1 AND v.record_id = ?2
                 ORDER BY v.id DESC"
            ))?;
            let mut rows = statement.query(params![kind.as_str(), record_id])?;
            let mut versions = Vec::new();
            while let Some(row) = rows.next()? {
                versions.push(version_from_row(row)?);
            }
            Ok(versions)
        })
    }

    /// One earlier version with its content.
    pub fn version(&self, id: i64) -> Result<Version, Error> {
        read(&self.connection, id)
    }

    /// Make an earlier version's title, body and status current again. This is an ordinary
    /// edit, so the content it replaces becomes a version too. Trash is left as it is:
    /// restoring from the trash stays its own explicit action.
    pub fn restore_version(&mut self, id: i64) -> Result<(), Error> {
        let version = read(&self.connection, id)?;
        match version.kind {
            RecordKind::Ticket => {
                let (reference, project): (String, Option<String>) = self.connection.query_row(
                    "SELECT reference, project_id FROM tickets WHERE id = ?1",
                    [&version.record_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?;
                // Duplicate needs its canonical ticket and is set by its own workflow.
                let status = version.status.filter(|status| *status != Status::Duplicate);
                // The version's own status while the Project still has it, else the
                // one of the same name, else the default of its kind.
                let project_status = match (status, &version.project_status) {
                    (Some(kind), Some(own)) => statuses::carried(
                        &self.connection,
                        Some(&own.id),
                        project.as_deref(),
                        kind,
                    )?,
                    (Some(kind), None) => {
                        statuses::default_of(&self.connection, project.as_deref(), kind)?
                    }
                    (None, _) => None,
                };
                let patch = TicketPatch {
                    title: version.title,
                    body: Some(version.body),
                    status,
                    project_status,
                    ..Default::default()
                };
                self.change_ticket(&reference, patch)?;
            }
            RecordKind::Document => {
                let patch = DocumentPatch {
                    title: Some(version.title),
                    body: Some(version.body),
                    summary: None,
                    expected_updated_at: None,
                };
                self.change_document(&version.record_id, patch)?;
            }
        }
        Ok(())
    }

    /// Remove versions replaced more than 30 days before `now` (the database clock when
    /// omitted) and return how many were removed. Current records are never touched.
    pub fn expire_versions(&mut self, now: Option<&str>) -> Result<usize, Error> {
        let now = crate::source::clock(&self.connection, now)?;
        Ok(self.connection.execute(
            "DELETE FROM record_versions WHERE replaced_at < ?1",
            [crate::events::cutoff(
                &self.connection,
                &now,
                RETENTION_DAYS,
            )?],
        )?)
    }
}
