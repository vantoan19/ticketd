//! References from work to Artifacts.
//!
//! A reference either follows an Artifact's current version or pins one stable version ID.
//! Tickets, Plans and Documents follow current unless pinned. Activities and evidence
//! always cite an exact version. A reference belongs only to the record that made it: a
//! member ticket's reference is never its Plan's.
//!
//! References come from two places: an explicit link, and a
//! `ticketd://artifact/<workspace>/<artifact>[~<version>]` link written in a record's
//! Markdown. Raw File links (`ticketd://attachment/`) are a separate thing.
//!
//! A link that pins a version may name a place inside it, in one fragment: `#slide=3&id=258`
//! or `#sheet=Orders&range=D2:D4`. See [`ArtifactPlace`].

mod place;
pub(crate) use place::range as cell_range;

pub use place::ArtifactPlace;

use std::collections::{BTreeSet, HashMap, HashSet};

use pulldown_cmark::{Event, Options, Parser, Tag};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::{
    ArtifactType, Error, RecordOrigin, Workspace, artifacts, embedded_attachments,
    format::{ChangeToken::Moves, Storage, Table, named::Migration},
    provenance, read_scope, relationships, write_scope,
};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "artifacts.references",
        requires: &["artifacts.versions"],
        apply: |tx| {
            tx.execute_batch(
                "-- No foreign keys: synced or external text can name an Artifact that is not
                -- here. An empty version_id follows current.
                CREATE TABLE artifact_references (
                    owner_kind TEXT NOT NULL CHECK (owner_kind IN ('ticket','plan','document','activity','plan_update','evidence','plan_evidence')),
                    owner_id TEXT NOT NULL,
                    artifact_id TEXT NOT NULL,
                    version_id TEXT NOT NULL,
                    via TEXT NOT NULL CHECK (via IN ('link','text')),
                    origin TEXT,
                    PRIMARY KEY (owner_kind, owner_id, artifact_id, version_id, via)
                );
                CREATE INDEX artifact_references_by_artifact ON artifact_references(artifact_id);
                -- Submissions competing to be current. While an Artifact has rows here,
                -- following current offers them and picks none.
                CREATE TABLE artifact_contenders (
                    artifact_id TEXT NOT NULL REFERENCES artifacts(id) ON DELETE CASCADE,
                    version_id TEXT NOT NULL REFERENCES artifact_versions(id) ON DELETE CASCADE,
                    PRIMARY KEY (artifact_id, version_id)
                );",
            )?;
            Ok(())
        },
        tables: &[
            Table::exported(
                "artifact_references",
                "owner_kind, owner_id, artifact_id, version_id, via, origin",
                Moves,
            ),
            Table::exported("artifact_contenders", "artifact_id, version_id", Moves),
        ],
    }],
};

/// The record a reference is made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtifactOwner {
    /// A ticket reference.
    Ticket(String),
    Plan(String),
    Document(String),
    /// A ticket Activity or a Plan update.
    Activity(String),
    /// A ticket's or a Plan's evidence item.
    Evidence(String),
}

/// Which version an explicit link records.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ArtifactPin {
    /// Follow current from a ticket, Plan or Document; pin it from an Activity or evidence.
    #[default]
    Default,
    /// The version that is current now.
    Current,
    Version(String),
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactCandidate {
    pub version_id: String,
    pub number: u32,
}

/// What following a reference reaches.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ArtifactTarget {
    Version {
        version_id: String,
        number: u32,
    },
    /// Cleanup released this version: its identity remains, its contents do not.
    Released {
        version_id: String,
        number: u32,
    },
    /// Current is undecided. A person chooses; nothing picks one for them.
    Unresolved {
        candidates: Vec<ArtifactCandidate>,
    },
    /// This Workspace does not have the Artifact or the pinned version.
    Missing,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactResolution {
    pub artifact_id: String,
    /// The version the link pins; absent when it follows current.
    pub pinned_version_id: Option<String>,
    pub target: ArtifactTarget,
    /// The place inside the pinned version the link names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<ArtifactPlace>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactReferenceOwner {
    /// `ticket`, `plan`, `document`, `activity`, `plan_update`, `evidence` or
    /// `plan_evidence`.
    pub kind: String,
    pub id: String,
    /// The ticket reference, Plan ID or Document ID the owner is or belongs to.
    pub record: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactReference {
    pub owner: ArtifactReferenceOwner,
    /// `link` for an explicit link, `text` for one written in the owner's Markdown.
    pub via: String,
    pub pinned_version_id: Option<String>,
    pub uri: String,
    pub target: ArtifactTarget,
    /// Who made an explicit link.
    pub linked_by: Option<RecordOrigin>,
}

/// One Artifact an owner refers to, however many times.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkedArtifact {
    pub id: String,
    /// Absent, with `type` and `current_version_id`, when the Artifact is missing.
    pub title: Option<String>,
    #[serde(rename = "type")]
    pub artifact_type: Option<ArtifactType>,
    pub current_version_id: Option<String>,
    pub references: Vec<ArtifactReference>,
}

fn invalid(message: impl Into<String>) -> Error {
    Error::Artifact(message.into())
}

pub(crate) fn uri_prefix(tx: &Connection) -> Result<String, Error> {
    Ok(format!(
        "ticketd://artifact/{}/",
        embedded_attachments::workspace_id(tx)?
    ))
}

fn uri(prefix: &str, artifact_id: &str, version: Option<&str>) -> String {
    match version {
        Some(version) => format!("{prefix}{artifact_id}~{version}"),
        None => format!("{prefix}{artifact_id}"),
    }
}

pub(crate) fn split(target: &str) -> (&str, Option<&str>) {
    target
        .split_once('~')
        .map_or((target, None), |(id, version)| (id, Some(version)))
}

fn current_version(tx: &Connection, artifact_id: &str) -> Result<Option<String>, Error> {
    Ok(tx
        .query_row(
            "SELECT current_version_id FROM artifacts WHERE id=?1",
            [artifact_id],
            |row| row.get(0),
        )
        .optional()?)
}

pub(crate) fn version_number(
    tx: &Connection,
    artifact_id: &str,
    version_id: &str,
) -> Result<Option<u32>, Error> {
    Ok(tx
        .query_row(
            "SELECT number FROM artifact_versions WHERE artifact_id=?1 AND id=?2",
            [artifact_id, version_id],
            |row| row.get(0),
        )
        .optional()?)
}

pub(crate) fn resolve(
    tx: &Connection,
    artifact_id: &str,
    pinned: Option<&str>,
) -> Result<ArtifactTarget, Error> {
    let version_id = match pinned {
        Some(pinned) => pinned.to_owned(),
        None => {
            let candidates = tx
                .prepare_cached(
                    "SELECT v.id, v.number FROM artifact_contenders c
                     JOIN artifact_versions v ON v.id = c.version_id
                     WHERE c.artifact_id=?1 ORDER BY v.number, v.id",
                )?
                .query_map([artifact_id], |row| {
                    Ok(ArtifactCandidate {
                        version_id: row.get(0)?,
                        number: row.get(1)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            if !candidates.is_empty() {
                return Ok(ArtifactTarget::Unresolved { candidates });
            }
            let Some(current) = current_version(tx, artifact_id)? else {
                return Ok(ArtifactTarget::Missing);
            };
            current
        }
    };
    Ok(match version_number(tx, artifact_id, &version_id)? {
        Some(number) if artifacts::release::ensure_retained(tx, &version_id).is_err() => {
            ArtifactTarget::Released { version_id, number }
        }
        Some(number) => ArtifactTarget::Version { version_id, number },
        None => ArtifactTarget::Missing,
    })
}

/// The version ID that "current" means now, for a caller that wants to pin it.
fn pin_current(tx: &Connection, artifact_id: &str) -> Result<String, Error> {
    match resolve(tx, artifact_id, None)? {
        ArtifactTarget::Version { version_id, .. } => Ok(version_id),
        ArtifactTarget::Unresolved { candidates } => Err(invalid(format!(
            "the current version of {artifact_id} is unresolved; pin one of {}",
            candidates
                .iter()
                .map(|candidate| candidate.version_id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))),
        ArtifactTarget::Released { .. } | ArtifactTarget::Missing => Err(missing(artifact_id)),
    }
}

fn missing(artifact_id: &str) -> Error {
    invalid(format!(
        "'{artifact_id}' was not found; use artifact list to find an Artifact ID"
    ))
}

/// The Artifact must exist, and a named version must be one of its own.
fn check_target(tx: &Connection, artifact_id: &str, version: Option<&str>) -> Result<(), Error> {
    if current_version(tx, artifact_id)?.is_none() {
        return Err(missing(artifact_id));
    }
    if let Some(version) = version {
        if version_number(tx, artifact_id, version)?.is_none() {
            return Err(invalid(format!(
                "Artifact {artifact_id} has no version '{version}'"
            )));
        }
        artifacts::release::ensure_retained(tx, version)?;
    }
    Ok(())
}

fn exists(tx: &Connection, sql: &str, id: &str) -> Result<bool, Error> {
    Ok(tx.query_row(sql, [id], |_| Ok(())).optional()?.is_some())
}

/// Link an Artifact from a record, inside the caller's write.
pub(crate) fn link(
    tx: &Connection,
    id: &str,
    owner: &ArtifactOwner,
    pin: &ArtifactPin,
    agent: Option<&str>,
) -> Result<ArtifactReference, Error> {
    let (kind, owner_id) = owner_key(tx, owner, true)?;
    let cites = !matches!(
        owner,
        ArtifactOwner::Ticket(_) | ArtifactOwner::Plan(_) | ArtifactOwner::Document(_)
    );
    let version = match pin {
        ArtifactPin::Version(version) => version.clone(),
        ArtifactPin::Current => pin_current(tx, id)?,
        ArtifactPin::Default if cites => pin_current(tx, id)?,
        ArtifactPin::Default => String::new(),
    };
    check_target(
        tx,
        id,
        Some(version.as_str()).filter(|version| !version.is_empty()),
    )?;
    let time = provenance::now(tx)?;
    let origin = RecordOrigin::capture(tx, time, agent, Some("Artifact"))?;
    tx.execute(
        "INSERT OR IGNORE INTO artifact_references(owner_kind, owner_id, artifact_id, version_id, via, origin)
         VALUES (?1, ?2, ?3, ?4, 'link', ?5)",
        params![kind, owner_id, id, version, serde_json::to_string(&origin)?],
    )?;
    references(
        tx,
        "owner_kind=?1 AND owner_id=?2 AND artifact_id=?3 AND version_id=?4 AND via='link'",
        params![kind, owner_id, id, version],
    )?
    .pop()
    .map(|(_, reference)| reference)
    .ok_or_else(|| Error::NotFound(owner_id.clone()))
}

/// The stored kind and ID of an owner that exists. A write also needs it out of Trash.
pub(crate) fn owner_key(
    tx: &Connection,
    owner: &ArtifactOwner,
    for_write: bool,
) -> Result<(&'static str, String), Error> {
    let (id, kinds): (&str, &[(&'static str, &str)]) = match owner {
        ArtifactOwner::Ticket(reference) => {
            let id = relationships::id(tx, reference)?;
            if for_write && exists(tx, "SELECT 1 FROM tickets WHERE id=?1 AND trashed", &id)? {
                return Err(invalid(format!("restore {reference} from Trash first")));
            }
            return Ok(("ticket", id));
        }
        ArtifactOwner::Plan(id) => (id, &[("plan", "SELECT 1 FROM plans WHERE id=?1")]),
        ArtifactOwner::Document(id) => {
            if for_write && exists(tx, "SELECT 1 FROM documents WHERE id=?1 AND trashed", id)? {
                return Err(invalid(format!("restore Document {id} from Trash first")));
            }
            (id, &[("document", "SELECT 1 FROM documents WHERE id=?1")])
        }
        ArtifactOwner::Activity(id) => (
            id,
            &[
                ("activity", "SELECT 1 FROM activities WHERE id=?1"),
                ("plan_update", "SELECT 1 FROM plan_updates WHERE id=?1"),
            ],
        ),
        ArtifactOwner::Evidence(id) => (
            id,
            &[
                ("evidence", "SELECT 1 FROM evidence WHERE id=?1"),
                ("plan_evidence", "SELECT 1 FROM plan_evidence WHERE id=?1"),
            ],
        ),
    };
    for (kind, sql) in kinds {
        if exists(tx, sql, id)? {
            return Ok((kind, id.to_owned()));
        }
    }
    Err(Error::NotFound(id.to_owned()))
}

/// References matching `filter`, oldest first, without those whose owner is gone.
pub(crate) fn references(
    tx: &Connection,
    filter: &str,
    values: impl rusqlite::Params,
) -> Result<Vec<(String, ArtifactReference)>, Error> {
    struct RawReferenceRow {
        kind: String,
        owner_id: String,
        artifact_id: String,
        version: String,
        via: String,
        origin: Option<String>,
        record: String,
        current_version_id: Option<String>,
        pinned_number: Option<u32>,
        current_number: Option<u32>,
    }

    let prefix = uri_prefix(tx)?;
    let sql = format!(
        "SELECT r.owner_kind, r.owner_id, r.artifact_id, r.version_id, r.via, r.origin,
                CASE r.owner_kind
                    WHEN 'ticket' THEN t.reference
                    WHEN 'plan' THEN p.id
                    WHEN 'document' THEN d.id
                    WHEN 'activity' THEN at.reference
                    WHEN 'plan_update' THEN pu.plan_id
                    WHEN 'evidence' THEN et.reference
                    ELSE pe.plan_id
                END AS owner_record,
                a.current_version_id,
                v.number AS pinned_number,
                cv.number AS current_number
         FROM (SELECT rowid AS ref_rowid, owner_kind, owner_id, artifact_id, version_id, via, origin FROM artifact_references WHERE {filter}) r
         LEFT JOIN tickets t ON r.owner_kind = 'ticket' AND t.id = r.owner_id
         LEFT JOIN plans p ON r.owner_kind = 'plan' AND p.id = r.owner_id
         LEFT JOIN documents d ON r.owner_kind = 'document' AND d.id = r.owner_id
         LEFT JOIN activities act ON r.owner_kind = 'activity' AND act.id = r.owner_id
         LEFT JOIN tickets at ON at.id = act.ticket_id
         LEFT JOIN plan_updates pu ON r.owner_kind = 'plan_update' AND pu.id = r.owner_id
         LEFT JOIN evidence ev ON r.owner_kind = 'evidence' AND ev.id = r.owner_id
         LEFT JOIN tickets et ON et.id = ev.ticket_id
         LEFT JOIN plan_evidence pe ON r.owner_kind = 'plan_evidence' AND pe.id = r.owner_id
         LEFT JOIN artifacts a ON a.id = r.artifact_id
         LEFT JOIN artifact_versions v ON r.version_id != '' AND v.artifact_id = r.artifact_id AND v.id = r.version_id
         LEFT JOIN artifact_versions cv ON r.version_id = '' AND cv.artifact_id = r.artifact_id AND cv.id = a.current_version_id
         ORDER BY r.ref_rowid"
    );
    let mut statement = tx.prepare_cached(&sql)?;
    let mut raw_rows = Vec::new();
    {
        let mut cursor = statement.query(values)?;
        while let Some(row) = cursor.next()? {
            let Some(record) = row.get::<_, Option<String>>(6)? else {
                continue;
            };
            raw_rows.push(RawReferenceRow {
                kind: row.get(0)?,
                owner_id: row.get(1)?,
                artifact_id: row.get(2)?,
                version: row.get(3)?,
                via: row.get(4)?,
                origin: row.get(5)?,
                record,
                current_version_id: row.get(7)?,
                pinned_number: row.get(8)?,
                current_number: row.get(9)?,
            });
        }
    }
    drop(statement);
    if raw_rows.is_empty() {
        return Ok(Vec::new());
    }

    let mut contenders_by_artifact: HashMap<String, Vec<ArtifactCandidate>> = HashMap::new();
    let unpinned_artifacts: Vec<&str> = raw_rows
        .iter()
        .filter(|row| row.version.is_empty())
        .map(|row| row.artifact_id.as_str())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    if !unpinned_artifacts.is_empty() {
        let ids_json = serde_json::to_string(&unpinned_artifacts)?;
        let mut stmt = tx.prepare_cached(
            "SELECT c.artifact_id, v.id, v.number
             FROM json_each(?1) j
             JOIN artifact_contenders c ON c.artifact_id = j.value
             JOIN artifact_versions v ON v.id = c.version_id
             ORDER BY c.artifact_id, v.number, v.id",
        )?;
        let mut cursor = stmt.query([&ids_json])?;
        while let Some(row) = cursor.next()? {
            contenders_by_artifact
                .entry(row.get(0)?)
                .or_default()
                .push(ArtifactCandidate {
                    version_id: row.get(1)?,
                    number: row.get(2)?,
                });
        }
    }

    let candidate_versions: Vec<&str> = raw_rows
        .iter()
        .filter_map(|row| {
            if !row.version.is_empty() {
                row.pinned_number.map(|_| row.version.as_str())
            } else if contenders_by_artifact.contains_key(&row.artifact_id) {
                None
            } else {
                row.current_number.and(row.current_version_id.as_deref())
            }
        })
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let mut released_versions: HashSet<String> = HashSet::new();
    if !candidate_versions.is_empty() {
        let ids_json = serde_json::to_string(&candidate_versions)?;
        let flagged: Vec<String> = match tx.prepare_cached(
            "SELECT DISTINCT r.version_id
             FROM json_each(?1) j
             JOIN artifact_releases r ON r.version_id = j.value",
        ) {
            Ok(mut stmt) => stmt
                .query_map([&ids_json], |row| row.get(0))?
                .collect::<Result<Vec<_>, _>>()?,
            Err(
                rusqlite::Error::SqlInputError {
                    msg: ref message, ..
                }
                | rusqlite::Error::SqliteFailure(_, Some(ref message)),
            ) if message.contains("no such table") => Vec::new(),
            Err(error) => return Err(error.into()),
        };
        for version_id in flagged {
            if artifacts::release::ensure_retained(tx, &version_id).is_err() {
                released_versions.insert(version_id);
            }
        }
    }

    let mut found = Vec::with_capacity(raw_rows.len());
    for row in raw_rows {
        let pinned = Some(row.version).filter(|version| !version.is_empty());
        let target = match pinned.as_deref() {
            Some(version_id) => match row.pinned_number {
                Some(number) if released_versions.contains(version_id) => {
                    ArtifactTarget::Released {
                        version_id: version_id.to_owned(),
                        number,
                    }
                }
                Some(number) => ArtifactTarget::Version {
                    version_id: version_id.to_owned(),
                    number,
                },
                None => ArtifactTarget::Missing,
            },
            None => {
                if let Some(candidates) = contenders_by_artifact.get(&row.artifact_id) {
                    ArtifactTarget::Unresolved {
                        candidates: candidates.clone(),
                    }
                } else if let (Some(version_id), Some(number)) =
                    (row.current_version_id, row.current_number)
                {
                    if released_versions.contains(&version_id) {
                        ArtifactTarget::Released { version_id, number }
                    } else {
                        ArtifactTarget::Version { version_id, number }
                    }
                } else {
                    ArtifactTarget::Missing
                }
            }
        };
        let reference = ArtifactReference {
            owner: ArtifactReferenceOwner {
                kind: row.kind,
                id: row.owner_id,
                record: row.record,
            },
            via: row.via,
            uri: uri(&prefix, &row.artifact_id, pinned.as_deref()),
            target,
            pinned_version_id: pinned,
            linked_by: row
                .origin
                .map(|origin| serde_json::from_str(&origin))
                .transpose()?,
        };
        found.push((row.artifact_id, reference));
    }
    Ok(found)
}

fn parse_artifact_url(dest_url: &str, prefix: &str) -> Option<(String, String)> {
    // A reference is to the version; the place inside it is the viewer's.
    let target = dest_url.strip_prefix(prefix)?;
    let (id, version) = split(target.split_once('#').map_or(target, |(link, _)| link));
    Some((id.to_owned(), version.unwrap_or_default().to_owned()))
}

/// Every Artifact link in the Markdown that belongs to this Workspace.
fn text_links(markdown: &str, prefix: &str) -> BTreeSet<(String, String)> {
    if !markdown.contains("ticketd") && !markdown.contains('&') {
        return BTreeSet::new();
    }
    Parser::new_ext(
        markdown,
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS,
    )
    .filter_map(|event| match event {
        Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
            parse_artifact_url(&dest_url, prefix)
        }
        _ => None,
    })
    .collect()
}

/// Keeps a record's written references, inside the write that changes its Markdown. With
/// `validate_new`, a newly written link must name something that exists, and one written in
/// an Activity or Plan update must pin a version.
pub(crate) fn index_urls(
    tx: &Connection,
    source_id: &str,
    urls: &[String],
    validate_new: bool,
) -> Result<(), Error> {
    // Earlier migrations index text before this module's table exists.
    let previous = match tx.prepare_cached(
        "SELECT artifact_id, version_id FROM artifact_references
         WHERE owner_kind IN ('ticket','plan','document','activity','plan_update','evidence','plan_evidence')
           AND owner_id=?1 AND via='text'",
    ) {
        Ok(mut stmt) => stmt
            .query_map([source_id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<BTreeSet<(String, String)>, _>>()?,
        Err(
            rusqlite::Error::SqlInputError {
                msg: ref message, ..
            }
            | rusqlite::Error::SqliteFailure(_, Some(ref message)),
        ) if message.contains("no such table") =>
        {
            return Ok(());
        }
        Err(error) => return Err(error.into()),
    };
    let next = if urls.is_empty() {
        BTreeSet::new()
    } else {
        let prefix = uri_prefix(tx)?;
        urls.iter()
            .filter_map(|url| parse_artifact_url(url, &prefix))
            .collect()
    };
    if previous == next {
        return Ok(());
    }
    let kind: Option<String> = tx
        .query_row(
            "SELECT 'ticket' FROM tickets WHERE id=?1
             UNION ALL SELECT 'document' FROM documents WHERE id=?1
             UNION ALL SELECT 'activity' FROM activities WHERE id=?1
             UNION ALL SELECT 'plan_update' FROM plan_updates WHERE id=?1",
            [source_id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(kind) = kind else {
        return Ok(());
    };
    for (artifact_id, version) in previous.difference(&next) {
        tx.execute(
            "DELETE FROM artifact_references
             WHERE owner_id=?1 AND via='text' AND artifact_id=?2 AND version_id=?3",
            params![source_id, artifact_id, version],
        )?;
    }
    for (artifact_id, version) in next.difference(&previous) {
        if validate_new {
            if version.is_empty() && matches!(kind.as_str(), "activity" | "plan_update") {
                return Err(invalid(format!(
                    "an Activity must cite an exact version; write the link from `ticketd artifact uri {artifact_id} --pin`"
                )));
            }
            check_target(
                tx,
                artifact_id,
                Some(version.as_str()).filter(|version| !version.is_empty()),
            )?;
        }
        tx.execute(
            "INSERT INTO artifact_references(owner_kind, owner_id, artifact_id, version_id, via)
             VALUES (?1, ?2, ?3, ?4, 'text')",
            params![kind, source_id, artifact_id, version],
        )?;
    }
    Ok(())
}

/// Who pins each pinned version of `artifact_id`. A record that is gone still counts:
/// its pin may have arrived from sync before the record did.
pub(crate) fn pinned_by_artifact(
    tx: &Connection,
    artifact_id: &str,
) -> Result<HashMap<String, Vec<String>>, Error> {
    let mut statement = tx.prepare_cached(
        "SELECT r.version_id, r.owner_kind, r.owner_id,
                CASE r.owner_kind
                    WHEN 'ticket' THEN t.reference
                    WHEN 'plan' THEN p.id
                    WHEN 'document' THEN d.id
                    WHEN 'activity' THEN at.reference
                    WHEN 'plan_update' THEN pu.plan_id
                    WHEN 'evidence' THEN et.reference
                    ELSE pe.plan_id
                END AS owner_record
         FROM (
             SELECT DISTINCT version_id, owner_kind, owner_id
             FROM artifact_references
             WHERE artifact_id = ?1 AND version_id <> ''
         ) r
         LEFT JOIN tickets t ON r.owner_kind = 'ticket' AND t.id = r.owner_id
         LEFT JOIN plans p ON r.owner_kind = 'plan' AND p.id = r.owner_id
         LEFT JOIN documents d ON r.owner_kind = 'document' AND d.id = r.owner_id
         LEFT JOIN activities act ON r.owner_kind = 'activity' AND act.id = r.owner_id
         LEFT JOIN tickets at ON at.id = act.ticket_id
         LEFT JOIN plan_updates pu ON r.owner_kind = 'plan_update' AND pu.id = r.owner_id
         LEFT JOIN evidence ev ON r.owner_kind = 'evidence' AND ev.id = r.owner_id
         LEFT JOIN tickets et ON et.id = ev.ticket_id
         LEFT JOIN plan_evidence pe ON r.owner_kind = 'plan_evidence' AND pe.id = r.owner_id
         ORDER BY r.version_id, r.owner_kind, r.owner_id",
    )?;
    let mut by_version: HashMap<String, Vec<String>> = HashMap::new();
    let mut rows = statement.query([artifact_id])?;
    while let Some(row) = rows.next()? {
        let version_id: String = row.get(0)?;
        let kind: String = row.get(1)?;
        let id: String = row.get(2)?;
        let record: Option<String> = row.get(3)?;
        let name = kind.replace('_', " ");
        let label = match record {
            Some(record) if record == id => format!("{name} {id}"),
            Some(record) => format!("{name} {id} ({record})"),
            None => format!("{name} {id}, which is not here"),
        };
        by_version.entry(version_id).or_default().push(label);
    }
    Ok(by_version)
}

/// The versions that recoverable drafts on this computer link, as (Artifact, version).
pub(crate) fn draft_pins(tx: &Connection) -> Result<BTreeSet<(String, String)>, Error> {
    let drafts = tx
        .prepare_cached(
            "SELECT markdown FROM attachment_drafts WHERE instr(markdown, 'ticketd') > 0 OR instr(markdown, '&') > 0",
        )?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    if drafts.is_empty() {
        return Ok(BTreeSet::new());
    }
    let prefix = uri_prefix(tx)?;
    let mut pins = BTreeSet::new();
    for draft in drafts {
        for body in serde_json::from_str::<Vec<String>>(&draft)? {
            pins.extend(text_links(&body, &prefix));
        }
    }
    Ok(pins)
}

impl Workspace {
    /// The link to write in Markdown: it follows current, or pins the named version.
    pub fn artifact_uri(&self, id: &str, pin: &ArtifactPin) -> Result<String, Error> {
        read_scope::run(&self.connection, |tx| {
            let version = match pin {
                ArtifactPin::Default => None,
                ArtifactPin::Current => Some(pin_current(tx, id)?),
                ArtifactPin::Version(version) => Some(version.clone()),
            };
            check_target(tx, id, version.as_deref())?;
            Ok(uri(&uri_prefix(tx)?, id, version.as_deref()))
        })
    }

    /// The link to one place in one exact version.
    pub fn artifact_place_uri(
        &self,
        id: &str,
        version_id: &str,
        place: &ArtifactPlace,
    ) -> Result<String, Error> {
        let link = self.artifact_uri(id, &ArtifactPin::Version(version_id.to_owned()))?;
        Ok(format!("{link}#{}", place.fragment()?))
    }

    /// Follow a `ticketd://artifact/` link.
    pub fn resolve_artifact_uri(&self, link: &str) -> Result<ArtifactResolution, Error> {
        read_scope::run(&self.connection, |tx| {
            let target = link.strip_prefix(&uri_prefix(tx)?).ok_or_else(|| {
                invalid(
                    "this is not an Artifact link of this Workspace; open it in its owning Workspace",
                )
            })?;
            let (target, fragment) = target
                .split_once('#')
                .map_or((target, None), |(target, fragment)| {
                    (target, Some(fragment))
                });
            let (id, version) = split(target);
            let place = fragment
                .map(|fragment| {
                    // Current moves, so a place in it would silently become another place.
                    if version.is_none() {
                        return Err(invalid("a link to a place must pin a version"));
                    }
                    ArtifactPlace::parse(fragment)
                        .ok_or_else(|| invalid(format!("'#{fragment}' is not a place in a file")))
                })
                .transpose()?;
            Ok(ArtifactResolution {
                artifact_id: id.to_owned(),
                pinned_version_id: version.map(str::to_owned),
                target: resolve(tx, id, version)?,
                place,
            })
        })
    }

    /// Record an explicit reference. Linking the same version again changes nothing. The
    /// Artifact itself, including its origin, is untouched.
    pub fn link_artifact(
        &mut self,
        id: &str,
        owner: &ArtifactOwner,
        pin: &ArtifactPin,
        agent: Option<&str>,
    ) -> Result<ArtifactReference, Error> {
        write_scope::run(&self.connection, |tx| link(tx, id, owner, pin, agent))
    }

    /// Remove an owner's explicit links to an Artifact, all of them or one pinned version.
    /// Links written in its Markdown are removed by editing the text. Returns how many
    /// were removed.
    pub fn unlink_artifact(
        &mut self,
        id: &str,
        owner: &ArtifactOwner,
        version: Option<&str>,
    ) -> Result<usize, Error> {
        write_scope::run(&self.connection, |tx| {
            let (kind, owner_id) = owner_key(tx, owner, true)?;
            Ok(tx.execute(
                "DELETE FROM artifact_references
                 WHERE owner_kind=?1 AND owner_id=?2 AND artifact_id=?3 AND via='link'
                   AND (?4 IS NULL OR version_id=?4)",
                params![kind, owner_id, id, version],
            )?)
        })
    }

    /// The Artifacts this record itself refers to, one entry per Artifact. What its
    /// member tickets, Activities or evidence refer to is not included.
    pub fn linked_artifacts(&self, owner: &ArtifactOwner) -> Result<Vec<LinkedArtifact>, Error> {
        read_scope::run(&self.connection, |tx| {
            let (kind, owner_id) = owner_key(tx, owner, false)?;
            let refs = references(tx, "owner_kind=?1 AND owner_id=?2", params![kind, owner_id])?;
            if refs.is_empty() {
                return Ok(Vec::new());
            }
            let unique_ids: Vec<&str> = refs
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<HashSet<_>>()
                .into_iter()
                .collect();
            let ids_json = serde_json::to_string(&unique_ids)?;
            let mut metadata: HashMap<String, (String, ArtifactType, Option<String>)> =
                HashMap::with_capacity(unique_ids.len());
            {
                let mut stmt = tx.prepare_cached(
                    // While saves compete there is no current version to name.
                    "SELECT a.id, a.title, a.type, CASE WHEN NOT EXISTS(
                         SELECT 1 FROM artifact_contenders c WHERE c.artifact_id = a.id)
                         THEN a.current_version_id END
                     FROM json_each(?1) j
                     JOIN artifacts a ON a.id = j.value",
                )?;
                let mut rows = stmt.query([&ids_json])?;
                while let Some(row) = rows.next()? {
                    metadata.insert(
                        row.get(0)?,
                        (row.get(1)?, artifacts::artifact_type(row, 2)?, row.get(3)?),
                    );
                }
            }
            let mut linked: Vec<LinkedArtifact> = Vec::with_capacity(unique_ids.len());
            let mut index_by_id: HashMap<String, usize> = HashMap::with_capacity(unique_ids.len());
            for (id, reference) in refs {
                if let Some(&index) = index_by_id.get(&id) {
                    linked[index].references.push(reference);
                    continue;
                }
                let (title, artifact_type, current_version_id) = match metadata.remove(&id) {
                    Some((title, artifact_type, current)) => {
                        (Some(title), Some(artifact_type), current)
                    }
                    None => (None, None, None),
                };
                index_by_id.insert(id.clone(), linked.len());
                linked.push(LinkedArtifact {
                    id,
                    title,
                    artifact_type,
                    current_version_id,
                    references: vec![reference],
                });
            }
            Ok(linked)
        })
    }

    /// Every reference to an Artifact, to any of its versions.
    pub fn artifact_references(&self, id: &str) -> Result<Vec<ArtifactReference>, Error> {
        read_scope::run(&self.connection, |tx| {
            Ok(references(tx, "artifact_id=?1", [id])?
                .into_iter()
                .map(|(_, reference)| reference)
                .collect())
        })
    }
}
