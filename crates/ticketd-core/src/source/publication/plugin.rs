//! A repeat permit is bound to the original publication and consumed before
//! the program sees the second request. An unreadable or missing permit never
//! gives authority to create a fresh issue.

use rmcp::model::Tool;

use super::*;
use crate::source::plugin_tickets::PluginSource;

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
    let Some(tool) = program.creation_tool() else {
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
    let tool = program.creation_tool().ok_or_else(changed)?;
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
