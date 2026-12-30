//! Groupings and their undo through Workspace sync (ADR 0058).
//!
//! An Artifact's sync file carries add-only facts about it: each confirmation that
//! grouped it, each undo of those confirmations, and each undo that deliberate work
//! overrode. Whether the Artifact is removed is never synced; every desktop derives it
//! from those facts and from what it holds:
//!
//! - an undo covers the confirmations its desktop knew, so one made elsewhere and not
//!   yet seen still holds the Artifact;
//! - work nobody undoing had seen overrides the undo for good, so taking the work back
//!   later removes nothing until a person undoes again.
//!
//! A removed Artifact keeps its sync record here. The record goes on taking part in sync,
//! so an old copy cannot bring the Artifact back, while later work can.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{State, changes, read_state};
use crate::{
    ArtifactMember, ArtifactVersion, Error, RecordOrigin, SyncKind, SyncPart, SyncPartKind,
    SyncRecord, SyncValue, artifact_links,
    format::{ChangeToken::Moves, Storage, Table, named::Migration},
    sync::{RecordKind, capture, merge::Conflict},
    sync_files::{is_guid, text},
};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "artifacts.grouping_sync",
        requires: &["artifacts.groupings", "artifacts.sync"],
        apply: |tx| {
            tx.execute_batch(
                "-- One confirmation undone. Add-only.
                CREATE TABLE artifact_grouping_undos (
                    id TEXT NOT NULL,
                    grouping_id TEXT NOT NULL,
                    artifact_id TEXT NOT NULL,
                    undone_at TEXT NOT NULL,
                    origin TEXT NOT NULL,
                    PRIMARY KEY (id)
                );
                -- An undo that deliberate work overrode. Add-only.
                CREATE TABLE artifact_grouping_keeps (
                    undo_id TEXT NOT NULL PRIMARY KEY,
                    grouping_id TEXT NOT NULL,
                    artifact_id TEXT NOT NULL
                );
                -- A removed Artifact's sync record, without the facts above.
                CREATE TABLE artifact_retired (
                    artifact_id TEXT NOT NULL PRIMARY KEY,
                    title TEXT NOT NULL,
                    record TEXT NOT NULL
                );",
            )?;
            for table in [
                "artifact_grouping_items",
                "artifact_grouping_undos",
                "artifact_grouping_keeps",
            ] {
                capture::capture_table(tx, table, RecordKind::Artifact, "artifact_id")?;
            }
            Ok(())
        },
        tables: &[
            Table::exported(
                "artifact_grouping_undos",
                "id, grouping_id, artifact_id, undone_at, origin",
                Moves,
            ),
            Table::exported(
                "artifact_grouping_keeps",
                "undo_id, grouping_id, artifact_id",
                Moves,
            ),
            Table::exported("artifact_retired", "artifact_id, title, record", Moves),
        ],
    }],
};

fn bad(reason: impl Into<String>) -> Error {
    Error::SyncFile(reason.into())
}

/// The same input gives the same GUID on every desktop.
fn derived_id(parts: &impl serde::Serialize) -> Result<String, Error> {
    let digest = Sha256::digest(serde_json::to_vec(parts)?);
    let mut bytes = [0; 16];
    for (byte, from) in bytes.iter_mut().zip(digest) {
        *byte = from;
    }
    Ok(uuid::Builder::from_random_bytes(bytes)
        .into_uuid()
        .to_string())
}

/// Name a grouped Artifact and its versions after what was grouped, so desktops that
/// confirm the same suggestion make one Artifact.
pub(super) fn identify(versions: &mut [ArtifactVersion]) -> Result<String, Error> {
    let content: Vec<_> = versions
        .iter()
        .map(|version| {
            let members: Vec<_> = version
                .members
                .iter()
                .map(|m| (&m.name, &m.role, &m.file_id, &m.sha256))
                .collect();
            (&version.primary, members)
        })
        .collect();
    let artifact_id = derived_id(&("artifact-grouping", content))?;
    let mut previous = None;
    for (index, version) in versions.iter_mut().enumerate() {
        version.id = derived_id(&("artifact-grouping-version", &artifact_id, index))?;
        version.predecessor_id.clone_from(&previous);
        version.starting_version_id.clone_from(&previous);
        previous = Some(version.id.clone());
    }
    Ok(artifact_id)
}

fn retired(connection: &Connection, id: &str) -> Result<Option<SyncRecord>, Error> {
    let record: Option<String> = connection
        .query_row(
            "SELECT record FROM artifact_retired WHERE artifact_id = ?1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(record
        .map(|record| serde_json::from_str(&record))
        .transpose()?)
}

fn retire(connection: &Connection, id: &str) -> Result<(), Error> {
    let Some(record) = crate::sync::artifacts::read_rows(connection, id)? else {
        return Ok(());
    };
    connection.execute(
        "INSERT OR REPLACE INTO artifact_retired(artifact_id, title, record) VALUES (?1, ?2, ?3)",
        params![
            id,
            text(&record.fields, "title").unwrap_or_default(),
            serde_json::to_string(&record)?
        ],
    )?;
    connection.execute("DELETE FROM artifacts WHERE id = ?1", [id])?;
    Ok(())
}

/// Put a removed Artifact back as it was. False when it was not removed.
pub(super) fn revive(connection: &Connection, id: &str) -> Result<bool, Error> {
    let Some(record) = retired(connection, id)? else {
        return Ok(false);
    };
    crate::sync::artifacts::apply_rows(connection, &record)?;
    connection.execute("DELETE FROM artifact_retired WHERE artifact_id = ?1", [id])?;
    Ok(true)
}

/// Each confirmation of the Artifact with the state it created.
fn confirmations(connection: &Connection, id: &str) -> Result<Vec<(String, State)>, Error> {
    let rows = connection
        .prepare(
            "SELECT grouping_id, created_state FROM artifact_grouping_items
             WHERE artifact_id = ?1 ORDER BY grouping_id",
        )?
        .query_map([id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(grouping, state)| Ok((grouping, serde_json::from_str(&state)?)))
        .collect()
}

/// Why removing the Artifact now would lose deliberate work: it differs from what every
/// confirmation created. The reason is about `grouping_id`'s.
pub(super) fn deliberate_work(
    connection: &Connection,
    id: &str,
    grouping_id: &str,
    now: &State,
) -> Result<Option<String>, Error> {
    let mut reason = None;
    for (grouping, created) in confirmations(connection, id)? {
        match changes(&created, now) {
            None => return Ok(None),
            Some(found) if grouping == grouping_id || reason.is_none() => reason = Some(found),
            Some(_) => {}
        }
    }
    Ok(reason)
}

/// Work on this computer that never syncs and that removing the Artifact would strand.
pub(super) fn work_here(
    connection: &Connection,
    id: &str,
    draft_pins: Option<&BTreeSet<(String, String)>>,
) -> Result<Option<String>, Error> {
    if crate::artifacts::attempts::is_being_written(connection, id)? {
        return Ok(Some("its next version is being written".to_owned()));
    }
    let owned;
    let pins = match draft_pins {
        Some(pins) => pins,
        None => {
            owned = artifact_links::draft_pins(connection)?;
            &owned
        }
    };
    Ok(pins
        .iter()
        .any(|(artifact, _)| artifact == id)
        .then(|| "a draft on this computer links to it".to_owned()))
}

/// Work that reaches a removed Artifact from outside its own record.
fn reached(connection: &Connection, id: &str, created: &[(String, State)]) -> Result<bool, Error> {
    let linked = artifact_links::references(connection, "artifact_id=?1", [id])?
        .into_iter()
        .any(|(_, reference)| {
            let key = (
                reference.owner.kind,
                reference.owner.id,
                reference.pinned_version_id,
                reference.via,
            );
            !created
                .iter()
                .any(|(_, state)| state.references.contains(&key))
        });
    let alternatives = connection
        .prepare("SELECT id FROM artifacts WHERE alternative_of_id = ?1")?
        .query_map([id], |row| row.get(0))?
        .collect::<Result<Vec<String>, _>>()?;
    let discussed = connection
        .prepare("SELECT id FROM discussions WHERE source_kind = 'artifact' AND source_id = ?1")?
        .query_map([id], |row| row.get(0))?
        .collect::<Result<Vec<String>, _>>()?
        .iter()
        .any(|discussion| {
            !created
                .iter()
                .any(|(_, state)| state.has_discussion(discussion))
        });
    Ok(linked
        || discussed
        || alternatives
            .iter()
            .any(|other| !created.iter().any(|(_, s)| s.alternatives.contains(other))))
}

/// Undos no work has overridden, as (id, grouping).
fn standing_undos(connection: &Connection, id: &str) -> Result<Vec<(String, String)>, Error> {
    Ok(connection
        .prepare(
            "SELECT id, grouping_id FROM artifact_grouping_undos
             WHERE artifact_id = ?1 AND id NOT IN (SELECT undo_id FROM artifact_grouping_keeps)",
        )?
        .query_map([id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?)
}

/// Record that the person undid every confirmation of the Artifact this desktop knows.
pub(super) fn record_undo(
    connection: &Connection,
    id: &str,
    undone_at: &str,
    origin: &RecordOrigin,
) -> Result<(), Error> {
    for (grouping, _) in confirmations(connection, id)? {
        connection.execute(
            "INSERT INTO artifact_grouping_undos(id, grouping_id, artifact_id, undone_at, origin)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                Uuid::new_v4().to_string(),
                grouping,
                id,
                undone_at,
                serde_json::to_string(origin)?
            ],
        )?;
    }
    Ok(())
}

/// Remove or bring back one Artifact according to the facts now held.
pub(super) fn reconcile(connection: &Connection, id: &str) -> Result<(), Error> {
    reconcile_with_draft_pins(connection, id, None)
}

pub(super) fn reconcile_with_draft_pins(
    connection: &Connection,
    id: &str,
    draft_pins: Option<&BTreeSet<(String, String)>>,
) -> Result<(), Error> {
    let confirmed = confirmations(connection, id)?;
    if confirmed.is_empty() {
        return Ok(());
    }
    let undos = standing_undos(connection, id)?;
    let held = confirmed
        .iter()
        .any(|(grouping, _)| !undos.iter().any(|(_, undone)| undone == grouping));
    let mut overridden = false;
    match read_state(connection, id)? {
        Some(now) if !held => {
            if confirmed
                .iter()
                .all(|(_, created)| changes(created, &now).is_some())
                || work_here(connection, id, draft_pins)?.is_some()
            {
                overridden = true;
            } else {
                retire(connection, id)?;
            }
        }
        Some(_) => {}
        None if held => {
            revive(connection, id)?;
        }
        None => {
            if reached(connection, id, &confirmed)? {
                overridden = revive(connection, id)?;
            }
        }
    }
    if overridden {
        for (undo, grouping) in &undos {
            connection.execute(
                "INSERT OR IGNORE INTO artifact_grouping_keeps(undo_id, grouping_id, artifact_id)
                 VALUES (?1, ?2, ?3)",
                params![undo, grouping, id],
            )?;
        }
        // Sync applies records without marking them; this fact is new here.
        capture::mark_dirty(connection, RecordKind::Artifact, id)?;
    }
    // What the list of groupings shows, derived and never synced.
    connection.execute(
        "UPDATE artifact_grouping_items SET undone_at = derived.undone_at
         FROM (SELECT i.grouping_id,
                      CASE WHEN EXISTS(SELECT 1 FROM artifact_retired r WHERE r.artifact_id = ?1)
                           THEN (SELECT min(u.undone_at) FROM artifact_grouping_undos u
                                 WHERE u.grouping_id = i.grouping_id AND u.artifact_id = ?1)
                      END AS undone_at
               FROM artifact_grouping_items i WHERE i.artifact_id = ?1) AS derived
         WHERE artifact_grouping_items.artifact_id = ?1
           AND artifact_grouping_items.grouping_id = derived.grouping_id
           AND artifact_grouping_items.undone_at IS NOT derived.undone_at",
        [id],
    )?;
    Ok(())
}

/// Work can arrive in another record's file, such as a link in a ticket's text, so every
/// undone Artifact is looked at again after records arrive.
pub(crate) fn reconcile_all(connection: &Connection) -> Result<(), Error> {
    let ids = connection
        .prepare_cached("SELECT DISTINCT artifact_id FROM artifact_grouping_undos")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<Vec<String>, _>>()?;
    if ids.is_empty() {
        return Ok(());
    }
    let draft_pins = artifact_links::draft_pins(connection)?;
    for id in ids {
        reconcile_with_draft_pins(connection, &id, Some(&draft_pins))?;
    }
    Ok(())
}

fn part(id: String, fields: Vec<(&str, String)>) -> SyncPart {
    SyncPart {
        kind: SyncPartKind::ArtifactGrouping,
        id,
        fields: fields
            .into_iter()
            .map(|(name, value)| (name.to_owned(), SyncValue::Text(value)))
            .collect(),
    }
}

fn created_at(origin: &str) -> Result<String, Error> {
    Ok(serde_json::from_str::<RecordOrigin>(origin)?.created_at)
}

fn facts(connection: &Connection, id: &str) -> Result<Vec<SyncPart>, Error> {
    let mut parts = Vec::new();
    let items = connection
        .prepare(
            "SELECT i.grouping_id, i.proposal_id, i.title, i.created_state, g.origin
             FROM artifact_grouping_items i JOIN artifact_groupings g ON g.id = i.grouping_id
             WHERE i.artifact_id = ?1",
        )?
        .query_map([id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (grouping, proposal, title, created, origin) in items {
        parts.push(part(
            derived_id(&("artifact-grouping-item", &grouping, id))?,
            vec![
                ("fact", "item".into()),
                ("grouping", grouping),
                ("proposal", proposal),
                ("title", title),
                ("created", created),
                ("created_at", created_at(&origin)?),
                ("origin", origin),
            ],
        ));
    }
    let undos = connection
        .prepare(
            "SELECT id, grouping_id, undone_at, origin FROM artifact_grouping_undos
             WHERE artifact_id = ?1",
        )?
        .query_map([id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (undo, grouping, undone_at, origin) in undos {
        parts.push(part(
            undo,
            vec![
                ("fact", "undo".into()),
                ("grouping", grouping),
                ("created_at", undone_at),
                ("origin", origin),
            ],
        ));
    }
    let keeps = connection
        .prepare(
            "SELECT k.undo_id, k.grouping_id, u.undone_at FROM artifact_grouping_keeps k
             JOIN artifact_grouping_undos u ON u.id = k.undo_id WHERE k.artifact_id = ?1",
        )?
        .query_map([id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (undo, grouping, undone_at) in keeps {
        // The same on every desktop that saw the work, so the two merge without review.
        parts.push(part(
            derived_id(&("artifact-grouping-kept", &undo))?,
            vec![
                ("fact", "kept".into()),
                ("grouping", grouping),
                ("undo", undo),
                ("created_at", undone_at),
            ],
        ));
    }
    Ok(parts)
}

/// The Artifact's sync record with its grouping facts, whether or not it is removed.
pub(crate) fn extend(
    connection: &Connection,
    id: &str,
    rows: Option<SyncRecord>,
) -> Result<Option<SyncRecord>, Error> {
    let record = match rows {
        Some(record) => Some(record),
        None => retired(connection, id)?,
    };
    let Some(mut record) = record else {
        return Ok(None);
    };
    record.parts.extend(facts(connection, id)?);
    record.parts.sort_by(|a, b| a.order().cmp(&b.order()));
    Ok(Some(record))
}

fn required<'a>(part: &'a SyncPart, name: &str) -> Result<&'a str, Error> {
    text(&part.fields, name).ok_or_else(|| bad(format!("a grouping section needs '{name}'")))
}

pub(crate) fn validate(part: &SyncPart) -> Result<(), Error> {
    if !is_guid(required(part, "grouping")?) {
        return Err(bad("a grouping section names no usable grouping"));
    }
    match required(part, "fact")? {
        "item" => {
            serde_json::from_str::<State>(required(part, "created")?)
                .map_err(|_| bad("what a grouping created is not readable"))?;
            required(part, "proposal")?;
            required(part, "title")?;
            required(part, "origin")?;
        }
        "undo" => {
            required(part, "created_at")?;
            required(part, "origin")?;
        }
        _ => {
            required(part, "undo")?;
        }
    }
    Ok(())
}

/// Take the facts of an applied record, then remove the Artifact if they say so.
pub(crate) fn apply(connection: &Connection, record: &SyncRecord) -> Result<(), Error> {
    let id = &record.id;
    connection.execute("DELETE FROM artifact_retired WHERE artifact_id = ?1", [id])?;
    for part in record
        .parts
        .iter()
        .filter(|part| part.kind == SyncPartKind::ArtifactGrouping)
    {
        let grouping = required(part, "grouping")?;
        match required(part, "fact")? {
            "item" => {
                connection.execute(
                    "INSERT OR IGNORE INTO artifact_groupings(id, origin) VALUES (?1, ?2)",
                    params![grouping, required(part, "origin")?],
                )?;
                connection.execute(
                    "INSERT OR IGNORE INTO artifact_grouping_items(grouping_id, artifact_id, proposal_id, title, created_state)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        grouping,
                        id,
                        required(part, "proposal")?,
                        required(part, "title")?,
                        required(part, "created")?
                    ],
                )?;
            }
            "undo" => {
                connection.execute(
                    "INSERT OR IGNORE INTO artifact_grouping_undos(id, grouping_id, artifact_id, undone_at, origin)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        part.id,
                        grouping,
                        id,
                        required(part, "created_at")?,
                        required(part, "origin")?
                    ],
                )?;
            }
            _ => {
                connection.execute(
                    "INSERT OR IGNORE INTO artifact_grouping_keeps(undo_id, grouping_id, artifact_id)
                     VALUES (?1, ?2, ?3)",
                    params![required(part, "undo")?, grouping, id],
                )?;
            }
        }
    }
    reconcile(connection, id)
}

/// A version already here that another desktop's same grouping also made: take the
/// record's copy, which is the one every desktop settles on.
pub(crate) fn adopt_twin(
    connection: &Connection,
    record: &SyncRecord,
    version: &ArtifactVersion,
) -> Result<(), Error> {
    if !grouped(record) {
        return Ok(());
    }
    let origin = serde_json::to_string(&version.origin)?;
    let changed = connection.execute(
        "UPDATE artifact_versions SET origin = ?2 WHERE id = ?1 AND origin IS NOT ?2",
        params![version.id, origin],
    )?;
    if changed == 1 {
        for (position, member) in version.members.iter().enumerate() {
            connection.execute(
                "UPDATE artifact_members SET revision_id = ?3, payload_id = ?4
                 WHERE version_id = ?1 AND position = ?2",
                params![version.id, position, member.revision_id, member.payload_id],
            )?;
        }
    }
    Ok(())
}

fn grouped(record: &SyncRecord) -> bool {
    record
        .parts
        .iter()
        .any(|part| part.kind == SyncPartKind::ArtifactGrouping)
}

/// When a record section or field was made, then its text, to order two copies.
fn age(origin: Option<&str>) -> (String, String) {
    let origin = origin.unwrap_or_default();
    (created_at(origin).unwrap_or_default(), origin.to_owned())
}

/// The same grouping confirmed on two desktops differs only in who made it and when.
/// Every desktop keeps the earlier one; there is nothing for a person to review.
pub(crate) fn merge_twins(
    local: &SyncRecord,
    remote: &SyncRecord,
    merged: &mut SyncRecord,
    conflicts: &mut Vec<Conflict>,
) {
    if local.kind != SyncKind::Artifact || !(grouped(local) || grouped(remote)) {
        return;
    }
    let earlier = |a: &BTreeMap<String, SyncValue>, b: &BTreeMap<String, SyncValue>| {
        age(text(b, "origin")) < age(text(a, "origin"))
    };
    if conflicts.iter().any(|conflict| conflict.field == "origin") {
        if earlier(&local.fields, &remote.fields)
            && let Some(origin) = remote.fields.get("origin")
        {
            merged.fields.insert("origin".into(), origin.clone());
        } else if let Some(origin) = local.fields.get("origin") {
            merged.fields.insert("origin".into(), origin.clone());
        }
        conflicts.retain(|conflict| conflict.field != "origin");
    }
    for kept in &mut merged.parts {
        if kept.kind != SyncPartKind::ArtifactVersion {
            continue;
        }
        let find = |record: &SyncRecord| record.parts.iter().find(|p| p.id == kept.id).cloned();
        let (Some(ours), Some(theirs)) = (find(local), find(remote)) else {
            continue;
        };
        if text(&ours.fields, "origin") == text(&theirs.fields, "origin") {
            continue;
        }
        let prefix = format!("{}:", kept.id);
        *kept = if earlier(&ours.fields, &theirs.fields) {
            theirs
        } else {
            ours
        };
        conflicts.retain(|conflict| !conflict.field.starts_with(&prefix));
    }
}

/// The title of a removed Artifact, which sync may still have to name.
pub(crate) fn title(connection: &Connection, id: &str) -> Result<String, Error> {
    Ok(connection.query_row(
        "SELECT title FROM artifacts WHERE id = ?1
         UNION ALL SELECT title FROM artifact_retired WHERE artifact_id = ?1",
        [id],
        |row| row.get(0),
    )?)
}

/// The members a removed Artifact's versions name: their payloads are stored like any
/// other, and one that this desktop can no longer offer holds nothing back.
pub(crate) fn removed_members(
    connection: &Connection,
    id: &str,
) -> Result<Vec<ArtifactMember>, Error> {
    let Some(record) = retired(connection, id)? else {
        return Ok(Vec::new());
    };
    let mut members = Vec::new();
    for version in record
        .parts
        .iter()
        .filter(|part| part.kind == SyncPartKind::ArtifactVersion)
    {
        members.extend(serde_json::from_str::<Vec<ArtifactMember>>(required(
            version, "members",
        )?)?);
    }
    Ok(members)
}
