//! Which Designs got a new current version, so that its pictures can be made before
//! anybody opens it (ADR 0080).

use rusqlite::{OptionalExtension, params};

use crate::{Error, Workspace};

/// A first sync brings every Design at once: only those that changed last are drawn.
pub const DESIGN_ARRIVALS: usize = 3;

impl Workspace {
    /// The Designs whose current version arrived after `mark`, the last first, at most
    /// [`DESIGN_ARRIVALS`], and the mark to ask with next time. Without a mark there
    /// is nothing new yet.
    pub fn design_arrivals(
        &self,
        mark: Option<i64>,
    ) -> Result<(i64, Vec<(String, String)>), Error> {
        let newest: Option<i64> = self
            .connection
            .prepare_cached("SELECT rowid FROM artifact_versions ORDER BY rowid DESC LIMIT 1")?
            .query_row([], |row| row.get(0))
            .optional()?;
        let newest = newest.unwrap_or_default();
        let Some(mark) = mark.filter(|mark| *mark < newest) else {
            return Ok((newest, Vec::new()));
        };
        // The join is kept in this order, so only the rows after the mark are read.
        let mut statement = self.connection.prepare_cached(
            "SELECT a.id, v.id FROM artifact_versions v
             CROSS JOIN artifacts a ON a.id = v.artifact_id AND a.current_version_id = v.id
             WHERE v.rowid > ?1 AND a.type = 'design'
             ORDER BY v.rowid DESC LIMIT ?2",
        )?;
        let arrived = statement
            .query_map(params![mark, DESIGN_ARRIVALS as i64], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?
            .collect::<Result<_, _>>()?;
        Ok((newest, arrived))
    }
}
