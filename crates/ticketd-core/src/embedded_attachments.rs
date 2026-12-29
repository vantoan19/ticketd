use crate::format::{ChangeToken::Moves, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[
    Table::omitted(
        "attachment_workspace",
        "the identity of this installation's attachment storage, not content",
        Moves,
    ),
    Table::omitted(
        "embedded_attachments",
        "an index derived from the files linked in Markdown",
        Moves,
    ),
]);

use std::collections::{BTreeMap, BTreeSet};

use pulldown_cmark::{Event, Options, Parser, Tag};
use rusqlite::{Connection, params};
use uuid::Uuid;

use crate::{Attachment, AttachmentRevision, Error, Workspace, attachment_revisions};

pub(crate) fn attachment_reference(target: &str) -> (&str, Option<&str>) {
    target
        .split_once('~')
        .map_or((target, None), |(id, version)| (id, Some(version)))
}

pub(crate) fn migrate(tx: &Connection) -> Result<(), Error> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS attachment_workspace (singleton INTEGER PRIMARY KEY CHECK(singleton=1), id TEXT NOT NULL UNIQUE);
         CREATE TABLE IF NOT EXISTS embedded_attachments (source_id TEXT NOT NULL, uri TEXT NOT NULL, attachment_id TEXT REFERENCES attachments(id), PRIMARY KEY(source_id, uri));
         CREATE INDEX IF NOT EXISTS embedded_attachments_by_attachment ON embedded_attachments(attachment_id, source_id);
         CREATE TRIGGER IF NOT EXISTS embedded_activity_delete AFTER DELETE ON activities BEGIN DELETE FROM embedded_attachments WHERE source_id=OLD.id; END;",
    )?;
    tx.execute(
        "INSERT OR IGNORE INTO attachment_workspace VALUES (1, ?1)",
        [Uuid::new_v4().to_string()],
    )?;
    let mut statement = tx.prepare("SELECT id, body FROM tickets UNION ALL SELECT id, body FROM documents UNION ALL SELECT id, brief FROM activities")?;
    let content = statement
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    drop(statement);
    for (id, body) in content {
        index(tx, &id, &body)?;
    }
    Ok(())
}

pub(crate) fn workspace_id(tx: &Connection) -> Result<String, Error> {
    Ok(tx
        .prepare_cached("SELECT id FROM attachment_workspace WHERE singleton=1")?
        .query_row([], |r| r.get(0))?)
}

fn uri_prefix(tx: &Connection) -> Result<String, Error> {
    Ok(format!("ticketd://attachment/{}/", workspace_id(tx)?))
}

/// Assigns a fresh Workspace attachment identifier when cloning an empty Workspace template.
pub(crate) fn renew_workspace_id(tx: &Connection) -> Result<(), Error> {
    tx.execute(
        "UPDATE attachment_workspace SET id = ?1 WHERE singleton = 1",
        [Uuid::new_v4().to_string()],
    )?;
    Ok(())
}

/// All Markdown destinations, including image and reference-style syntax, but never code.
pub(crate) fn destinations(markdown: &str) -> BTreeSet<String> {
    if !markdown.contains("ticketd") && !markdown.contains('&') {
        return BTreeSet::new();
    }
    destinations_in_order(markdown).collect()
}

pub(crate) fn destinations_in_order(markdown: &str) -> impl Iterator<Item = String> + '_ {
    let parser = (markdown.contains("ticketd") || markdown.contains('&')).then(|| {
        Parser::new_ext(
            markdown,
            Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS,
        )
    });
    parser
        .into_iter()
        .flatten()
        .filter_map(|event| match event {
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. })
                if dest_url.starts_with("ticketd://attachment/") =>
            {
                Some(dest_url.to_string())
            }
            _ => None,
        })
}

/// Called inside the same transaction as every canonical body/brief write.
pub(crate) fn index(tx: &Connection, source_id: &str, markdown: &str) -> Result<(), Error> {
    index_content(tx, source_id, markdown, true)
}

/// Source-authoritative text must remain readable even when its file links cannot resolve.
pub(crate) fn index_external(
    tx: &Connection,
    source_id: &str,
    markdown: &str,
) -> Result<(), Error> {
    index_content(tx, source_id, markdown, false)
}

fn scan_links(
    markdown: &str,
    want_attachments: bool,
    want_artifacts: bool,
) -> (BTreeSet<String>, Vec<String>) {
    let mut attachments = BTreeSet::new();
    let mut artifacts = Vec::new();
    if !want_attachments && !want_artifacts {
        return (attachments, artifacts);
    }
    for event in Parser::new_ext(
        markdown,
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS,
    ) {
        if let Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) = event {
            if want_attachments && dest_url.starts_with("ticketd://attachment/") {
                attachments.insert(dest_url.into_string());
            } else if want_artifacts && dest_url.starts_with("ticketd://artifact/") {
                artifacts.push(dest_url.into_string());
            }
        }
    }
    (attachments, artifacts)
}

fn index_content(
    tx: &Connection,
    source_id: &str,
    markdown: &str,
    validate_new: bool,
) -> Result<(), Error> {
    // Earlier migrations rebuild mention indexes before attachment tables exist.
    let previous = match tx
        .prepare_cached("SELECT uri, attachment_id FROM embedded_attachments WHERE source_id=?1")
    {
        Ok(mut stmt) => stmt
            .query_map([source_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
            })?
            .collect::<Result<BTreeMap<_, _>, _>>()?,
        Err(
            rusqlite::Error::SqlInputError {
                msg: ref message, ..
            }
            | rusqlite::Error::SqliteFailure(_, Some(ref message)),
        ) if message.contains("no such table") => {
            return Ok(());
        }
        Err(error) => return Err(error.into()),
    };
    // Per CommonMark §2.4, backslash escapes only apply to ASCII punctuation, so
    // `ticketd` cannot be formed by escaping without already appearing literally
    // (or via an HTML entity starting with `&`).
    let want_attachments = markdown.contains("ticketd") || markdown.contains('&');
    let want_artifacts = markdown.contains("ticketd://artifact/");
    let (next, artifact_urls) = scan_links(markdown, want_attachments, want_artifacts);
    crate::artifact_links::index_urls(tx, source_id, &artifact_urls, validate_new)?;
    if previous.is_empty() && next.is_empty() {
        return Ok(());
    }
    let prefix = uri_prefix(tx)?;
    for uri in &next {
        let id = uri.strip_prefix(&prefix);
        if let Some(target) = id.filter(|_| validate_new && !previous.contains_key(uri)) {
            let (id, version) = attachment_reference(target);
            let file = crate::attachments::read_attachment(tx, id)?;
            let file = match version {
                Some(version) => {
                    attachment_revisions::kept_revision(tx, &file, version)?.snapshot(file)
                }
                None => file,
            };
            crate::attachments::validate_attachment_reference(tx, &file)?;
            crate::attachment_cleanup::restore_reference(tx, id)?;
        }
    }
    // Retain the order in which unchanged links were added. A removed link gets a
    // new row when it is added again.
    let mut delete = None;
    for uri in previous.keys() {
        if !next.contains(uri) {
            let stmt = match delete.as_mut() {
                Some(stmt) => stmt,
                None => delete.insert(tx.prepare_cached(
                    "DELETE FROM embedded_attachments WHERE source_id=?1 AND uri=?2",
                )?),
            };
            stmt.execute(params![source_id, uri])?;
        }
    }
    let mut upsert = None;
    for uri in next {
        let id = uri
            .strip_prefix(&prefix)
            .map(|target| attachment_reference(target).0);
        if previous
            .get(&uri)
            .is_some_and(|existing| existing.as_deref() == id)
        {
            continue;
        }
        let stmt = match upsert.as_mut() {
            Some(stmt) => stmt,
            None => upsert.insert(tx.prepare_cached(
                "INSERT INTO embedded_attachments(source_id, uri, attachment_id)
                 VALUES (?1, ?2, (SELECT id FROM attachments WHERE id=?3))
                 ON CONFLICT(source_id, uri) DO UPDATE SET attachment_id=excluded.attachment_id
                 WHERE embedded_attachments.attachment_id IS NOT excluded.attachment_id",
            )?),
        };
        stmt.execute(params![source_id, uri, id])?;
    }
    Ok(())
}

impl Workspace {
    /// Namespaces local capture recovery without exposing the database path.
    pub fn attachment_workspace_id(&self) -> Result<String, Error> {
        workspace_id(&self.connection)
    }

    /// A stable identity that never embeds a filesystem path or provider URL.
    pub fn attachment_uri(&self, id: &str) -> Result<String, Error> {
        let file = self.attachment(id)?;
        crate::attachments::validate_attachment_reference(&self.connection, &file)?;
        Ok(format!("{}{id}", uri_prefix(&self.connection)?))
    }

    /// The exact immutable payload of a kept version in this Workspace.
    pub fn attachment_version_uri(&self, id: &str, version: &str) -> Result<String, Error> {
        let file = self.attachment(id)?;
        let kept = attachment_revisions::kept_revision(&self.connection, &file, version)?;
        crate::attachments::validate_attachment_reference(&self.connection, &kept.snapshot(file))?;
        Ok(format!("{}{id}~{version}", uri_prefix(&self.connection)?))
    }

    /// Foreign workspace URIs never resolve against this workspace's file IDs.
    pub fn resolve_attachment_uri(&self, uri: &str) -> Result<Attachment, Error> {
        Ok(self.resolve_attachment_reference(uri)?.0)
    }

    pub fn resolve_attachment_reference(
        &self,
        uri: &str,
    ) -> Result<(Attachment, Option<AttachmentRevision>), Error> {
        let prefix = uri_prefix(&self.connection)?;
        let id = uri.strip_prefix(&prefix).ok_or_else(|| {
            Error::Attachment(
                "this link belongs to another workspace; open it in its owning workspace".into(),
            )
        })?;
        let (id, version) = attachment_reference(id);
        let file = self.attachment(id)?;
        if let Some(version) = version {
            let kept = attachment_revisions::kept_revision(&self.connection, &file, version)?;
            return Ok((kept.snapshot(file), Some(kept.entry)));
        }
        Ok((file, None))
    }

    /// Derived inline uses only; excludes direct associations and linked Documents.
    pub fn embedded_attachments(&self, source_id: &str) -> Result<Vec<Attachment>, Error> {
        self.read(|_| {
            let mut statement = self.connection.prepare_cached(&format!(
                "SELECT {}
                 FROM (SELECT DISTINCT attachment_id FROM embedded_attachments
                       WHERE source_id = ?1 AND attachment_id IS NOT NULL) e
                 JOIN attachments a ON a.id = e.attachment_id
                 ORDER BY a.id",
                crate::attachments::ATTACHMENT_COLUMNS
            ))?;
            Ok(statement
                .query_map([source_id], crate::attachments::attachment_row)?
                .collect::<Result<Vec<_>, _>>()?)
        })
    }

    /// Preserve unresolved foreign links for inspection without pretending they resolve.
    pub fn embedded_attachment_uris(&self, source_id: &str) -> Result<Vec<String>, Error> {
        let mut statement = self.connection.prepare_cached(
            "SELECT uri FROM embedded_attachments WHERE source_id=?1 ORDER BY uri",
        )?;
        Ok(statement
            .query_map([source_id], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?)
    }
}
