//! Does a passed check still count, where the move itself recorded nothing it saw.

use rusqlite::{Connection, params};

use crate::Error;

/// Whether the check whose visit began at `visit_since` looked at all the work that
/// is linked now: no commit, branch, pull request change, File version or Artifact
/// version was linked since.
pub(crate) fn passed_check_counts(
    connection: &Connection,
    ticket_id: &str,
    visit_since: &str,
) -> Result<bool, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT e.updated_at
           FROM evidence e
          WHERE e.ticket_id = ?1 AND e.kind IN ('commit', 'branch', 'pull_request')
         UNION ALL
         SELECT COALESCE(r.saved_at, '')
           FROM ticket_attachments t
           JOIN attachment_revisions r ON r.attachment_id = t.attachment_id
          WHERE t.ticket_id = ?1
         UNION ALL
         SELECT COALESCE(json_extract(v.origin, '$.created_at'), '')
           FROM artifact_references f
           JOIN artifacts a ON a.id = f.artifact_id
           JOIN artifact_versions v ON v.id = a.current_version_id
          WHERE f.owner_kind = 'ticket' AND f.owner_id = ?1",
    )?;
    let mut rows = statement.query(params![ticket_id])?;
    while let Some(row) = rows.next()? {
        if row.get::<_, String>(0)?.as_str() > visit_since {
            return Ok(false);
        }
    }
    Ok(true)
}
