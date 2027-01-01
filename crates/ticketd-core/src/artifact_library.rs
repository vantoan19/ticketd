//! The Artifact library: every deliverable once, with what a list needs to show and
//! filter it, plus the person's own marks on it (ADR 0058, ADR 0063).
//!
//! Filter and count from the library metadata. Only returned entries need to check
//! their Files on disk and resolve a thumbnail to an exact revision.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fmt::Write as _,
    fs,
    path::Path,
};

use rusqlite::{Connection, params, params_from_iter, types::Value};
use serde::{Deserialize, Serialize};

use crate::{
    Artifact, ArtifactAttempt, ArtifactType, Error, RecordOrigin, Workspace, artifacts,
    format::{ChangeToken::Moves, Storage, Table, named::Migration},
    read_scope,
    sync::{RecordKind, capture},
    write_scope,
};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "artifacts.library",
        requires: &["artifacts.sync"],
        apply: |tx| {
            tx.execute_batch(
                "ALTER TABLE artifacts ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;
                -- One line saved with a version. It never changes.
                ALTER TABLE artifact_versions ADD COLUMN note TEXT;
                -- The person's own marks, as Document pins are.
                CREATE TABLE artifact_favorites (
                    artifact_id TEXT NOT NULL PRIMARY KEY
                        REFERENCES artifacts(id) ON DELETE CASCADE
                );",
            )?;
            capture::capture_table(
                tx,
                "artifact_favorites",
                RecordKind::Artifact,
                "artifact_id",
            )?;
            Ok(())
        },
        tables: &[
            Table::exported(
                "artifacts",
                "id, title, summary, type, origin, current_version_id, alternative_of_id, archived",
                Moves,
            ),
            Table::exported(
                "artifact_versions",
                "id, artifact_id, number, predecessor_id, primary_member, origin, starting_version_id, restored_from_id, note",
                Moves,
            ),
            Table::exported("artifact_favorites", "artifact_id", Moves),
        ],
    }],
};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactLibraryView {
    /// Everything that is not archived.
    #[default]
    All,
    Favorites,
    /// Linked to no work that belongs to a Project.
    Unassigned,
    Archived,
}

/// Every filter given must hold. Archived Artifacts are only in the Archived view.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ArtifactLibraryQuery {
    pub view: ArtifactLibraryView,
    pub project_id: Option<String>,
    /// Words that must all appear in the title, summary, type, tags, author, Plan names
    /// or ticket references.
    pub text: String,
    /// Any of these; empty means every type.
    pub types: Vec<ArtifactType>,
    /// All of these.
    pub tags: Vec<String>,
    /// The Agent that saved the current version; empty for a person.
    pub author: Option<String>,
    /// A ticket ID or reference the Artifact is directly linked to.
    pub ticket_id: Option<String>,
    /// A Plan the Artifact is directly linked to.
    pub plan_id: Option<String>,
    /// Inclusive, as an RFC 3339 UTC time or a date.
    pub changed_since: Option<String>,
    /// Inclusive, to the precision given: a date covers its whole day.
    pub changed_until: Option<String>,
    pub limit: u32,
    pub offset: u32,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactProject {
    pub id: String,
    pub name: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactPlanLink {
    pub id: String,
    pub name: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactTicketLink {
    pub id: String,
    pub reference: String,
}

/// The File whose picture stands for an Artifact: its primary member, else its first
/// picture, else the primary video itself.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactThumbnail {
    pub attachment_id: String,
    /// `file~revision`: the preview target showing exactly these bytes.
    pub target: Option<String>,
    /// The exact stored bytes, inside the Files folder.
    pub locator: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactLibraryEntry {
    pub id: String,
    pub title: String,
    pub summary: Option<String>,
    pub artifact_type: ArtifactType,
    /// While offline saves compete, the version they share.
    pub current_version_id: String,
    pub number: u32,
    /// When the newest of the current or competing versions was saved. Renaming and
    /// other edits of the Artifact do not count.
    pub changed_at: String,
    /// The Agent that saved it; absent for a person.
    pub author: Option<String>,
    pub projects: Vec<ArtifactProject>,
    /// Directly linked Plans. A ticket link is never its Plan's.
    pub plans: Vec<ArtifactPlanLink>,
    /// Directly linked tickets.
    pub tickets: Vec<ArtifactTicketLink>,
    pub tags: Vec<String>,
    pub favorite: bool,
    pub archived: bool,
    pub unresolved: bool,
    /// A member's contents are not on this computer.
    pub incomplete: bool,
    pub member_count: u32,
    /// The member name that opens first, and the filename it was saved from.
    pub primary: String,
    pub primary_filename: String,
    pub thumbnail: Option<ArtifactThumbnail>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ArtifactLibraryPage {
    pub entries: Vec<ArtifactLibraryEntry>,
    /// How many match, of which `entries` is one page.
    pub total: u32,
}

/// An open or unfinished attempt as the library lists it.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactLibraryAttempt {
    pub attempt: ArtifactAttempt,
    /// The Artifact it writes; absent while the attempt would create one.
    pub entry: Option<ArtifactLibraryEntry>,
}

/// What the filter menus offer: the values in use outside the archive.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ArtifactLibraryFilters {
    /// Agents that saved a current version.
    pub authors: Vec<String>,
    /// Whether a person saved one.
    pub by_person: bool,
    pub tags: Vec<String>,
    pub tickets: Vec<ArtifactTicketLink>,
    pub plans: Vec<ArtifactPlanLink>,
    pub projects: Vec<ArtifactProject>,
}

const PICTURES: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "avif", "pdf",
];
const VIDEOS: &[&str] = &["mp4", "m4v", "mov", "webm"];

fn is_one_of(filename: &str, extensions: &[&str]) -> bool {
    Path::new(filename)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extensions
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// Whether this member stands for the Artifact better than the one found before it.
pub(crate) fn stands_for(filename: &str, primary: bool, found: Option<&ArtifactThumbnail>) -> bool {
    if is_one_of(filename, PICTURES) {
        primary || found.is_none_or(|found| is_one_of(&found.locator, VIDEOS))
    } else {
        primary && found.is_none() && is_one_of(filename, VIDEOS)
    }
}

/// Everything needed to filter and order Artifacts, before inspecting their members.
fn entries(
    tx: &Connection,
    scoped_ids: Option<&str>,
) -> Result<HashMap<String, ArtifactLibraryEntry>, Error> {
    let mut found = match scoped_ids {
        Some(ids_json) => tx
            .prepare_cached(
                "SELECT a.id, a.title, a.summary, a.type, a.current_version_id, v.number, v.origin,
                        a.archived,
                        EXISTS(SELECT 1 FROM artifact_favorites f WHERE f.artifact_id = a.id)
                 FROM json_each(?1) scope
                 JOIN artifacts a ON a.id = scope.value
                 JOIN artifact_versions v ON v.id = a.current_version_id",
            )?
            .query_map([ids_json], entry_row)?
            .collect::<Result<Vec<_>, _>>()?,
        None => tx
            .prepare_cached(
                "SELECT a.id, a.title, a.summary, a.type, a.current_version_id, v.number, v.origin,
                        a.archived,
                        EXISTS(SELECT 1 FROM artifact_favorites f WHERE f.artifact_id = a.id)
                 FROM artifacts a JOIN artifact_versions v ON v.id = a.current_version_id",
            )?
            .query_map([], entry_row)?
            .collect::<Result<Vec<_>, _>>()?,
    }
    .into_iter()
    .map(|(mut entry, origin)| {
        let origin: RecordOrigin = serde_json::from_str(&origin)?;
        entry.author = origin.agent();
        entry.changed_at = origin.created_at;
        Ok((entry.id.clone(), entry))
    })
    .collect::<Result<HashMap<_, _>, Error>>()?;

    if found.is_empty() {
        return Ok(found);
    }

    match scoped_ids {
        Some(ids_json) => {
            let mut statement = tx.prepare_cached(
                "SELECT c.artifact_id, v.origin FROM json_each(?1) scope
                 JOIN artifact_contenders c ON c.artifact_id = scope.value
                 JOIN artifact_versions v ON v.id = c.version_id ORDER BY v.id",
            )?;
            let mut rows = statement.query([ids_json])?;
            while let Some(row) = rows.next()? {
                apply_contender(&mut found, row)?;
            }
        }
        None => {
            let mut statement = tx.prepare_cached(
                "SELECT c.artifact_id, v.origin FROM artifact_contenders c
                 JOIN artifact_versions v ON v.id = c.version_id ORDER BY v.id",
            )?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                apply_contender(&mut found, row)?;
            }
        }
    }

    match scoped_ids {
        Some(ids_json) => {
            let mut statement = tx.prepare_cached(
                "SELECT t.artifact_id, t.tag_name FROM json_each(?1) scope
                 JOIN artifact_tags t ON t.artifact_id = scope.value ORDER BY t.tag_name",
            )?;
            let mut rows = statement.query([ids_json])?;
            while let Some(row) = rows.next()? {
                if let Some(entry) = found.get_mut(&row.get::<_, String>(0)?) {
                    entry.tags.push(row.get(1)?);
                }
            }
        }
        None => {
            let mut statement = tx.prepare_cached(
                "SELECT artifact_id, tag_name FROM artifact_tags ORDER BY tag_name",
            )?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                if let Some(entry) = found.get_mut(&row.get::<_, String>(0)?) {
                    entry.tags.push(row.get(1)?);
                }
            }
        }
    }
    link_work(tx, &mut found, scoped_ids)?;
    Ok(found)
}

fn entry_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<(ArtifactLibraryEntry, String)> {
    let origin: String = row.get(6)?;
    Ok((
        ArtifactLibraryEntry {
            id: row.get(0)?,
            title: row.get(1)?,
            summary: row.get(2)?,
            artifact_type: artifacts::artifact_type(row, 3)?,
            current_version_id: row.get(4)?,
            number: row.get(5)?,
            changed_at: String::new(),
            author: None,
            projects: Vec::new(),
            plans: Vec::new(),
            tickets: Vec::new(),
            tags: Vec::new(),
            favorite: row.get(8)?,
            archived: row.get(7)?,
            unresolved: false,
            incomplete: false,
            member_count: 0,
            primary: String::new(),
            primary_filename: String::new(),
            thumbnail: None,
        },
        origin,
    ))
}

fn apply_contender(
    found: &mut HashMap<String, ArtifactLibraryEntry>,
    row: &rusqlite::Row<'_>,
) -> Result<(), Error> {
    let Some(entry) = found.get_mut(&row.get::<_, String>(0)?) else {
        return Ok(());
    };
    entry.unresolved = true;
    let origin: RecordOrigin = serde_json::from_str(&row.get::<_, String>(1)?)?;
    if origin.created_at > entry.changed_at {
        entry.author = origin.agent();
        entry.changed_at = origin.created_at;
    }
    Ok(())
}

fn read_members<'a>(
    tx: &Connection,
    files: &Path,
    entries: impl Iterator<Item = &'a mut ArtifactLibraryEntry>,
) -> Result<(), Error> {
    struct MemberRow {
        index: usize,
        primary: bool,
        attachment_id: String,
        payload_id: String,
        filename: String,
        size: u64,
        primary_member: String,
        locator: String,
    }

    let mut entries: Vec<_> = entries.collect();
    if entries.is_empty() {
        return Ok(());
    }
    // Each JSON array index identifies the entry, even when the query spans the whole library.
    let versions: Vec<_> = entries
        .iter()
        .map(|entry| &entry.current_version_id)
        .collect();
    let mut statement = tx.prepare_cached(
        "SELECT page.key, m.name = v.primary_member, m.attachment_id, m.payload_id, m.filename,
                m.size_bytes, v.primary_member
         FROM json_each(?1) page
         JOIN artifact_versions v ON v.id = page.value
         JOIN artifact_members m ON m.version_id = v.id
         ORDER BY page.key, m.position",
    )?;
    let mut rows = statement.query([serde_json::to_string(&versions)?])?;
    let mut members = Vec::new();
    while let Some(row) = rows.next()? {
        let attachment_id: String = row.get(2)?;
        let payload_id: String = row.get(3)?;
        let filename: String = row.get(4)?;
        let locator = artifacts::locator(&attachment_id, &payload_id, &filename);
        members.push(MemberRow {
            index: row.get(0)?,
            primary: row.get(1)?,
            attachment_id,
            payload_id,
            filename,
            size: row.get(5)?,
            primary_member: row.get(6)?,
            locator,
        });
    }
    drop(rows);
    drop(statement);

    let here = if members.len() < 16 {
        members
            .iter()
            .map(|member| {
                fs::metadata(files.join(&member.locator))
                    .is_ok_and(|metadata| metadata.is_file() && metadata.len() == member.size)
            })
            .collect::<Vec<_>>()
    } else {
        let workers = crate::attachment_previews::io_worker_count(members.len());
        let chunk_size = members.len().div_ceil(workers);
        let mut present = vec![false; members.len()];
        std::thread::scope(|scope| {
            for (member_chunk, out_chunk) in members
                .chunks(chunk_size)
                .zip(present.chunks_mut(chunk_size))
            {
                scope.spawn(move || {
                    for (member, out) in member_chunk.iter().zip(out_chunk.iter_mut()) {
                        *out = fs::metadata(files.join(&member.locator)).is_ok_and(|metadata| {
                            metadata.is_file() && metadata.len() == member.size
                        });
                    }
                });
            }
        });
        present
    };

    let mut chosen: Vec<Option<(String, String, String)>> = vec![None; entries.len()];
    for (member, is_here) in members.into_iter().zip(here) {
        let entry = &mut entries[member.index];
        entry.member_count += 1;
        entry.incomplete |= !is_here;
        if member.primary {
            entry.primary = member.primary_member;
            entry.primary_filename.clone_from(&member.filename);
        }
        let current = chosen[member.index]
            .as_ref()
            .map(|(_, _, loc)| ArtifactThumbnail {
                attachment_id: String::new(),
                target: None,
                locator: loc.clone(),
            });
        if is_here && stands_for(&member.filename, member.primary, current.as_ref()) {
            chosen[member.index] = Some((member.attachment_id, member.payload_id, member.locator));
        }
    }
    let targets = {
        let requests: Vec<(&str, &str, &str)> = chosen
            .iter()
            .filter_map(|picked| {
                picked.as_ref().map(|(attachment_id, payload_id, _)| {
                    (attachment_id.as_str(), payload_id.as_str(), "")
                })
            })
            .collect();
        artifacts::view::member_targets(tx, &requests)?
    };
    let mut target_iter = targets.into_iter();
    for (entry, picked) in entries.iter_mut().zip(chosen) {
        if let Some((attachment_id, _payload_id, locator)) = picked {
            entry.thumbnail = Some(ArtifactThumbnail {
                target: target_iter.next().flatten(),
                attachment_id,
                locator,
            });
        }
    }

    Ok(())
}

/// The tickets and Plans linked directly, and the Projects of the tickets, Plans and
/// Documents linked. Work in Trash counts for nothing.
fn link_work(
    tx: &Connection,
    found: &mut HashMap<String, ArtifactLibraryEntry>,
    scoped_ids: Option<&str>,
) -> Result<(), Error> {
    let projects = tx
        .prepare_cached("SELECT id, name FROM projects")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<HashMap<String, String>, _>>()?;
    // Sorted and without repeats, however many links name the same thing.
    let mut tickets: BTreeMap<String, BTreeSet<(String, String)>> = BTreeMap::new();
    let mut plans: BTreeMap<String, BTreeSet<(String, String)>> = BTreeMap::new();
    let mut linked: BTreeMap<String, BTreeSet<(String, String)>> = BTreeMap::new();
    let links_cte = if scoped_ids.is_some() {
        "links AS MATERIALIZED (
             SELECT DISTINCT r.artifact_id, r.owner_kind, r.owner_id
             FROM json_each(?1) scope
             JOIN artifact_references r ON r.artifact_id = scope.value
             WHERE r.owner_kind IN ('ticket', 'plan', 'document')
         )"
    } else {
        "links AS MATERIALIZED (
             SELECT DISTINCT artifact_id, owner_kind, owner_id
             FROM artifact_references
             WHERE owner_kind IN ('ticket', 'plan', 'document')
         )"
    };
    let sql = format!(
        "WITH {links_cte},
         plan_projects AS MATERIALIZED (
             SELECT DISTINCT plan_id, project_id FROM tickets
             WHERE plan_id IS NOT NULL AND NOT trashed AND project_id IS NOT NULL
         )
         SELECT l.artifact_id, 'ticket', t.id, t.reference FROM links l
         CROSS JOIN tickets t ON t.id = l.owner_id AND NOT t.trashed WHERE l.owner_kind = 'ticket'
         UNION ALL
         SELECT l.artifact_id, 'plan', p.id, p.name FROM links l
         CROSS JOIN plans p ON p.id = l.owner_id WHERE l.owner_kind = 'plan'
         UNION ALL
         SELECT l.artifact_id, 'project', t.project_id, NULL FROM links l
         CROSS JOIN tickets t ON t.id = l.owner_id AND NOT t.trashed
         WHERE l.owner_kind = 'ticket' AND t.project_id IS NOT NULL
         UNION ALL
         SELECT l.artifact_id, 'project', pp.project_id, NULL FROM links l
         JOIN plan_projects pp ON pp.plan_id = l.owner_id
         WHERE l.owner_kind = 'plan'
         UNION ALL
         SELECT l.artifact_id, 'project', t.project_id, NULL FROM links l
         CROSS JOIN documents x ON x.id = l.owner_id AND NOT x.trashed
         CROSS JOIN ticket_documents d ON d.document_id = x.id
         CROSS JOIN tickets t ON t.id = d.ticket_id AND NOT t.trashed
         WHERE l.owner_kind = 'document' AND t.project_id IS NOT NULL
         UNION ALL
         SELECT l.artifact_id, 'project', pp.project_id, NULL FROM links l
         CROSS JOIN documents x ON x.id = l.owner_id AND NOT x.trashed
         CROSS JOIN plan_documents d ON d.document_id = x.id
         JOIN plan_projects pp ON pp.plan_id = d.plan_id
         WHERE l.owner_kind = 'document'
         UNION ALL
         SELECT l.artifact_id, 'project', x.project_id, NULL FROM links l
         CROSS JOIN documents x ON x.id = l.owner_id AND NOT x.trashed
         WHERE l.owner_kind = 'document' AND x.project_id IS NOT NULL"
    );
    let mut statement = tx.prepare_cached(&sql)?;
    let mut rows = match scoped_ids {
        Some(ids_json) => statement.query([ids_json])?,
        None => statement.query([])?,
    };
    while let Some(row) = rows.next()? {
        let artifact: String = row.get(0)?;
        let id: String = row.get(2)?;
        match row.get::<_, String>(1)?.as_str() {
            "ticket" => tickets
                .entry(artifact)
                .or_default()
                .insert((row.get(3)?, id)),
            "plan" => plans.entry(artifact).or_default().insert((row.get(3)?, id)),
            _ => match projects.get(&id) {
                Some(name) => linked
                    .entry(artifact)
                    .or_default()
                    .insert((name.clone(), id)),
                None => false,
            },
        };
    }
    for (id, entry) in found {
        entry.tickets = tickets
            .remove(id)
            .unwrap_or_default()
            .into_iter()
            .map(|(reference, id)| ArtifactTicketLink { id, reference })
            .collect();
        entry.plans = plans
            .remove(id)
            .unwrap_or_default()
            .into_iter()
            .map(|(name, id)| ArtifactPlanLink { id, name })
            .collect();
        entry.projects = linked
            .remove(id)
            .unwrap_or_default()
            .into_iter()
            .map(|(name, id)| ArtifactProject { id, name })
            .collect();
    }
    Ok(())
}

/// A time as changes are recorded, in UTC to the millisecond, so the two compare as text.
/// `to_second` keeps a bound without a fraction covering its whole second. A date stays.
fn recorded_time(bound: &str, to_second: bool) -> String {
    let Ok(time) = chrono::DateTime::parse_from_rfc3339(bound) else {
        return bound.to_owned();
    };
    let format = if to_second && !bound.contains('.') {
        "%Y-%m-%dT%H:%M:%SZ"
    } else {
        "%Y-%m-%dT%H:%M:%S%.3fZ"
    };
    time.to_utc().format(format).to_string()
}

impl ArtifactLibraryQuery {
    fn recorded(&self) -> Self {
        let bound = |time: &Option<String>, to_second| {
            time.as_deref().map(|time| recorded_time(time, to_second))
        };
        Self {
            changed_since: bound(&self.changed_since, false),
            changed_until: bound(&self.changed_until, true),
            ..self.clone()
        }
    }

    fn matches(&self, entry: &ArtifactLibraryEntry, words: &[String]) -> bool {
        let in_view = match self.view {
            ArtifactLibraryView::All => !entry.archived,
            ArtifactLibraryView::Favorites => !entry.archived && entry.favorite,
            ArtifactLibraryView::Unassigned => !entry.archived && entry.projects.is_empty(),
            ArtifactLibraryView::Archived => entry.archived,
        };
        in_view
            && self
                .project_id
                .as_ref()
                .is_none_or(|id| entry.projects.iter().any(|project| &project.id == id))
            && (self.types.is_empty() || self.types.contains(&entry.artifact_type))
            && self.tags.iter().all(|wanted| {
                entry
                    .tags
                    .iter()
                    .any(|tag| tag.to_lowercase() == wanted.to_lowercase())
            })
            && self
                .author
                .as_deref()
                .is_none_or(|author| entry.author.as_deref().unwrap_or_default() == author)
            && self.ticket_id.as_ref().is_none_or(|wanted| {
                entry.tickets.iter().any(|ticket| {
                    &ticket.id == wanted || ticket.reference.eq_ignore_ascii_case(wanted)
                })
            })
            && self
                .plan_id
                .as_ref()
                .is_none_or(|id| entry.plans.iter().any(|plan| &plan.id == id))
            && self
                .changed_since
                .as_ref()
                .is_none_or(|since| &entry.changed_at >= since)
            && self.changed_until.as_ref().is_none_or(|until| {
                entry
                    .changed_at
                    .get(..until.len())
                    .unwrap_or(&entry.changed_at)
                    <= until.as_str()
            })
            && (words.is_empty() || {
                let text = searchable(entry);
                words.iter().all(|word| text.contains(word))
            })
    }
}

/// What a new Artifact's attempt has for the library to match: no work links or tags.
fn unsaved_entry(attempt: &ArtifactAttempt) -> ArtifactLibraryEntry {
    ArtifactLibraryEntry {
        id: attempt.id.clone(),
        title: attempt.title.clone(),
        summary: None,
        artifact_type: attempt.artifact_type,
        current_version_id: String::new(),
        number: attempt.number,
        changed_at: String::new(),
        author: None,
        projects: Vec::new(),
        plans: Vec::new(),
        tickets: Vec::new(),
        tags: Vec::new(),
        favorite: false,
        archived: false,
        unresolved: false,
        incomplete: false,
        member_count: 0,
        primary: String::new(),
        primary_filename: String::new(),
        thumbnail: None,
    }
}

/// Everything about an entry that typed words can find, lowercase.
fn searchable(entry: &ArtifactLibraryEntry) -> String {
    let mut parts = vec![entry.title.as_str(), entry.artifact_type.as_str()];
    parts.extend(entry.summary.as_deref());
    parts.extend(entry.author.as_deref());
    parts.extend(entry.tags.iter().map(String::as_str));
    parts.extend(entry.plans.iter().map(|plan| plan.name.as_str()));
    parts.extend(entry.tickets.iter().map(|ticket| ticket.reference.as_str()));
    parts.join("\n").to_lowercase()
}

const WINNING_ORIGIN_SQL: &str =
    "CASE WHEN EXISTS(SELECT 1 FROM artifact_contenders c WHERE c.artifact_id = a.id)
     THEN (
         SELECT cand.origin FROM (
             SELECT 0 AS is_contender, '' AS sort_id, v.origin AS origin
             UNION ALL
             SELECT 1, cv.id, cv.origin
             FROM artifact_contenders c
             JOIN artifact_versions cv ON cv.id = c.version_id
             WHERE c.artifact_id = a.id
         ) cand
         ORDER BY json_extract(cand.origin, '$.created_at') DESC, cand.is_contender ASC, cand.sort_id ASC
         LIMIT 1
     )
     ELSE v.origin
     END";

const ORIGIN_AGENT_SQL: &str = "CASE WHEN json_extract(origin, '$.actor') IS NOT NULL
     AND (json_extract(origin, '$.channel') IS NOT 'desktop'
          OR json_extract(origin, '$.actor') != 'Person')
     THEN json_extract(origin, '$.actor')
     END";

/// Builds the `WITH ... filtered(id, changed_at) AS ...` CTE chain pushing down all
/// SQL-expressible predicates (`view`, `project_id`, `types`, `ticket_id`, `plan_id`,
/// ASCII `tags`, `author`, `changed_since`, ASCII `changed_until`).
fn build_filtered_ctes(
    query: &ArtifactLibraryQuery,
    values: &mut Vec<Value>,
    materialize_filtered: bool,
) -> Result<String, Error> {
    let mut sql = String::from("WITH ");
    let mut project_param = None;
    if let Some(project_id) = &query.project_id {
        values.push(project_id.clone().into());
        let param = values.len();
        project_param = Some(param);
        let _ = write!(
            sql,
            "project_plans(plan_id) AS MATERIALIZED (
                 SELECT DISTINCT plan_id FROM tickets
                 WHERE project_id = ?{param} AND plan_id IS NOT NULL AND NOT trashed
             ), "
        );
    }
    if query.view == ArtifactLibraryView::Unassigned {
        sql.push_str(
            "plan_has_project(plan_id) AS MATERIALIZED (
                 SELECT DISTINCT t.plan_id FROM tickets t
                 JOIN projects pr ON pr.id = t.project_id
                 WHERE t.plan_id IS NOT NULL AND NOT t.trashed
             ), ",
        );
    }
    sql.push_str("prefiltered(id, current_version_id) AS (SELECT a.id, a.current_version_id FROM artifacts a WHERE ");
    match query.view {
        ArtifactLibraryView::All => {
            sql.push_str("a.archived = 0");
        }
        ArtifactLibraryView::Unassigned => {
            sql.push_str(
                "a.archived = 0 AND NOT EXISTS(
                     SELECT 1 FROM artifact_references r
                     WHERE r.artifact_id = a.id AND (
                         (r.owner_kind = 'ticket' AND EXISTS(
                             SELECT 1 FROM tickets t JOIN projects pr ON pr.id = t.project_id
                             WHERE t.id = r.owner_id AND NOT t.trashed
                         ))
                         OR (r.owner_kind = 'plan' AND r.owner_id IN (SELECT plan_id FROM plan_has_project))
                         OR (r.owner_kind = 'document' AND EXISTS(
                             SELECT 1 FROM documents x WHERE x.id = r.owner_id AND NOT x.trashed AND (
                                 (x.project_id IS NOT NULL AND EXISTS(SELECT 1 FROM projects pr WHERE pr.id = x.project_id))
                                 OR EXISTS(SELECT 1 FROM ticket_documents d
                                           JOIN tickets t ON t.id = d.ticket_id
                                           JOIN projects pr ON pr.id = t.project_id
                                           WHERE d.document_id = x.id AND NOT t.trashed)
                                 OR EXISTS(SELECT 1 FROM plan_documents d
                                           WHERE d.document_id = x.id
                                             AND d.plan_id IN (SELECT plan_id FROM plan_has_project))
                             )
                         ))
                     )
                 )",
            );
        }
        ArtifactLibraryView::Favorites => {
            sql.push_str(
                "a.archived = 0 AND EXISTS(SELECT 1 FROM artifact_favorites f WHERE f.artifact_id = a.id)",
            );
        }
        ArtifactLibraryView::Archived => {
            sql.push_str("a.archived = 1");
        }
    }
    if let Some(param) = project_param {
        let _ = write!(
            sql,
            " AND EXISTS(
                 SELECT 1 FROM artifact_references r
                 WHERE r.artifact_id = a.id AND (
                     (r.owner_kind = 'ticket' AND EXISTS(
                         SELECT 1 FROM tickets t
                         WHERE t.id = r.owner_id AND NOT t.trashed AND t.project_id = ?{param}
                     ))
                     OR (r.owner_kind = 'plan' AND r.owner_id IN (SELECT plan_id FROM project_plans))
                     OR (r.owner_kind = 'document' AND EXISTS(
                         SELECT 1 FROM documents x WHERE x.id = r.owner_id AND NOT x.trashed AND (
                             x.project_id = ?{param}
                             OR EXISTS(SELECT 1 FROM ticket_documents d
                                       JOIN tickets t ON t.id = d.ticket_id
                                       WHERE d.document_id = x.id AND NOT t.trashed AND t.project_id = ?{param})
                             OR EXISTS(SELECT 1 FROM plan_documents d
                                       WHERE d.document_id = x.id
                                         AND d.plan_id IN (SELECT plan_id FROM project_plans))
                         )
                     ))
                 )
             )"
        );
    }
    if !query.types.is_empty() {
        let types_json = serde_json::to_string(
            &query
                .types
                .iter()
                .map(|kind| kind.as_str())
                .collect::<Vec<_>>(),
        )?;
        values.push(types_json.into());
        let param = values.len();
        let _ = write!(
            sql,
            " AND a.type IN (SELECT value FROM json_each(?{param}))"
        );
    }
    if let Some(ticket_id) = &query.ticket_id {
        values.push(ticket_id.clone().into());
        let param = values.len();
        let _ = write!(
            sql,
            " AND EXISTS(SELECT 1 FROM artifact_references r \
             JOIN tickets t ON t.id = r.owner_id AND NOT t.trashed \
             WHERE r.artifact_id = a.id AND r.owner_kind = 'ticket' \
               AND (t.id = ?{param} OR t.reference = ?{param} COLLATE NOCASE))"
        );
    }
    if let Some(plan_id) = &query.plan_id {
        values.push(plan_id.clone().into());
        let param = values.len();
        let _ = write!(
            sql,
            " AND EXISTS(SELECT 1 FROM artifact_references r \
             JOIN plans p ON p.id = r.owner_id \
             WHERE r.artifact_id = a.id AND r.owner_kind = 'plan' AND p.id = ?{param})"
        );
    }
    let mut ascii_tags = BTreeSet::new();
    for wanted in &query.tags {
        if wanted.is_ascii() {
            ascii_tags.insert(wanted.to_ascii_lowercase());
        }
    }
    for wanted in ascii_tags {
        values.push(wanted.into());
        let param = values.len();
        let _ = write!(
            sql,
            " AND EXISTS(SELECT 1 FROM artifact_tags t \
             WHERE t.artifact_id = a.id AND lower(t.tag_name) = ?{param})"
        );
    }
    let materialized = if materialize_filtered {
        "MATERIALIZED "
    } else {
        ""
    };
    let _ = write!(
        sql,
        "), with_origin(id, origin) AS (
             SELECT a.id, {WINNING_ORIGIN_SQL} AS origin
             FROM prefiltered a
             JOIN artifact_versions v ON v.id = a.current_version_id
         ), filtered(id, changed_at) AS {materialized}(
             SELECT id, json_extract(origin, '$.created_at') AS changed_at
             FROM with_origin
             WHERE 1 = 1"
    );
    if let Some(author) = &query.author {
        values.push(author.clone().into());
        let param = values.len();
        let _ = write!(sql, " AND COALESCE({ORIGIN_AGENT_SQL}, '') = ?{param}");
    }
    if let Some(since) = &query.changed_since {
        values.push(since.clone().into());
        let param = values.len();
        let _ = write!(sql, " AND json_extract(origin, '$.created_at') >= ?{param}");
    }
    if let Some(until) = &query.changed_until
        && until.is_ascii()
    {
        values.push(until.clone().into());
        let param = values.len();
        let _ = write!(
            sql,
            " AND substr(json_extract(origin, '$.created_at'), 1, length(?{param})) <= ?{param}"
        );
    }
    sql.push(')');
    Ok(sql)
}

fn project_filter_empty(tx: &Connection, query: &ArtifactLibraryQuery) -> Result<bool, Error> {
    let Some(project_id) = &query.project_id else {
        return Ok(false);
    };
    if query.view == ArtifactLibraryView::Unassigned {
        return Ok(true);
    }
    let exists: bool = tx
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM projects WHERE id = ?1)")?
        .query_row([project_id], |row| row.get(0))?;
    Ok(!exists)
}

fn paged_ids(tx: &Connection, query: &ArtifactLibraryQuery) -> Result<(Vec<String>, u32), Error> {
    if project_filter_empty(tx, query)? {
        return Ok((Vec::new(), 0));
    }
    let mut values: Vec<Value> = Vec::new();
    let mut sql = build_filtered_ctes(query, &mut values, true)?;
    values.push(query.limit.into());
    let limit_param = values.len();
    values.push(query.offset.into());
    let offset_param = values.len();
    let _ = write!(
        sql,
        ", total AS (SELECT COUNT(*) AS n FROM filtered),
         page AS (
             SELECT id, changed_at FROM filtered
             ORDER BY changed_at DESC, id ASC
             LIMIT ?{limit_param} OFFSET ?{offset_param}
         )
         SELECT p.id, t.n FROM total t LEFT JOIN page p ON 1
         ORDER BY p.changed_at DESC, p.id ASC"
    );
    let mut statement = tx.prepare_cached(&sql)?;
    let mut rows = statement.query(params_from_iter(values))?;
    let mut ids = Vec::new();
    let mut total = 0_u32;
    while let Some(row) = rows.next()? {
        total = row.get(1)?;
        if let Some(id) = row.get::<_, Option<String>>(0)? {
            ids.push(id);
        }
    }
    Ok((ids, total))
}

/// Fast pre-filter for `artifact_library` when Rust-side text or non-ASCII matching is also needed.
fn prefilter_ids(tx: &Connection, query: &ArtifactLibraryQuery) -> Result<Vec<String>, Error> {
    if project_filter_empty(tx, query)? {
        return Ok(Vec::new());
    }
    let mut values: Vec<Value> = Vec::new();
    let mut sql = build_filtered_ctes(query, &mut values, false)?;
    sql.push_str(" SELECT id FROM filtered");
    let mut statement = tx.prepare_cached(&sql)?;
    let ids = statement
        .query_map(params_from_iter(values), |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ids)
}

impl Workspace {
    /// Set an Artifact aside or bring it back. Nothing else about it changes: versions,
    /// tags, acceptances, links and favorites stay, and its links still open.
    pub fn set_artifact_archived(&mut self, id: &str, archived: bool) -> Result<Artifact, Error> {
        write_scope::run(&self.connection, |tx| {
            let mut artifact = artifacts::read_artifact(tx, id, None)?;
            tx.prepare_cached("UPDATE artifacts SET archived=?2 WHERE id=?1 AND archived<>?2")?
                .execute(params![id, archived])?;
            artifact.archived = archived;
            Ok(artifact)
        })
    }

    /// Set or clear the person's own mark.
    pub fn set_artifact_favorite(&mut self, id: &str, favorite: bool) -> Result<Artifact, Error> {
        write_scope::run(&self.connection, |tx| {
            let mut artifact = artifacts::read_artifact(tx, id, None)?;
            tx.prepare_cached(if favorite {
                "INSERT OR IGNORE INTO artifact_favorites(artifact_id) VALUES (?1)"
            } else {
                "DELETE FROM artifact_favorites WHERE artifact_id=?1"
            })?
            .execute([id])?;
            artifact.favorite = favorite;
            Ok(artifact)
        })
    }

    /// One page of the library, newest change first. Each Artifact appears once.
    pub fn artifact_library(
        &self,
        query: &ArtifactLibraryQuery,
    ) -> Result<ArtifactLibraryPage, Error> {
        let query = &query.recorded();
        let files = self.attachment_directory()?;
        let words: Vec<String> = query
            .text
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        let sql_only = query.text.trim().is_empty()
            && query.tags.iter().all(|tag| tag.is_ascii())
            && query.changed_until.as_deref().is_none_or(str::is_ascii);
        read_scope::run(&self.connection, |tx| {
            let (mut entries, total) = if sql_only {
                let (page_ids, total) = paged_ids(tx, query)?;
                if page_ids.is_empty() {
                    return Ok(ArtifactLibraryPage {
                        entries: Vec::new(),
                        total,
                    });
                }
                let page_ids_json = serde_json::to_string(&page_ids)?;
                let mut by_id = entries(tx, Some(&page_ids_json))?;
                let mut page_entries: Vec<_> = page_ids
                    .into_iter()
                    .filter_map(|id| by_id.remove(&id))
                    .collect();
                page_entries.sort_by(|a, b| (&b.changed_at, &a.id).cmp(&(&a.changed_at, &b.id)));
                (page_entries, total)
            } else {
                let scoped = prefilter_ids(tx, query)?;
                if scoped.is_empty() {
                    return Ok(ArtifactLibraryPage::default());
                }
                let ids_json = serde_json::to_string(&scoped)?;
                let mut entries: Vec<_> = entries(tx, Some(&ids_json))?
                    .into_values()
                    .filter(|entry| query.matches(entry, &words))
                    .collect();
                entries.sort_by(|a, b| (&b.changed_at, &a.id).cmp(&(&a.changed_at, &b.id)));
                let total = u32::try_from(entries.len()).unwrap_or(u32::MAX);
                let entries: Vec<_> = entries
                    .into_iter()
                    .skip(query.offset as usize)
                    .take(query.limit as usize)
                    .collect();
                (entries, total)
            };
            read_members(tx, &files, entries.iter_mut())?;
            Ok(ArtifactLibraryPage { entries, total })
        })
    }

    /// The open and unfinished attempts that match the library's query, newest first and
    /// unpaged. An attempt is matched as its Artifact is, but by who is writing it and when
    /// it last did. One for a new Artifact has only its title, type and author.
    pub fn artifact_library_attempts(
        &self,
        query: &ArtifactLibraryQuery,
    ) -> Result<Vec<ArtifactLibraryAttempt>, Error> {
        let query = &query.recorded();
        let files = self.attachment_directory()?;
        let words: Vec<String> = query
            .text
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        read_scope::run(&self.connection, |tx| {
            let mut attempts = self.artifact_attempts(None)?;
            // A New Design shows with its first screen.
            let mut unseen = HashSet::new();
            for attempt in &attempts {
                if attempt.artifact_id.is_none()
                    && attempt.done == 0
                    && crate::design_messages::is_new_attempt(tx, &attempt.id)?
                {
                    unseen.insert(attempt.id.clone());
                }
            }
            attempts.retain(|attempt| !unseen.contains(&attempt.id));
            if attempts.is_empty() {
                return Ok(Vec::new());
            }
            let scoped: Vec<&str> = attempts
                .iter()
                .filter_map(|attempt| attempt.artifact_id.as_deref())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let mut entries = if scoped.is_empty() {
                HashMap::new()
            } else {
                let ids_json = serde_json::to_string(&scoped)?;
                entries(tx, Some(&ids_json))?
            };
            attempts.retain(|attempt| {
                let mut matched = attempt
                    .artifact_id
                    .as_ref()
                    .and_then(|id| entries.get(id))
                    .cloned()
                    .unwrap_or_else(|| unsaved_entry(attempt));
                matched.author.clone_from(&attempt.agent);
                matched.changed_at.clone_from(&attempt.last_activity_at);
                query.matches(&matched, &words)
            });
            let selected: HashSet<_> = attempts
                .iter()
                .filter_map(|attempt| attempt.artifact_id.as_ref())
                .collect();
            read_members(
                tx,
                &files,
                entries
                    .values_mut()
                    .filter(|entry| selected.contains(&entry.id)),
            )?;
            Ok(attempts
                .into_iter()
                .map(|attempt| {
                    let entry = attempt
                        .artifact_id
                        .as_ref()
                        .and_then(|id| entries.get(id))
                        .cloned();
                    ArtifactLibraryAttempt { attempt, entry }
                })
                .collect())
        })
    }

    /// The values the library's filter menus offer.
    pub fn artifact_library_filters(&self) -> Result<ArtifactLibraryFilters, Error> {
        read_scope::run(&self.connection, |tx| {
            let mut authors = Vec::new();
            let mut by_person = false;
            let mut any_active = false;
            {
                let mut statement = tx.prepare_cached(&format!(
                    "WITH active_origins(origin) AS (
                         SELECT {WINNING_ORIGIN_SQL}
                         FROM artifacts a
                         JOIN artifact_versions v ON v.id = a.current_version_id
                         WHERE a.archived = 0
                     )
                     SELECT DISTINCT {ORIGIN_AGENT_SQL} AS author
                     FROM active_origins
                     ORDER BY author"
                ))?;
                let mut rows = statement.query([])?;
                while let Some(row) = rows.next()? {
                    any_active = true;
                    match row.get::<_, Option<String>>(0)? {
                        Some(author) => authors.push(author),
                        None => by_person = true,
                    }
                }
            }
            if !any_active {
                return Ok(ArtifactLibraryFilters::default());
            }
            let tags = tx
                .prepare_cached(
                    "SELECT DISTINCT t.tag_name
                     FROM artifact_tags t
                     JOIN artifacts a ON a.id = t.artifact_id
                     JOIN artifact_versions v ON v.id = a.current_version_id
                     WHERE a.archived = 0
                     ORDER BY t.tag_name",
                )?
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let mut tickets = Vec::new();
            let mut plans = Vec::new();
            let mut projects = Vec::new();
            {
                let mut statement = tx.prepare_cached(
                    "WITH active_links(owner_kind, owner_id) AS MATERIALIZED (
                         SELECT DISTINCT r.owner_kind, r.owner_id
                         FROM artifacts a
                         JOIN artifact_versions v ON v.id = a.current_version_id
                         JOIN artifact_references r ON r.artifact_id = a.id
                         WHERE a.archived = 0
                           AND r.owner_kind IN ('ticket', 'plan', 'document')
                     ),
                     plan_projects(plan_id, project_id) AS MATERIALIZED (
                         SELECT DISTINCT plan_id, project_id FROM tickets
                         WHERE plan_id IS NOT NULL AND NOT trashed AND project_id IS NOT NULL
                     ),
                     project_ids(id) AS (
                         SELECT t.project_id FROM active_links l
                         JOIN tickets t ON t.id = l.owner_id AND NOT t.trashed
                         WHERE l.owner_kind = 'ticket' AND t.project_id IS NOT NULL
                         UNION
                         SELECT pp.project_id FROM active_links l
                         JOIN plan_projects pp ON pp.plan_id = l.owner_id
                         WHERE l.owner_kind = 'plan'
                         UNION
                         SELECT t.project_id FROM active_links l
                         JOIN documents x ON x.id = l.owner_id AND NOT x.trashed
                         JOIN ticket_documents d ON d.document_id = x.id
                         JOIN tickets t ON t.id = d.ticket_id AND NOT t.trashed
                         WHERE l.owner_kind = 'document' AND t.project_id IS NOT NULL
                         UNION
                         SELECT pp.project_id FROM active_links l
                         JOIN documents x ON x.id = l.owner_id AND NOT x.trashed
                         JOIN plan_documents d ON d.document_id = x.id
                         JOIN plan_projects pp ON pp.plan_id = d.plan_id
                         WHERE l.owner_kind = 'document'
                         UNION
                         SELECT x.project_id FROM active_links l
                         JOIN documents x ON x.id = l.owner_id AND NOT x.trashed
                         WHERE l.owner_kind = 'document' AND x.project_id IS NOT NULL
                     )
                     SELECT kind, id, label FROM (
                         SELECT 'ticket' AS kind, t.id AS id, t.reference AS label
                         FROM active_links l
                         JOIN tickets t ON t.id = l.owner_id AND NOT t.trashed
                         WHERE l.owner_kind = 'ticket'
                         UNION ALL
                         SELECT 'plan', p.id, p.name
                         FROM active_links l
                         JOIN plans p ON p.id = l.owner_id
                         WHERE l.owner_kind = 'plan'
                         UNION ALL
                         SELECT 'project', pr.id, pr.name
                         FROM project_ids pi
                         JOIN projects pr ON pr.id = pi.id
                     )
                     ORDER BY kind, label, id",
                )?;
                let mut rows = statement.query([])?;
                while let Some(row) = rows.next()? {
                    let id: String = row.get(1)?;
                    let label: String = row.get(2)?;
                    match row.get::<_, String>(0)?.as_str() {
                        "ticket" => tickets.push(ArtifactTicketLink {
                            id,
                            reference: label,
                        }),
                        "plan" => plans.push(ArtifactPlanLink { id, name: label }),
                        _ => projects.push(ArtifactProject { id, name: label }),
                    }
                }
            }
            Ok(ArtifactLibraryFilters {
                authors,
                by_person,
                tags,
                tickets,
                plans,
                projects,
            })
        })
    }
}
