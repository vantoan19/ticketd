//! Artifacts through Workspace sync: one file per Artifact holding its versions, and the
//! exact member payloads each version names.
//!
//! A payload is stored before any file that names it, under its own payload ID, so later
//! saves, coalescing and expiry of the File never change what a version opens.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs::{self, File},
    io::{Cursor, Read},
};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{
    SyncNoticeKind,
    engine::{notify, touch},
    remote::{RemoteError, RemoteFile, RemoteKey, RemoteKind, RemoteStorage, digest},
    ticket_tags,
};
use crate::sync_files::{MissingTarget, is_guid, text};
use crate::{
    ArtifactMember, ArtifactVersion, Error, RecordOrigin, SyncKind, SyncPart, SyncPartKind,
    SyncRecord, SyncValue, Workspace, artifact_heads, artifacts, attachment_revisions, attachments,
};
use artifacts::grouping;

fn bad(reason: impl Into<String>) -> Error {
    Error::SyncFile(reason.into())
}

fn field(fields: &mut BTreeMap<String, SyncValue>, name: &str, value: impl Into<String>) {
    fields.insert(name.into(), SyncValue::Text(value.into()));
}

fn version_part(version: &ArtifactVersion, kept_aside: bool) -> Result<SyncPart, Error> {
    let mut fields = BTreeMap::new();
    field(&mut fields, "number", version.number.to_string());
    if let Some(predecessor) = &version.predecessor_id {
        field(&mut fields, "predecessor", predecessor);
    }
    for (name, id) in [
        ("starting_version", &version.starting_version_id),
        ("restored_from", &version.restored_from_id),
    ] {
        if let Some(id) = id {
            field(&mut fields, name, id);
        }
    }
    if kept_aside {
        fields.insert("kept_aside".into(), SyncValue::Flag(true));
    }
    if let Some(note) = &version.note {
        field(&mut fields, "note", note);
    }
    field(&mut fields, "created_at", &version.origin.created_at);
    field(&mut fields, "primary", &version.primary);
    field(
        &mut fields,
        "origin",
        serde_json::to_string(&version.origin)?,
    );
    field(
        &mut fields,
        "members",
        serde_json::to_string(&version.members)?,
    );
    Ok(SyncPart {
        kind: SyncPartKind::ArtifactVersion,
        id: version.id.clone(),
        fields,
    })
}

/// One explicit link to the Artifact, as an item of the file's `links` set. Links written
/// in Markdown travel with that text instead.
#[derive(Serialize, Deserialize)]
struct Link {
    owner_kind: String,
    owner_id: String,
    /// Empty follows current.
    version_id: String,
    origin: Option<String>,
}

const OWNER_KINDS: [&str; 7] = [
    "ticket",
    "plan",
    "document",
    "activity",
    "plan_update",
    "evidence",
    "plan_evidence",
];

/// The links a record holds, one per owner and version. Desktops that linked the same
/// thing apart all keep the same one.
fn links(fields: &BTreeMap<String, SyncValue>) -> Result<Vec<Link>, Error> {
    let Some(SyncValue::Set(items)) = fields.get("links") else {
        return Ok(Vec::new());
    };
    let mut links = BTreeMap::new();
    for item in items {
        let link: Link = serde_json::from_str(item).map_err(|_| bad("a link is not readable"))?;
        if !OWNER_KINDS.contains(&link.owner_kind.as_str()) || !is_guid(&link.owner_id) {
            return Err(bad("a link names no usable owner"));
        }
        links
            .entry((
                link.owner_kind.clone(),
                link.owner_id.clone(),
                link.version_id.clone(),
            ))
            .or_insert(link);
    }
    Ok(links.into_values().collect())
}

fn replace_links(
    connection: &Connection,
    artifact_id: &str,
    fields: &BTreeMap<String, SyncValue>,
) -> Result<(), Error> {
    let wanted = links(fields)?;
    let wanted_keys: HashSet<(&str, &str, &str)> = wanted
        .iter()
        .map(|link| {
            (
                link.owner_kind.as_str(),
                link.owner_id.as_str(),
                link.version_id.as_str(),
            )
        })
        .collect();
    let held = held_links(connection, artifact_id)?;
    let mut delete_statement = None;
    for link in &held {
        if !wanted_keys.contains(&(
            link.owner_kind.as_str(),
            link.owner_id.as_str(),
            link.version_id.as_str(),
        )) {
            let statement = match &mut delete_statement {
                Some(statement) => statement,
                None => delete_statement.insert(connection.prepare_cached(
                    "DELETE FROM artifact_references WHERE via = 'link' AND artifact_id = ?1
                         AND owner_kind = ?2 AND owner_id = ?3 AND version_id = ?4",
                )?),
            };
            statement.execute(params![
                artifact_id,
                link.owner_kind,
                link.owner_id,
                link.version_id
            ])?;
        }
    }
    drop(delete_statement);
    if !wanted.is_empty() {
        let mut insert_statement = connection.prepare_cached(
            "INSERT INTO artifact_references(owner_kind, owner_id, artifact_id, version_id, via, origin)
             VALUES (?1, ?2, ?3, ?4, 'link', ?5)
             ON CONFLICT(owner_kind, owner_id, artifact_id, version_id, via)
             DO UPDATE SET origin = excluded.origin WHERE origin IS NOT excluded.origin",
        )?;
        for link in wanted {
            insert_statement.execute(params![
                link.owner_kind,
                link.owner_id,
                artifact_id,
                link.version_id,
                link.origin
            ])?;
        }
    }
    Ok(())
}

fn held_links(connection: &Connection, artifact_id: &str) -> Result<Vec<Link>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT owner_kind, owner_id, version_id, origin FROM artifact_references
         WHERE via = 'link' AND artifact_id = ?1",
    )?;
    Ok(statement
        .query_map([artifact_id], |row| {
            Ok(Link {
                owner_kind: row.get(0)?,
                owner_id: row.get(1)?,
                version_id: row.get(2)?,
                origin: row.get(3)?,
            })
        })?
        .collect::<Result<_, _>>()?)
}

fn required<'a>(part: &'a SyncPart, name: &str) -> Result<&'a str, Error> {
    text(&part.fields, name).ok_or_else(|| bad(format!("a version needs '{name}'")))
}

/// The version a section describes, refusing anything that could name a path outside
/// this Workspace's File storage.
fn version(part: &SyncPart) -> Result<ArtifactVersion, Error> {
    let members: Vec<ArtifactMember> = serde_json::from_str(required(part, "members")?)
        .map_err(|_| bad("a version's members are not readable"))?;
    let origin: RecordOrigin = serde_json::from_str(required(part, "origin")?)
        .map_err(|_| bad("a version's origin is not readable"))?;
    let primary = required(part, "primary")?.to_owned();
    let mut names = HashSet::new();
    for member in &members {
        let safe = is_guid(&member.file_id)
            && is_guid(&member.payload_id)
            && is_guid(&member.revision_id)
            && attachments::valid_filename(&member.filename)
            && attachments::valid_filename(&member.name)
            && names.insert(member.name.to_lowercase())
            && i64::try_from(member.size_bytes).is_ok()
            && member.sha256.len() == 64
            && member.sha256.bytes().all(|byte| byte.is_ascii_hexdigit());
        if !safe {
            return Err(bad("a version names an unusable member"));
        }
    }
    if !members.iter().any(|member| member.name == primary) {
        return Err(bad("a version's primary is not one of its members"));
    }
    Ok(ArtifactVersion {
        id: part.id.clone(),
        number: required(part, "number")?
            .parse()
            .map_err(|_| bad("a version number is not a number"))?,
        predecessor_id: text(&part.fields, "predecessor").map(str::to_owned),
        starting_version_id: text(&part.fields, "starting_version").map(str::to_owned),
        restored_from_id: text(&part.fields, "restored_from").map(str::to_owned),
        note: text(&part.fields, "note").map(str::to_owned),
        origin,
        primary,
        members,
    })
}

fn versions(record: &SyncRecord) -> Result<Vec<ArtifactVersion>, Error> {
    record
        .parts
        .iter()
        .filter(|part| part.kind == SyncPartKind::ArtifactVersion)
        .map(version)
        .collect()
}

fn acceptance_parts(record: &SyncRecord) -> impl Iterator<Item = &SyncPart> {
    record
        .parts
        .iter()
        .filter(|part| part.kind == SyncPartKind::ArtifactAcceptance)
}

fn choice_parts(record: &SyncRecord) -> impl Iterator<Item = &SyncPart> {
    record
        .parts
        .iter()
        .filter(|part| part.kind == SyncPartKind::ArtifactChoice)
}

fn set(part: &SyncPart, name: &str) -> BTreeSet<String> {
    match part.fields.get(name) {
        Some(SyncValue::Set(items)) => items.clone(),
        _ => BTreeSet::new(),
    }
}

fn release_parts(record: &SyncRecord) -> impl Iterator<Item = &SyncPart> {
    record
        .parts
        .iter()
        .filter(|part| part.kind == SyncPartKind::ArtifactRelease)
}

/// The versions with every predecessor before the versions that follow it.
fn ordered(versions: Vec<ArtifactVersion>) -> Result<Vec<ArtifactVersion>, Error> {
    let total = versions.len();
    let mut slots: Vec<Option<ArtifactVersion>> = versions.into_iter().map(Some).collect();
    let mut wave: Vec<usize> = Vec::new();
    let mut children: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, slot) in slots.iter().enumerate() {
        if let Some(version) = slot {
            match &version.predecessor_id {
                None => wave.push(index),
                Some(predecessor) => {
                    children.entry(predecessor.clone()).or_default().push(index);
                }
            }
        }
    }
    let mut ordered = Vec::with_capacity(total);
    while !wave.is_empty() {
        let mut next_wave = Vec::new();
        for index in wave {
            if let Some(version) = slots[index].take() {
                if let Some(dependents) = children.remove(&version.id) {
                    next_wave.extend(dependents);
                }
                ordered.push(version);
            }
        }
        if next_wave.len() > 1 {
            next_wave.sort_unstable();
        }
        wave = next_wave;
    }
    if ordered.len() != total {
        return Err(bad("a version follows one that the file does not hold"));
    }
    Ok(ordered)
}

pub(crate) fn validate(record: &SyncRecord) -> Result<(), Error> {
    let versions = ordered(versions(record)?)?;
    if versions.is_empty() {
        return Err(bad("an Artifact needs a version"));
    }
    links(&record.fields)?;
    for part in &record.parts {
        if part.kind == SyncPartKind::ArtifactGrouping {
            grouping::sync::validate(part)?;
        }
    }
    let ids: HashSet<&String> = versions.iter().map(|version| &version.id).collect();
    for part in choice_parts(record) {
        let (chosen, contenders) = (
            required(part, "chosen")?.to_owned(),
            set(part, "contenders"),
        );
        if !contenders.contains(&chosen) || !contenders.iter().all(|id| ids.contains(id)) {
            return Err(bad("a choice names a version that the file does not hold"));
        }
    }
    for part in acceptance_parts(record) {
        let version = required(part, "version")?;
        if !ids.iter().any(|id| id.as_str() == version) {
            return Err(bad(
                "an acceptance names a version that the file does not hold",
            ));
        }
    }
    for part in release_parts(record) {
        let version = required(part, "version")?;
        if !ids.iter().any(|id| id.as_str() == version) {
            return Err(bad("a release names a version that the file does not hold"));
        }
    }
    Ok(())
}

fn strings(connection: &Connection, sql: &str, id: &str) -> Result<Vec<String>, Error> {
    let mut statement = connection.prepare_cached(sql)?;
    Ok(statement
        .query_map([id], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

/// One Artifact as its sync file's fields, or `None` when the Workspace does not hold it.
pub(crate) fn read(connection: &Connection, id: &str) -> Result<Option<SyncRecord>, Error> {
    let rows = read_rows(connection, id)?;
    grouping::sync::extend(connection, id, rows)
}

/// The record of the Artifact the library holds, without its grouping facts.
pub(crate) fn read_rows(connection: &Connection, id: &str) -> Result<Option<SyncRecord>, Error> {
    let Some((title, summary, artifact_type, origin, alternative_of, archived, favorite)) =
        connection
            .prepare_cached(
                "SELECT title, summary, type, origin, alternative_of_id, archived,
                    EXISTS(SELECT 1 FROM artifact_favorites WHERE artifact_id = ?1)
             FROM artifacts WHERE id = ?1",
            )?
            .query_row([id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, bool>(5)?,
                    row.get::<_, bool>(6)?,
                ))
            })
            .optional()?
    else {
        return Ok(None);
    };
    let mut fields = BTreeMap::new();
    field(&mut fields, "title", title);
    if let Some(summary) = summary {
        field(&mut fields, "summary", summary);
    }
    field(&mut fields, "type", artifact_type);
    field(&mut fields, "origin", origin);
    if let Some(alternative_of) = alternative_of {
        field(&mut fields, "alternative_of", alternative_of);
    }
    // Always present: a file read back has both, and a missing one would look like an edit.
    for (name, set) in [("archived", archived), ("favorite", favorite)] {
        fields.insert(name.into(), SyncValue::Flag(set));
    }
    let tags: BTreeSet<String> = strings(
        connection,
        "SELECT tag_name FROM artifact_tags WHERE artifact_id = ?1",
        id,
    )?
    .into_iter()
    .collect();
    if !tags.is_empty() {
        fields.insert("tags".into(), SyncValue::Set(tags));
    }
    let linked = held_links(connection, id)?
        .iter()
        .map(serde_json::to_string)
        .collect::<Result<BTreeSet<_>, _>>()?;
    if !linked.is_empty() {
        fields.insert("links".into(), SyncValue::Set(linked));
    }
    let aside: HashSet<String> = strings(
        connection,
        "SELECT version_id FROM artifact_kept_aside WHERE artifact_id = ?1",
        id,
    )?
    .into_iter()
    .collect();
    let mut parts = artifacts::read_all_versions(connection, id)?
        .into_iter()
        .map(|version| {
            let kept_aside = aside.contains(&version.id);
            version_part(&version, kept_aside)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut statement = connection.prepare_cached(
        "SELECT id, chosen_id, contenders, seen, origin FROM artifact_choices
         WHERE artifact_id = ?1",
    )?;
    let choices = statement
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
    for (choice, chosen, contenders, seen, origin) in choices {
        let mut fields = BTreeMap::new();
        field(&mut fields, "chosen", chosen);
        fields.insert(
            "contenders".into(),
            SyncValue::Set(serde_json::from_str(&contenders)?),
        );
        let seen: BTreeSet<String> = serde_json::from_str(&seen)?;
        if !seen.is_empty() {
            fields.insert("seen".into(), SyncValue::Set(seen));
        }
        let made: RecordOrigin = serde_json::from_str(&origin)?;
        field(&mut fields, "created_at", made.created_at);
        field(&mut fields, "origin", origin);
        parts.push(SyncPart {
            kind: SyncPartKind::ArtifactChoice,
            id: choice,
            fields,
        });
    }
    let mut statement = connection.prepare_cached(
        "SELECT a.id, a.version_id, a.origin FROM artifact_acceptances a
         JOIN artifact_versions v ON v.id = a.version_id WHERE v.artifact_id = ?1",
    )?;
    let acceptances = statement
        .query_map([id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (acceptance, version, origin) in acceptances {
        let mut fields = BTreeMap::new();
        field(&mut fields, "version", version);
        let made: RecordOrigin = serde_json::from_str(&origin)?;
        field(&mut fields, "created_at", made.created_at);
        field(&mut fields, "origin", origin);
        parts.push(SyncPart {
            kind: SyncPartKind::ArtifactAcceptance,
            id: acceptance,
            fields,
        });
    }
    let mut statement = connection.prepare_cached(
        "SELECT id, version_id, origin FROM artifact_releases WHERE artifact_id = ?1",
    )?;
    let releases = statement
        .query_map([id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (release, version, origin) in releases {
        let mut fields = BTreeMap::new();
        field(&mut fields, "version", version);
        let made: RecordOrigin = serde_json::from_str(&origin)?;
        field(&mut fields, "created_at", made.created_at);
        field(&mut fields, "origin", origin);
        parts.push(SyncPart {
            kind: SyncPartKind::ArtifactRelease,
            id: release,
            fields,
        });
    }
    parts.sort_by(|a, b| a.order().cmp(&b.order()));
    Ok(Some(SyncRecord {
        kind: SyncKind::Artifact,
        id: id.to_owned(),
        fields,
        parts,
    }))
}

/// Add what the record holds that the Workspace does not. Versions are immutable, so
/// one already here is left as it is, and none is ever removed: only the undo of a
/// grouping removes an Artifact. A version cannot be kept without its Files, so while one
/// has yet to arrive nothing is applied and the whole record waits for it.
pub(crate) fn apply(
    connection: &Connection,
    record: &SyncRecord,
) -> Result<Vec<MissingTarget>, Error> {
    let parsed_versions = versions(record)?;
    let released = release_parts(record)
        .map(|part| required(part, "version"))
        .collect::<Result<HashSet<_>, _>>()?;
    let missing = missing_files_for(connection, &parsed_versions, &released)?;
    if missing.is_empty() {
        apply_rows_with(connection, record, parsed_versions, &released)?;
        grouping::sync::apply(connection, record)?;
    }
    Ok(missing)
}

/// The Files its versions name that are not known here. A released version records its own.
fn missing_files_for(
    connection: &Connection,
    parsed_versions: &[ArtifactVersion],
    released: &HashSet<&str>,
) -> Result<Vec<MissingTarget>, Error> {
    let mut needed = BTreeSet::new();
    for version in parsed_versions {
        if released.contains(version.id.as_str()) {
            continue;
        }
        for member in &version.members {
            needed.insert(member.file_id.as_str());
        }
    }
    if needed.is_empty() {
        return Ok(Vec::new());
    }
    let missing: Vec<String> = if needed.len() == 1 {
        let Some(&id) = needed.iter().next() else {
            return Ok(Vec::new());
        };
        let exists: bool = connection
            .prepare_cached("SELECT EXISTS(SELECT 1 FROM attachments WHERE id = ?1)")?
            .query_row([id], |row| row.get(0))?;
        if exists {
            Vec::new()
        } else {
            vec![id.to_owned()]
        }
    } else {
        let ids: Vec<&str> = needed.into_iter().collect();
        let mut statement = connection.prepare_cached(
            "SELECT ids.value FROM json_each(?1) AS ids
             WHERE NOT EXISTS (SELECT 1 FROM attachments WHERE id = ids.value)",
        )?;
        statement
            .query_map([serde_json::to_string(&ids)?], |row| row.get(0))?
            .collect::<Result<Vec<_>, _>>()?
    };
    Ok(missing
        .into_iter()
        .map(|id| MissingTarget {
            field: "attachment".into(),
            id,
        })
        .collect())
}

pub(crate) fn apply_rows(connection: &Connection, record: &SyncRecord) -> Result<(), Error> {
    let parsed_versions = versions(record)?;
    let released = release_parts(record)
        .map(|part| required(part, "version"))
        .collect::<Result<HashSet<_>, _>>()?;
    apply_rows_with(connection, record, parsed_versions, &released)
}

fn apply_rows_with(
    connection: &Connection,
    record: &SyncRecord,
    parsed_versions: Vec<ArtifactVersion>,
    released: &HashSet<&str>,
) -> Result<(), Error> {
    let versions = ordered(parsed_versions)?;
    let get = |name| text(&record.fields, name);
    let root = versions
        .first()
        .ok_or_else(|| bad("an Artifact needs a version"))?;
    connection
        .prepare_cached(
            "INSERT INTO artifacts(id, title, summary, type, origin, current_version_id, alternative_of_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET title = excluded.title, summary = excluded.summary,
                 type = excluded.type, origin = excluded.origin,
                 alternative_of_id = excluded.alternative_of_id
             WHERE title IS NOT excluded.title OR summary IS NOT excluded.summary
                 OR type IS NOT excluded.type OR origin IS NOT excluded.origin
                 OR alternative_of_id IS NOT excluded.alternative_of_id",
        )?
        .execute(params![
            record.id,
            get("title"),
            get("summary"),
            get("type"),
            get("origin"),
            root.id,
            get("alternative_of")
        ])?;
    let flag = |name| record.fields.get(name) == Some(&SyncValue::Flag(true));
    connection
        .prepare_cached("UPDATE artifacts SET archived = ?2 WHERE id = ?1 AND archived IS NOT ?2")?
        .execute(params![record.id, flag("archived")])?;
    connection
        .prepare_cached(if flag("favorite") {
            "INSERT OR IGNORE INTO artifact_favorites(artifact_id) VALUES (?1)"
        } else {
            "DELETE FROM artifact_favorites WHERE artifact_id = ?1"
        })?
        .execute([&record.id])?;
    replace_tags(connection, &record.id, &record.fields)?;
    replace_links(connection, &record.id, &record.fields)?;
    let mut existing_owners: HashMap<String, String> = if versions.len() == 1 {
        let mut owners = HashMap::with_capacity(1);
        if let Some(owner) = connection
            .prepare_cached("SELECT artifact_id FROM artifact_versions WHERE id = ?1")?
            .query_row([&versions[0].id], |row| row.get::<_, String>(0))
            .optional()?
        {
            owners.insert(versions[0].id.clone(), owner);
        }
        owners
    } else {
        let version_ids: Vec<&str> = versions.iter().map(|version| version.id.as_str()).collect();
        let mut statement = connection.prepare_cached(
            "SELECT v.id, v.artifact_id FROM json_each(?1) ids
             JOIN artifact_versions v ON v.id = ids.value",
        )?;
        statement
            .query_map([serde_json::to_string(&version_ids)?], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<HashMap<_, _>, _>>()?
    };
    for version in &versions {
        if released.contains(version.id.as_str()) {
            for member in &version.members {
                record_purged_file(connection, member)?;
            }
        }
        match existing_owners.remove(&version.id) {
            None => {
                artifacts::insert_version(connection, &record.id, version)?;
                await_payloads(connection, version)?;
            }
            Some(owner) if owner == record.id => {
                grouping::sync::adopt_twin(connection, record, version)?;
            }
            Some(_) => return Err(bad("a version already belongs to another Artifact")),
        }
    }
    let mut kept_aside_stmt = None;
    for part in &record.parts {
        if part.kind == SyncPartKind::ArtifactVersion
            && part.fields.get("kept_aside") == Some(&SyncValue::Flag(true))
        {
            let statement = match &mut kept_aside_stmt {
                Some(statement) => statement,
                None => kept_aside_stmt.insert(connection.prepare_cached(
                    "INSERT OR IGNORE INTO artifact_kept_aside(version_id, artifact_id)
                     VALUES (?1, ?2)",
                )?),
            };
            statement.execute(params![part.id, record.id])?;
        }
    }
    drop(kept_aside_stmt);
    let mut choice_stmt = None;
    for part in choice_parts(record) {
        let statement = match &mut choice_stmt {
            Some(statement) => statement,
            None => choice_stmt.insert(connection.prepare_cached(
                "INSERT OR IGNORE INTO artifact_choices(id, artifact_id, chosen_id, contenders, seen, origin)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?),
        };
        statement.execute(params![
            part.id,
            record.id,
            required(part, "chosen")?,
            serde_json::to_string(&set(part, "contenders"))?,
            serde_json::to_string(&set(part, "seen"))?,
            required(part, "origin")?
        ])?;
    }
    drop(choice_stmt);
    // Every version is in place by now. Two acceptances of one version are both kept.
    let mut acceptance_stmt = None;
    for part in acceptance_parts(record) {
        let statement = match &mut acceptance_stmt {
            Some(statement) => statement,
            None => acceptance_stmt.insert(connection.prepare_cached(
                "INSERT OR IGNORE INTO artifact_acceptances(id, version_id, origin) VALUES (?1, ?2, ?3)",
            )?),
        };
        statement.execute(params![
            part.id,
            required(part, "version")?,
            required(part, "origin")?
        ])?;
    }
    drop(acceptance_stmt);
    // A release is only ever added, so a desktop that still holds the version cannot
    // undo one.
    let mut release_stmt = None;
    for part in release_parts(record) {
        let statement = match &mut release_stmt {
            Some(statement) => statement,
            None => release_stmt.insert(connection.prepare_cached(
                "INSERT OR IGNORE INTO artifact_releases(id, artifact_id, version_id, origin)
                 VALUES (?1, ?2, ?3, ?4)",
            )?),
        };
        statement.execute(params![
            part.id,
            record.id,
            required(part, "version")?,
            required(part, "origin")?
        ])?;
    }
    drop(release_stmt);
    artifact_heads::settle(connection, &record.id)
}

/// Remember that these contents have yet to reach this desktop, until
/// [`Workspace::settle_awaited_payloads`] finds them stored.
fn await_payloads(connection: &Connection, version: &ArtifactVersion) -> Result<(), Error> {
    if version.members.is_empty() {
        return Ok(());
    }
    let mut statement = connection.prepare_cached(
        "INSERT OR IGNORE INTO artifact_awaited_payloads(payload_id, attachment_id, filename)
         VALUES (?1, ?2, ?3)",
    )?;
    for member in &version.members {
        statement.execute(params![member.payload_id, member.file_id, member.filename])?;
    }
    Ok(())
}

/// A released version's File can have been purged before it ever reached sync storage.
/// The version still needs a File to name, so it is recorded as what it is: purged.
fn record_purged_file(connection: &Connection, member: &ArtifactMember) -> Result<(), Error> {
    connection
        .prepare_cached(
            "INSERT INTO attachments(id, display_name, original_filename, size_bytes, kind, locator, quarantined, purge_state)
             VALUES (?1, ?2, ?2, ?3, 'local_snapshot', ?4, 1, 'purged')
             ON CONFLICT(id) DO NOTHING",
        )?
        .execute(params![
            member.file_id,
            member.filename,
            member.size_bytes,
            artifacts::locator(&member.file_id, &member.file_id, &member.filename)
        ])?;
    Ok(())
}

/// The merged record holds the tags this Artifact should have.
fn replace_tags(
    connection: &Connection,
    artifact_id: &str,
    fields: &BTreeMap<String, SyncValue>,
) -> Result<(), Error> {
    let wanted = match fields.get("tags") {
        Some(SyncValue::Set(tags)) => tags.clone(),
        _ => BTreeSet::new(),
    };
    let held: HashSet<String> = strings(
        connection,
        "SELECT tag_name FROM artifact_tags WHERE artifact_id = ?1",
        artifact_id,
    )?
    .into_iter()
    .collect();
    let mut delete_stmt = None;
    for tag in &held {
        if !wanted.contains(tag) {
            let statement = match &mut delete_stmt {
                Some(statement) => statement,
                None => delete_stmt.insert(connection.prepare_cached(
                    "DELETE FROM artifact_tags WHERE artifact_id = ?1 AND tag_name = ?2",
                )?),
            };
            statement.execute(params![artifact_id, tag])?;
        }
    }
    drop(delete_stmt);
    let mut insert_stmt = None;
    for tag in wanted {
        if held.contains(&tag) {
            continue;
        }
        ticket_tags::ensure_name(connection, &tag)?;
        let statement = match &mut insert_stmt {
            Some(statement) => statement,
            None => insert_stmt.insert(connection.prepare_cached(
                "INSERT OR IGNORE INTO artifact_tags(artifact_id, tag_name) VALUES (?1, ?2)",
            )?),
        };
        statement.execute(params![artifact_id, tag])?;
    }
    Ok(())
}

/// The payloads the storage is known to hold.
pub(crate) struct StoredPayloads {
    published_files: BTreeSet<String>,
    ids: BTreeSet<String>,
    /// Whether all raw files were listed. A run's own listing leaves them out where it can.
    complete: bool,
}

impl StoredPayloads {
    fn add(&mut self, listing: &[RemoteFile]) {
        self.ids.extend(
            listing
                .iter()
                .filter(|file| file.key.kind == RemoteKind::Attachment)
                .map(|file| file.key.id.clone()),
        );
    }
}

/// The payloads that the shared manifest and the run's listing name.
pub(crate) fn stored_payloads(
    workspace: &Workspace,
    listing: &[RemoteFile],
) -> Result<StoredPayloads, Error> {
    let (published_files, ids) = workspace.published_attachments()?;
    let mut stored = StoredPayloads {
        published_files,
        ids,
        complete: false,
    };
    stored.add(listing);
    Ok(stored)
}

/// Build [`StoredPayloads`] directly from an already-parsed run manifest without re-reading SQLite.
pub(super) fn stored_payloads_from_manifest(
    manifest: &super::attachments::Manifest,
    listing: &[RemoteFile],
) -> StoredPayloads {
    let (published_files, ids) = super::attachments::published_from_manifest(manifest);
    let mut stored = StoredPayloads {
        published_files,
        ids,
        complete: false,
    };
    stored.add(listing);
    stored
}

/// Names the notice that a version's stored contents could not be fetched.
fn skipped_cause(payload_id: &str) -> String {
    format!("artifact-download:{payload_id}")
}

/// Every member of every version of an Artifact that is still kept.
fn members(
    connection: &Connection,
    artifact_id: Option<&str>,
) -> Result<Vec<ArtifactMember>, Error> {
    let mut statement = connection.prepare_cached(concat!(
        "SELECT DISTINCT m.attachment_id, m.payload_id, m.filename, m.size_bytes, m.sha256
         FROM artifact_members m JOIN artifact_versions v ON v.id = m.version_id
         WHERE (?1 IS NULL OR v.artifact_id = ?1) AND v.id NOT IN (",
        artifacts::release::released_versions!(),
        ")"
    ))?;
    Ok(statement
        .query_map([artifact_id], |row| {
            Ok(ArtifactMember {
                name: String::new(),
                role: String::new(),
                revision_id: String::new(),
                file_id: row.get(0)?,
                payload_id: row.get(1)?,
                filename: row.get(2)?,
                size_bytes: row.get(3)?,
                sha256: row.get(4)?,
            })
        })?
        .collect::<Result<_, _>>()?)
}

/// Store every payload the Artifact's versions name that the storage does not hold.
/// False when one cannot be offered from here: the file naming it then waits.
pub(crate) fn upload_payloads(
    workspace: &Workspace,
    remote: &dyn RemoteStorage,
    folder: &str,
    artifact_id: &str,
    stored: &mut StoredPayloads,
) -> Result<bool, Error> {
    let root = workspace.attachment_directory()?;
    let mut complete = true;
    let mut wanted = members(&workspace.connection, Some(artifact_id))?;
    let removed = grouping::sync::removed_members(&workspace.connection, artifact_id)?;
    let held = removed.is_empty();
    wanted.extend(removed);
    let mut seen = HashSet::new();
    let mut missing = Vec::new();
    for member in wanted {
        // Another desktop lists an Artifact's members by the Files the manifest names.
        if !stored.published_files.contains(&member.file_id) {
            complete = false;
            continue;
        }
        if stored.ids.contains(&member.payload_id) || !seen.insert(member.payload_id.clone()) {
            continue;
        }
        missing.push(member);
    }
    enum UploadOutcome {
        Uploaded,
        MissingLocal,
    }
    const IN_MEMORY_UPLOAD_LIMIT: u64 = 16 * 1024 * 1024;
    let upload_one = |member: &ArtifactMember| -> Result<UploadOutcome, Error> {
        let path = root.join(artifacts::locator(
            &member.file_id,
            &member.payload_id,
            &member.filename,
        ));
        let Ok(mut file) = File::open(&path) else {
            return Ok(UploadOutcome::MissingLocal);
        };
        let Ok(metadata) = file.metadata() else {
            return Ok(UploadOutcome::MissingLocal);
        };
        if metadata.len() != member.size_bytes {
            return Ok(UploadOutcome::MissingLocal);
        }
        let key = RemoteKey::new(RemoteKind::Attachment, &member.payload_id);
        let precomputed = Some((member.sha256.as_str(), member.size_bytes));
        let mut computed = None;
        let result = if member.size_bytes <= IN_MEMORY_UPLOAD_LIMIT {
            let mut body = Vec::with_capacity(member.size_bytes as usize);
            if (&mut file)
                .take(IN_MEMORY_UPLOAD_LIMIT + 1)
                .read_to_end(&mut body)
                .is_err()
                || body.len() as u64 != member.size_bytes
            {
                return Ok(UploadOutcome::MissingLocal);
            }
            let hash: String = Sha256::digest(&body)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            if hash != member.sha256 {
                return Ok(UploadOutcome::MissingLocal);
            }
            let mut cursor = Cursor::new(body);
            remote.write_with_digest(
                folder,
                &key,
                &member.filename,
                None,
                &mut cursor,
                precomputed,
                &mut computed,
            )
        } else {
            if digest(&mut file).ok().as_ref() != Some(&(member.sha256.clone(), member.size_bytes))
            {
                return Ok(UploadOutcome::MissingLocal);
            }
            remote.write_with_digest(
                folder,
                &key,
                &member.filename,
                None,
                &mut file,
                precomputed,
                &mut computed,
            )
        };
        match result {
            // Already there, from an interrupted run or another desktop.
            Ok(_) | Err(RemoteError::PreconditionFailed { current: Some(_) }) => {
                Ok(UploadOutcome::Uploaded)
            }
            Err(error) => Err(error.into()),
        }
    };
    let outcomes: Vec<Option<Result<UploadOutcome, Error>>> = if missing.len() <= 1 {
        missing
            .iter()
            .map(|member| Some(upload_one(member)))
            .collect()
    } else {
        const MAX_WORKERS: usize = 4;
        type PayloadUploadSlot = std::sync::Mutex<Option<Result<UploadOutcome, Error>>>;
        let workers = missing.len().min(MAX_WORKERS);
        let next = std::sync::atomic::AtomicUsize::new(0);
        let failed = std::sync::atomic::AtomicBool::new(false);
        let results: Vec<PayloadUploadSlot> = (0..missing.len())
            .map(|_| std::sync::Mutex::new(None))
            .collect();
        let run_worker = || {
            loop {
                if failed.load(std::sync::atomic::Ordering::Acquire) {
                    break;
                }
                let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(member) = missing.get(index) else {
                    break;
                };
                let outcome = upload_one(member);
                if outcome.is_err() {
                    failed.store(true, std::sync::atomic::Ordering::Release);
                }
                *results[index]
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(outcome);
            }
        };
        std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(workers.saturating_sub(1));
            for _ in 1..workers {
                handles.push(scope.spawn(run_worker));
            }
            run_worker();
            for handle in handles {
                if handle.join().is_err() {
                    return Err(Error::Sync(
                        "An artifact payload upload worker stopped unexpectedly.".into(),
                    ));
                }
            }
            Ok::<_, Error>(())
        })?;
        results
            .into_iter()
            .map(|slot| {
                slot.into_inner()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
            })
            .collect()
    };
    for (member, outcome) in missing.into_iter().zip(outcomes) {
        let Some(outcome) = outcome else {
            break;
        };
        match outcome? {
            UploadOutcome::Uploaded => {
                stored.ids.insert(member.payload_id);
            }
            UploadOutcome::MissingLocal => {
                // Before it counts as missing, every raw file is listed, once a run.
                if !stored.complete {
                    stored.add(&remote.list(folder)?);
                    stored.complete = true;
                }
                if stored.ids.contains(&member.payload_id) {
                    continue;
                }
                notify(
                    &workspace.connection,
                    &format!("artifact-payload:{artifact_id}:{}", member.payload_id),
                    &SyncNoticeKind::UnreadableFile {
                        path: format!("artifacts/{}", member.filename),
                        reason: "its stored bytes are missing or changed on this desktop".into(),
                    },
                )?;
                complete = false;
            }
        }
    }
    Ok(complete || !held)
}

impl Workspace {
    /// Stop waiting for the contents that are stored here now, and take back the notices
    /// that they were skipped. From then on a backup needs them.
    pub(super) fn settle_awaited_payloads(&self) -> Result<(), Error> {
        let root = self.attachment_directory()?;
        let awaited = {
            let mut statement = self.connection.prepare_cached(
                "SELECT payload_id, attachment_id, filename FROM artifact_awaited_payloads",
            )?;
            statement
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?
        };
        let settled_awaited: Vec<String> = awaited
            .into_iter()
            .filter_map(|(payload_id, file_id, filename)| {
                root.join(artifacts::locator(&file_id, &payload_id, &filename))
                    .is_file()
                    .then_some(payload_id)
            })
            .collect();
        let reported = {
            let mut statement = self.connection.prepare_cached(
                "SELECT cause FROM sync_notices WHERE cause >= 'artifact-download:' AND cause < 'artifact-download;'",
            )?;
            statement
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        let mut settled_causes: Vec<String> = Vec::new();
        if !reported.is_empty() {
            let payload_ids: Vec<&str> = reported
                .iter()
                .filter_map(|cause| cause.strip_prefix("artifact-download:"))
                .collect();
            if !payload_ids.is_empty() {
                let mut statement = self.connection.prepare_cached(concat!(
                    "SELECT DISTINCT m.attachment_id, m.payload_id, m.filename
                     FROM json_each(?1) ids
                     JOIN artifact_members m ON m.payload_id = ids.value
                     JOIN artifact_versions v ON v.id = m.version_id
                     WHERE v.id NOT IN (",
                    artifacts::release::released_versions!(),
                    ")"
                ))?;
                let matched = statement
                    .query_map([serde_json::to_string(&payload_ids)?], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                        ))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                let mut seen = HashSet::new();
                for (file_id, payload_id, filename) in matched {
                    if root
                        .join(artifacts::locator(&file_id, &payload_id, &filename))
                        .is_file()
                        && seen.insert(payload_id.clone())
                    {
                        settled_causes.push(skipped_cause(&payload_id));
                    }
                }
            }
        }
        if settled_awaited.is_empty() && settled_causes.is_empty() {
            return Ok(());
        }
        crate::write_scope::run(&self.connection, |tx| {
            if !settled_awaited.is_empty() {
                let mut delete = tx.prepare_cached(
                    "DELETE FROM artifact_awaited_payloads WHERE payload_id = ?1",
                )?;
                for payload_id in &settled_awaited {
                    delete.execute([payload_id])?;
                }
            }
            if !settled_causes.is_empty() {
                let mut delete = tx.prepare_cached("DELETE FROM sync_notices WHERE cause = ?1")?;
                let mut deleted_any = false;
                for cause in &settled_causes {
                    deleted_any |= delete.execute([cause])? > 0;
                }
                drop(delete);
                if deleted_any {
                    touch(tx)?;
                }
            }
            Ok(())
        })
    }

    /// Fetch the member payloads this desktop is missing. One that is absent from the
    /// storage or fails its integrity check is reported and tried again by the next run.
    pub(super) fn download_artifact_payloads(
        &mut self,
        remote: &dyn RemoteStorage,
        folder: &str,
    ) -> Result<(), Error> {
        self.fetch_members(remote, folder, members(&self.connection, None)?)
    }

    /// Fetch one version's missing payloads now, to open it or to retry.
    pub fn download_artifact(
        &mut self,
        remote: &dyn RemoteStorage,
        id: &str,
        version: Option<&str>,
    ) -> Result<(), Error> {
        let folder: Option<String> =
            self.connection
                .query_row("SELECT folder FROM sync_state", [], |row| row.get(0))?;
        let folder = folder.ok_or_else(|| {
            Error::Sync("this Workspace is not connected to a sync folder".into())
        })?;
        let version = self.artifact(id, version)?.version;
        artifacts::release::ensure_retained(&self.connection, &version.id)?;
        self.fetch_members(remote, &folder, version.members)
    }

    fn fetch_members(
        &mut self,
        remote: &dyn RemoteStorage,
        folder: &str,
        wanted: Vec<ArtifactMember>,
    ) -> Result<(), Error> {
        let root = self.attachment_directory()?;
        let mut missing = BTreeMap::new();
        for member in wanted {
            let path = root.join(artifacts::locator(
                &member.file_id,
                &member.payload_id,
                &member.filename,
            ));
            if !path.is_file() {
                missing.insert(member.payload_id.clone(), member);
            }
        }
        if missing.is_empty() {
            return self.settle_awaited_payloads();
        }
        let listed: HashMap<_, _> = remote
            .list(folder)?
            .into_iter()
            .filter(|file| file.key.kind == RemoteKind::Attachment)
            .map(|file| (file.key.id, file.version))
            .collect();
        fs::create_dir_all(&root)?;
        enum MemberOutcome {
            Ready(tempfile::TempDir),
            Unavailable,
            Fatal(Error),
        }
        let download_one = |payload_id: &str,
                            member: &ArtifactMember,
                            version: Option<&str>|
         -> Result<MemberOutcome, Error> {
            let Some(version) = version else {
                return Ok(MemberOutcome::Unavailable);
            };
            let stage = tempfile::Builder::new()
                .prefix(".upload-")
                .tempdir_in(&root)?;
            let bytes = stage.path().join("bytes");
            fs::create_dir(&bytes)?;
            let staged = bytes.join(&member.filename);
            let key = RemoteKey::new(RemoteKind::Attachment, payload_id);
            let mut output = super::attachments::HashingWriter::new(File::create(&staged)?);
            match remote.download(folder, &key, version, &mut output) {
                Ok(()) => {
                    let (file, sha256, received) = output.finish()?;
                    drop(file);
                    if (sha256, received) == (member.sha256.clone(), member.size_bytes) {
                        Ok(MemberOutcome::Ready(stage))
                    } else {
                        Ok(MemberOutcome::Unavailable)
                    }
                }
                Err(RemoteError::NotFound | RemoteError::Other(_)) => {
                    Ok(MemberOutcome::Unavailable)
                }
                Err(error) => Ok(MemberOutcome::Fatal(error.into())),
            }
        };
        let missing: Vec<(String, ArtifactMember)> = missing.into_iter().collect();
        let mut first_fatal = None;
        for chunk in missing.chunks(16) {
            let outcomes: Vec<(&String, &ArtifactMember, Result<MemberOutcome, Error>)> =
                if chunk.len() == 1 {
                    let (payload_id, member) = &chunk[0];
                    let version = listed.get(payload_id).map(String::as_str);
                    vec![(
                        payload_id,
                        member,
                        download_one(payload_id, member, version),
                    )]
                } else {
                    let workers = 4.min(chunk.len());
                    let next = std::sync::atomic::AtomicUsize::new(0);
                    let stop = std::sync::atomic::AtomicBool::new(false);
                    let results = std::sync::Mutex::new(Vec::with_capacity(chunk.len()));
                    std::thread::scope(|scope| {
                        for _ in 0..workers {
                            let next = &next;
                            let stop = &stop;
                            let results = &results;
                            let listed = &listed;
                            scope.spawn(move || {
                                while !stop.load(std::sync::atomic::Ordering::Acquire) {
                                    let index =
                                        next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                    let Some((payload_id, member)) = chunk.get(index) else {
                                        break;
                                    };
                                    let version = listed.get(payload_id).map(String::as_str);
                                    let outcome = download_one(payload_id, member, version);
                                    if matches!(outcome, Ok(MemberOutcome::Fatal(_)) | Err(_)) {
                                        stop.store(true, std::sync::atomic::Ordering::Release);
                                    }
                                    results
                                        .lock()
                                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                                        .push((payload_id, member, outcome));
                                }
                            });
                        }
                    });
                    results.into_inner().unwrap_or_default()
                };
            let mut ready = Vec::new();
            for (payload_id, member, outcome) in outcomes {
                match outcome {
                    Ok(MemberOutcome::Ready(stage)) => ready.push((member, stage)),
                    Ok(MemberOutcome::Unavailable) => {
                        notify(
                            &self.connection,
                            &skipped_cause(payload_id),
                            &SyncNoticeKind::UnreadableFile {
                                path: format!("artifacts/{}", member.filename),
                                reason: "the version's stored contents could not be fetched".into(),
                            },
                        )?;
                    }
                    Ok(MemberOutcome::Fatal(error)) | Err(error) => {
                        first_fatal.get_or_insert(error);
                    }
                }
            }
            if !ready.is_empty() {
                for (_, stage) in &ready {
                    attachments::sync_directory(&stage.path().join("bytes"))?;
                    attachments::sync_directory(stage.path())?;
                }
                let _lock = attachments::lock_uploads(&root)?;
                let mut synced_root = false;
                let mut synced_targets = HashSet::new();
                for (member, stage) in ready {
                    let directory = root.join(attachment_revisions::payload_directory(
                        &member.file_id,
                        &member.payload_id,
                    ));
                    let target = directory.join("bytes");
                    let staged = stage.path().join("bytes").join(&member.filename);
                    if !directory.exists() {
                        fs::rename(stage.path(), &directory)?;
                        synced_root = true;
                    } else {
                        // The File's folder can already hold other names.
                        fs::create_dir_all(&target)?;
                        fs::rename(&staged, target.join(&member.filename))?;
                        synced_targets.insert(target);
                    }
                }
                if synced_root {
                    attachments::sync_directory(&root)?;
                }
                for target in synced_targets {
                    attachments::sync_directory(&target)?;
                }
                touch(&self.connection)?;
            }
            if let Some(error) = first_fatal {
                return Err(error);
            }
        }
        self.settle_awaited_payloads()
    }
}
