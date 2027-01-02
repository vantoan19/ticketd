//! Does a passed check still count, and what work is linked on a ticket.

use rusqlite::{Connection, params};

use crate::Error;

/// One version of the work linked on a ticket. The same link on another computer
/// has the same `key`; a newer version of it has another.
pub(crate) struct LinkedVersion {
    pub key: String,
    pub linked_at: String,
}

/// Every commit, branch and pull request change, File version and Artifact
/// version linked on the ticket.
pub(crate) fn linked_work(
    connection: &Connection,
    ticket_id: &str,
) -> Result<Vec<LinkedVersion>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT 'evidence:' || e.kind || ':' || e.value || ':' || json_array_length(e.versions),
                e.updated_at
           FROM evidence e
          WHERE e.ticket_id = ?1 AND e.kind IN ('commit', 'branch', 'pull_request')
         UNION
         SELECT 'file:' || r.attachment_id || '~' || r.id, COALESCE(r.saved_at, '')
           FROM ticket_attachments t
           JOIN attachment_revisions r ON r.attachment_id = t.attachment_id
          WHERE t.ticket_id = ?1
         UNION
         SELECT 'artifact:' || a.id || '~' || a.current_version_id,
                COALESCE(json_extract(v.origin, '$.created_at'), '')
           FROM artifact_references f
           JOIN artifacts a ON a.id = f.artifact_id
           JOIN artifact_versions v ON v.id = a.current_version_id
          WHERE f.owner_kind = 'ticket' AND f.owner_id = ?1
          ORDER BY 1",
    )?;
    let found = statement
        .query_map(params![ticket_id], |row| {
            Ok(LinkedVersion {
                key: row.get(0)?,
                linked_at: row.get(1)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(found)
}

/// Whether the check whose visit began at `visit_since` looked at all the work that
/// is linked now: nothing newer was linked since.
pub(crate) fn passed_check_counts(
    connection: &Connection,
    ticket_id: &str,
    visit_since: &str,
) -> Result<bool, Error> {
    Ok(linked_work(connection, ticket_id)?
        .iter()
        .all(|work| work.linked_at.as_str() <= visit_since))
}
