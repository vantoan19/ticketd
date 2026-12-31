//! A repeat permit is bound to the original publication and consumed before
//! the program sees the second request. An unreadable or missing permit never
//! gives authority to create a fresh issue.

use rmcp::model::Tool;

use super::*;
use crate::source::plugin_tickets::{PluginSource, at_site};

pub(super) const MIGRATION: crate::format::named::Migration = crate::format::named::Migration {
    id: "source.program-publication-repeat",
    requires: &[],
    tables: &[],
    apply: |db| {
        crate::format::add_column_if_missing(
            db,
            "publication_connections",
            "repeat_binding",
            "TEXT",
        )
    },
};

pub(super) const RECOVERY_MIGRATION: crate::format::named::Migration =
    crate::format::named::Migration {
        id: "source.program-publication-recovery",
        requires: &["source.program-publication-destination"],
        apply: |db| {
            db.execute_batch(
                "CREATE TABLE program_publication_recovery (
                 attempt_id TEXT PRIMARY KEY REFERENCES publication_attempts(id) ON DELETE CASCADE,
                 fingerprint BLOB NOT NULL
             )",
            )?;
            Ok(())
        },
        tables: &[Table::omitted(
            "program_publication_recovery",
            "Original plugin sign-in identity is device-local",
            crate::format::ChangeToken::Unchanged,
        )],
    };

pub(in crate::source) fn forget_program_recovery(db: &Connection) -> Result<(), Error> {
    if crate::backup::table_exists(db, "program_publication_recovery")? {
        db.execute("DELETE FROM program_publication_recovery", [])?;
    }
    Ok(())
}

pub(in crate::source) fn retain_program_recovery(
    restored: &mut Connection,
    current: &Connection,
) -> Result<(), Error> {
    if !crate::backup::table_exists(current, "program_publication_recovery")? {
        return Ok(());
    }
    let mut statement = current.prepare(
        "SELECT r.attempt_id, r.fingerprint, a.provider, a.destination, a.destination_partition,
                a.started_at, a.title, a.body
         FROM program_publication_recovery r JOIN publication_attempts a ON a.id = r.attempt_id",
    )?;
    let mut rows = statement.query([])?;
    if let Some(mut row) = rows.next()? {
        if !crate::backup::table_exists(restored, "program_publication_recovery")? {
            let version = restored.pragma_query_value(None, "user_version", |row| row.get(0))?;
            crate::workspace_storage::SCHEMA.migrate(restored, version)?;
        }
        loop {
            let values = (0..8)
                .map(|index| row.get::<_, rusqlite::types::Value>(index))
                .collect::<Result<Vec<_>, _>>()?;
            restored.execute(
                "INSERT OR IGNORE INTO program_publication_recovery (attempt_id, fingerprint)
                 SELECT id, ?2 FROM publication_attempts WHERE id = ?1 AND provider = ?3
                    AND destination = ?4 AND destination_partition = ?5 AND started_at = ?6
                    AND title = ?7 AND body = ?8",
                rusqlite::params_from_iter(values),
            )?;
            let Some(next) = rows.next()? else {
                break;
            };
            row = next;
        }
    }
    Ok(())
}

fn recovery_fingerprint(
    program: &PluginSource,
    source: &ConfiguredSource,
) -> Result<[u8; 32], Error> {
    let identity = serde_json::to_vec(&(
        &program.plugin,
        &program.server.name,
        program.recovery_server,
        program.plain(&source.saved.config),
        &source.account_key,
    ))?;
    Ok(Sha256::digest(identity).into())
}

pub(super) fn record_recovery(
    db: &Connection,
    program: &PluginSource,
    source: &ConfiguredSource,
    attempt: &str,
) -> Result<(), Error> {
    if !source.account_key.is_empty() {
        db.execute(
            "INSERT INTO program_publication_recovery (attempt_id, fingerprint) VALUES (?1, ?2)",
            params![attempt, recovery_fingerprint(program, source)?],
        )?;
    }
    Ok(())
}

pub(super) struct RecoveryBinding {
    fingerprint: Vec<u8>,
    destination_partition: String,
}

pub(super) fn recovery_binding(
    db: &Connection,
    attempt: &str,
) -> Result<Option<RecoveryBinding>, Error> {
    Ok(db
        .query_row(
            "SELECT r.fingerprint, a.destination_partition FROM program_publication_recovery r
         JOIN publication_attempts a ON a.id = r.attempt_id WHERE r.attempt_id = ?1",
            [attempt],
            |row| {
                Ok(RecoveryBinding {
                    fingerprint: row.get(0)?,
                    destination_partition: row.get(1)?,
                })
            },
        )
        .optional()?)
}

pub(super) fn recovery_source(
    engine: &Engine,
    attempt: &PublicationAttempt,
    binding: &RecoveryBinding,
    candidates: impl IntoIterator<Item = ConfiguredSource>,
) -> Result<Option<ConfiguredSource>, Error> {
    let Some(program) = engine.plugin_source(&attempt.provider) else {
        return Ok(None);
    };
    let mut matched = None;
    for source in candidates {
        if source.saved.provider == attempt.provider
            && source.credential_binding.as_ref().is_some_and(|binding| {
                binding.matches_plugin(&program.plugin, &program.sign_in_target)
            })
            && at_site(&source.site, &attempt.destination) == binding.destination_partition
            && recovery_fingerprint(program, &source)?.as_slice() == binding.fingerprint.as_slice()
        {
            if matched.is_some() {
                return Ok(None);
            }
            matched = Some(source);
        }
    }
    Ok(matched)
}

fn repeat_binding(
    program: &PluginSource,
    tool: &Tool,
    source: &ConfiguredSource,
    request: &PublishRequest,
    origin: &str,
) -> Result<Option<String>, Error> {
    if tool
        .annotations
        .as_ref()
        .and_then(|hints| hints.idempotent_hint)
        != Some(true)
    {
        return Ok(None);
    }
    let input = serde_json::to_vec(&(
        &program.revision,
        program.generation,
        &program.server.name,
        &source.saved.id,
        &source.revision,
        &source.site,
        &source.account_key,
        &source.credentials,
        request,
        tool,
        origin,
    ))?;
    Ok(Some(format!("{:x}", Sha256::digest(input))))
}

fn same_request(attempt: &PublicationAttempt, request: &PublishRequest) -> bool {
    attempt.state == AttemptState::Unresolved
        && attempt.issue.is_none()
        && attempt.destination == request.destination
        && attempt.title == request.title
        && attempt.body == request.body
}

pub(super) fn may_repeat(
    db: &Connection,
    engine: &Engine,
    source: &ConfiguredSource,
    attempt: &PublicationAttempt,
    request: &PublishRequest,
    origin: &str,
) -> Result<bool, Error> {
    let Some(program) = engine.plugin_source(&source.saved.provider) else {
        return Ok(false);
    };
    if attempt.issue.is_some()
        || attempt
            .failure
            .as_ref()
            .is_some_and(|failure| failure.code == super::CONFIRMED_REPLY_WITHHELD)
        || !same_request(attempt, request)
        || attempt.provider != source.saved.provider
    {
        return Ok(false);
    }
    let Some(tool) = program.creation_tool(&source.saved.id, &source.saved.config) else {
        return Ok(false);
    };
    let binding = repeat_binding(program, &tool, source, request, origin)?;
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM publication_connections
          WHERE attempt_id = ?1 AND connection_id = ?2 AND repeat_binding = ?3)",
        params![attempt.id, source.saved.id, binding],
        |row| row.get(0),
    )?)
}

pub(super) fn reserve(
    db: &Connection,
    program: &PluginSource,
    started: &Started,
    now: &str,
    repeat: bool,
    origin: &str,
) -> Result<Tool, Error> {
    let changed = || PublicationError::ChangedSincePreview {
        reference: started.reference.clone(),
    };
    let tool = program
        .creation_tool(&started.source.saved.id, &started.source.saved.config)
        .ok_or_else(changed)?;
    let binding = repeat_binding(program, &tool, &started.source, &started.request, origin)?;
    if repeat {
        if db.execute(
            "UPDATE publication_connections SET repeat_binding = NULL
             WHERE attempt_id = ?1 AND connection_id = ?2 AND repeat_binding = ?3",
            params![started.attempt_id, started.source.saved.id, binding],
        )? != 1 || db.execute(
            "UPDATE publication_attempts SET status = 'in_flight', updated_at = ?2,
                lease_expires_at = strftime('%Y-%m-%dT%H:%M:%fZ', ?2, ?3)
             WHERE id = ?1 AND external_id IS NULL AND
                (status = 'unresolved' OR (status = 'in_flight' AND julianday(lease_expires_at) <= julianday(?2)))",
            params![started.attempt_id, now, format!("+{LEASE_SECONDS} seconds")],
        )? != 1 {
            return Err(changed().into());
        }
    } else {
        db.execute(
            "UPDATE publication_connections SET repeat_binding = ?2 WHERE attempt_id = ?1",
            params![started.attempt_id, binding],
        )?;
    }
    Ok(tool)
}
