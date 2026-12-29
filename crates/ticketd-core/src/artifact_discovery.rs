//! Finding the Artifact a handoff belongs to, before anything is written.
//!
//! This is the one place the matching rule lives; adapters only present the result. An
//! explicit target is followed or reported missing. Otherwise one active Artifact
//! directly linked to a named record may be continued. Related work and word matches are
//! suggestions a person chooses from. Only saved Artifacts, references and the links
//! between records are read: never a Chat, its messages or its private Files.
//! Archived Artifacts are left out unless a target names one.
//!
//! Every list here is read whole. A lookup that could not cover its scope never reports
//! a unique match or an empty one.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::{
    ArtifactCandidate, ArtifactOwner, ArtifactTarget, ArtifactType, Error, Workspace,
    artifact_links, artifacts, read_scope,
};

/// What the Agent was told about the handoff.
#[derive(Debug, Clone, Default)]
pub struct ArtifactLookup {
    /// Artifact IDs, version IDs or `ticketd://artifact/` links the person chose. With any
    /// of these, nothing else is consulted.
    pub targets: Vec<String>,
    /// A ticket reference.
    pub ticket: Option<String>,
    pub plan: Option<String>,
    pub document: Option<String>,
    /// Words for the intended outcome, matched against titles, summaries and tags.
    pub query: Option<String>,
    /// The deliverable type wanted.
    pub artifact_type: Option<ArtifactType>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactLookupOutcome {
    /// Revise `artifact_id` from `expected_version_id`.
    Continue,
    /// Several Artifacts are directly named; the person chooses.
    Choose,
    /// Only related or look-alike work was found; the person chooses, even with one.
    Suggest,
    /// The complete search found nothing; a new Artifact may be saved.
    New,
    /// The search did not cover its scope, so nothing is established.
    Incomplete,
    /// An explicit target is not here; nothing is offered in its place.
    Missing,
    /// The one match has competing current versions; the person chooses between them.
    Unresolved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactMatchKind {
    Target,
    Direct,
    Related,
    Workspace,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactMatch {
    pub artifact_id: String,
    pub title: String,
    pub summary: Option<String>,
    #[serde(rename = "type")]
    pub artifact_type: ArtifactType,
    /// Absent, with `number`, while current is unresolved.
    pub current_version_id: Option<String>,
    pub number: Option<u32>,
    /// The competing versions while current is unresolved.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub versions: Vec<ArtifactCandidate>,
    #[serde(rename = "match")]
    pub kind: ArtifactMatchKind,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactDiscovery {
    pub outcome: ArtifactLookupOutcome,
    pub reason: String,
    /// Set for `continue` and `unresolved`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artifact_id: Option<String>,
    /// The current version to revise from. Set only for `continue`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_version_id: Option<String>,
    /// The version an explicit target pinned, which may be older than current.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reviewed_version_id: Option<String>,
    pub candidates: Vec<ArtifactMatch>,
    /// Targets or linked Artifact IDs that are not in this Workspace.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
}

impl ArtifactDiscovery {
    fn new(
        outcome: ArtifactLookupOutcome,
        reason: impl Into<String>,
        candidates: Vec<ArtifactMatch>,
    ) -> Self {
        Self {
            outcome,
            reason: reason.into(),
            artifact_id: None,
            expected_version_id: None,
            reviewed_version_id: None,
            candidates,
            missing: Vec::new(),
        }
    }

    /// The single settled match: continue it, unless its current is unresolved.
    fn single(found: ArtifactMatch, reason: &str) -> Self {
        let artifact_id = Some(found.artifact_id.clone());
        let expected_version_id = found.current_version_id.clone();
        let (outcome, reason) = if expected_version_id.is_some() {
            (ArtifactLookupOutcome::Continue, reason.to_owned())
        } else {
            (
                ArtifactLookupOutcome::Unresolved,
                format!(
                    "{reason}, but its current version is unresolved; ask which of its versions to continue"
                ),
            )
        };
        Self {
            artifact_id,
            expected_version_id,
            ..Self::new(outcome, reason, vec![found])
        }
    }
}

/// An Artifact as stored, before it is known to matter.
struct Saved {
    id: String,
    title: String,
    summary: Option<String>,
    artifact_type: ArtifactType,
    /// Out of ordinary search. An explicit target still reaches it.
    archived: bool,
}

impl Saved {
    fn matched(
        self,
        tx: &Connection,
        kind: ArtifactMatchKind,
        reason: String,
    ) -> Result<ArtifactMatch, Error> {
        let (current_version_id, number, versions) =
            match artifact_links::resolve(tx, &self.id, None)? {
                ArtifactTarget::Version { version_id, number } => {
                    (Some(version_id), Some(number), Vec::new())
                }
                ArtifactTarget::Unresolved { candidates } => (None, None, candidates),
                // Current is never released.
                ArtifactTarget::Released { .. } | ArtifactTarget::Missing => {
                    (None, None, Vec::new())
                }
            };
        Ok(ArtifactMatch {
            artifact_id: self.id,
            title: self.title,
            summary: self.summary,
            artifact_type: self.artifact_type,
            current_version_id,
            number,
            versions,
            kind,
            reason,
        })
    }
}

fn saved(tx: &Connection, id: &str) -> Result<Option<Saved>, Error> {
    Ok(tx
        .prepare_cached("SELECT id, title, summary, type, archived FROM artifacts WHERE id=?1")?
        .query_row([id], saved_row)
        .optional()?)
}

fn saved_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Saved> {
    Ok(Saved {
        id: row.get(0)?,
        title: row.get(1)?,
        summary: row.get(2)?,
        artifact_type: artifacts::artifact_type(row, 3)?,
        archived: row.get(4)?,
    })
}

/// Follow one explicit target to its Artifact and the version it pins.
fn follow(tx: &Connection, target: &str) -> Result<Option<(Saved, Option<String>)>, Error> {
    let name = match target.strip_prefix("ticketd://") {
        Some(_) => match target.strip_prefix(&artifact_links::uri_prefix(tx)?) {
            Some(name) => name,
            // Another Workspace's link, or a link to something else.
            None => return Ok(None),
        },
        None => target,
    };
    let (id, pin) = artifact_links::split(name);
    let (artifact, pin) = match saved(tx, id)? {
        Some(artifact) => (artifact, pin.map(str::to_owned)),
        // Not an Artifact ID: perhaps a version ID.
        None => {
            let owner: Option<String> = tx
                .prepare_cached("SELECT artifact_id FROM artifact_versions WHERE id=?1")?
                .query_row([name], |row| row.get(0))
                .optional()?;
            let Some(artifact) = owner.map(|owner| saved(tx, &owner)).transpose()?.flatten() else {
                return Ok(None);
            };
            (artifact, Some(name.to_owned()))
        }
    };
    if let Some(version) = &pin
        && artifact_links::version_number(tx, &artifact.id, version)?.is_none()
    {
        return Ok(None);
    }
    Ok(Some((artifact, pin)))
}

fn chosen(tx: &Connection, targets: &[String]) -> Result<ArtifactDiscovery, Error> {
    let mut found: Vec<ArtifactMatch> = Vec::new();
    let mut pins: Vec<Option<String>> = Vec::new();
    let mut missing = Vec::new();
    for target in targets {
        let Some((artifact, pin)) = follow(tx, target)? else {
            missing.push(target.clone());
            continue;
        };
        pins.push(pin);
        if found.iter().all(|other| other.artifact_id != artifact.id) {
            found.push(artifact.matched(
                tx,
                ArtifactMatchKind::Target,
                "named by the person".into(),
            )?);
        }
    }
    if !missing.is_empty() {
        return Ok(ArtifactDiscovery {
            missing,
            ..ArtifactDiscovery::new(
                ArtifactLookupOutcome::Missing,
                "a named target is not in this Workspace; say so instead of using another Artifact",
                found,
            )
        });
    }
    if found.len() > 1 {
        return Ok(ArtifactDiscovery::new(
            ArtifactLookupOutcome::Choose,
            "the targets name different Artifacts; ask which one to continue",
            found,
        ));
    }
    // Different pins of one Artifact settle no single reviewed version.
    pins.dedup();
    let reviewed = match pins.as_slice() {
        [pin] => pin.clone(),
        _ => None,
    };
    let found = found
        .pop()
        .ok_or_else(|| Error::Artifact("give at least one Artifact target".into()))?;
    Ok(ArtifactDiscovery {
        reviewed_version_id: reviewed,
        ..ArtifactDiscovery::single(found, "the person named this Artifact")
    })
}

/// A ticket, Plan or Document.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Record {
    kind: &'static str,
    id: String,
}

fn label(tx: &Connection, record: &Record) -> Result<String, Error> {
    let (sql, prefix) = match record.kind {
        "ticket" => ("SELECT reference FROM tickets WHERE id=?1", "ticket"),
        "plan" => ("SELECT name FROM plans WHERE id=?1", "Plan"),
        _ => ("SELECT title FROM documents WHERE id=?1", "Document"),
    };
    let name: Option<String> = tx
        .prepare_cached(sql)?
        .query_row([&record.id], |row| row.get(0))
        .optional()?;
    Ok(format!(
        "{prefix} {}",
        name.as_deref().unwrap_or(&record.id)
    ))
}

fn label_cached(
    tx: &Connection,
    cache: &mut HashMap<Record, String>,
    record: &Record,
) -> Result<String, Error> {
    if let Some(existing) = cache.get(record) {
        return Ok(existing.clone());
    }
    let resolved = label(tx, record)?;
    cache.insert(record.clone(), resolved.clone());
    Ok(resolved)
}

fn texts(tx: &Connection, sql: &str, id: &str) -> Result<Vec<String>, Error> {
    Ok(tx
        .prepare_cached(sql)?
        .query_map(params![id], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

/// The Artifacts the record itself refers to.
fn direct(tx: &Connection, record: &Record) -> Result<Vec<String>, Error> {
    Ok(tx
        .prepare_cached(
            "SELECT DISTINCT artifact_id FROM artifact_references
             WHERE owner_kind=?1 AND owner_id=?2 ORDER BY artifact_id",
        )?
        .query_map(params![record.kind, record.id], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

/// The Artifacts that a record's Activities, updates and evidence cite.
fn cited(tx: &Connection, record: &Record) -> Result<Vec<String>, Error> {
    let sql = match record.kind {
        "ticket" => {
            "SELECT DISTINCT artifact_id FROM artifact_references
             WHERE (owner_kind='activity' AND owner_id IN (SELECT id FROM activities WHERE ticket_id=?1))
                OR (owner_kind='evidence' AND owner_id IN (SELECT id FROM evidence WHERE ticket_id=?1))"
        }
        "plan" => {
            "SELECT DISTINCT artifact_id FROM artifact_references
             WHERE (owner_kind='plan_update' AND owner_id IN (SELECT id FROM plan_updates WHERE plan_id=?1))
                OR (owner_kind='plan_evidence' AND owner_id IN (SELECT id FROM plan_evidence WHERE plan_id=?1))"
        }
        _ => return Ok(Vec::new()),
    };
    texts(tx, sql, &record.id)
}

/// The tickets, Plans and Documents one link away from a record.
fn neighbors(tx: &Connection, record: &Record) -> Result<Vec<Record>, Error> {
    let queries: &[(&str, &str)] = match record.kind {
        "ticket" => &[
            (
                "plan",
                "SELECT plan_id FROM tickets WHERE id=?1 AND plan_id IS NOT NULL",
            ),
            (
                "ticket",
                "SELECT id FROM tickets WHERE id<>?1
                   AND plan_id=(SELECT plan_id FROM tickets WHERE id=?1)",
            ),
            (
                "ticket",
                "SELECT dependent_id FROM dependencies WHERE blocker_id=?1
                 UNION SELECT blocker_id FROM dependencies WHERE dependent_id=?1
                 UNION SELECT child_id FROM ticket_parents WHERE parent_id=?1
                 UNION SELECT parent_id FROM ticket_parents WHERE child_id=?1
                 UNION SELECT target_id FROM contextual_relationships WHERE source_id=?1
                 UNION SELECT source_id FROM contextual_relationships WHERE target_id=?1
                 UNION SELECT canonical_id FROM duplicate_tickets WHERE source_id=?1
                 UNION SELECT source_id FROM duplicate_tickets WHERE canonical_id=?1",
            ),
            (
                "document",
                "SELECT document_id FROM ticket_documents WHERE ticket_id=?1
                 UNION SELECT supporting_document_id FROM activities
                   WHERE ticket_id=?1 AND supporting_document_id IS NOT NULL
                 UNION SELECT target_id FROM context_mentions
                   WHERE source_id=?1 AND target_id IN (SELECT id FROM documents)",
            ),
        ],
        "plan" => &[
            ("ticket", "SELECT id FROM tickets WHERE plan_id=?1"),
            (
                "document",
                "SELECT document_id FROM plan_documents WHERE plan_id=?1
                 UNION SELECT spec_document_id FROM plans
                   WHERE id=?1 AND spec_document_id IS NOT NULL
                 UNION SELECT supporting_document_id FROM plan_updates
                   WHERE plan_id=?1 AND supporting_document_id IS NOT NULL",
            ),
        ],
        _ => &[
            (
                "ticket",
                "SELECT ticket_id FROM ticket_documents WHERE document_id=?1
                 UNION SELECT ticket_id FROM activities WHERE supporting_document_id=?1
                 UNION SELECT source_id FROM context_mentions
                   WHERE target_id=?1 AND source_id IN (SELECT id FROM tickets)",
            ),
            (
                "plan",
                "SELECT plan_id FROM plan_documents WHERE document_id=?1
                 UNION SELECT id FROM plans WHERE spec_document_id=?1
                 UNION SELECT plan_id FROM plan_updates WHERE supporting_document_id=?1",
            ),
        ],
    };
    let mut found = Vec::new();
    for (kind, sql) in queries {
        found.extend(
            texts(tx, sql, &record.id)?
                .into_iter()
                .map(|id| Record { kind, id }),
        );
    }
    Ok(found)
}

/// Artifact IDs reached through work around the named records, with why.
fn related(tx: &Connection, named: &[Record]) -> Result<BTreeMap<String, String>, Error> {
    let mut found = BTreeMap::new();
    let mut labels = HashMap::new();
    for record in named {
        for id in cited(tx, record)? {
            if let std::collections::btree_map::Entry::Vacant(entry) = found.entry(id) {
                let record_label = label_cached(tx, &mut labels, record)?;
                entry.insert(format!(
                    "cited by an Activity or evidence of {record_label}, not linked to it"
                ));
            }
        }
    }
    let mut neighbor_pairs = Vec::<(usize, Record)>::new();
    let mut tickets = BTreeSet::<String>::new();
    let mut plans = BTreeSet::<String>::new();
    let mut documents = BTreeSet::<String>::new();
    for (record_index, record) in named.iter().enumerate() {
        for neighbor in neighbors(tx, record)? {
            if named.contains(&neighbor) {
                continue;
            }
            match neighbor.kind {
                "ticket" => {
                    tickets.insert(neighbor.id.clone());
                }
                "plan" => {
                    plans.insert(neighbor.id.clone());
                }
                _ => {
                    documents.insert(neighbor.id.clone());
                }
            }
            neighbor_pairs.push((record_index, neighbor));
        }
    }
    if neighbor_pairs.is_empty() {
        return Ok(found);
    }
    let mut direct_by_owner = HashMap::<(&'static str, String), Vec<String>>::new();
    for (kind, ids) in [
        ("ticket", &tickets),
        ("plan", &plans),
        ("document", &documents),
    ] {
        if ids.is_empty() {
            continue;
        }
        let ids_json = serde_json::to_string(ids)?;
        let mut stmt = tx.prepare_cached(
            "SELECT DISTINCT owner_id, artifact_id FROM artifact_references
             WHERE owner_kind = ?1 AND owner_id IN (SELECT DISTINCT value FROM json_each(?2))
             ORDER BY owner_id, artifact_id",
        )?;
        let mut rows = stmt.query(params![kind, ids_json])?;
        while let Some(row) = rows.next()? {
            direct_by_owner
                .entry((kind, row.get(0)?))
                .or_default()
                .push(row.get(1)?);
        }
    }
    let mut cited_by_owner = HashMap::<(&'static str, String), Vec<String>>::new();
    if !tickets.is_empty() {
        let ids_json = serde_json::to_string(&tickets)?;
        let mut stmt = tx.prepare_cached(
            "SELECT a.ticket_id, r.artifact_id
             FROM activities a
             JOIN artifact_references r ON r.owner_kind = 'activity' AND r.owner_id = a.id
             WHERE a.ticket_id IN (SELECT DISTINCT value FROM json_each(?1))
             UNION
             SELECT e.ticket_id, r.artifact_id
             FROM evidence e
             JOIN artifact_references r ON r.owner_kind = 'evidence' AND r.owner_id = e.id
             WHERE e.ticket_id IN (SELECT DISTINCT value FROM json_each(?1))",
        )?;
        let mut rows = stmt.query([&ids_json])?;
        while let Some(row) = rows.next()? {
            cited_by_owner
                .entry(("ticket", row.get(0)?))
                .or_default()
                .push(row.get(1)?);
        }
    }
    if !plans.is_empty() {
        let ids_json = serde_json::to_string(&plans)?;
        let mut stmt = tx.prepare_cached(
            "SELECT u.plan_id, r.artifact_id
             FROM plan_updates u
             JOIN artifact_references r ON r.owner_kind = 'plan_update' AND r.owner_id = u.id
             WHERE u.plan_id IN (SELECT DISTINCT value FROM json_each(?1))
             UNION
             SELECT e.plan_id, r.artifact_id
             FROM plan_evidence e
             JOIN artifact_references r ON r.owner_kind = 'plan_evidence' AND r.owner_id = e.id
             WHERE e.plan_id IN (SELECT DISTINCT value FROM json_each(?1))",
        )?;
        let mut rows = stmt.query([&ids_json])?;
        while let Some(row) = rows.next()? {
            cited_by_owner
                .entry(("plan", row.get(0)?))
                .or_default()
                .push(row.get(1)?);
        }
    }
    for (record_index, neighbor) in neighbor_pairs {
        let key = (neighbor.kind, neighbor.id.clone());
        let direct_ids = direct_by_owner.get(&key).map_or(&[][..], Vec::as_slice);
        let cited_ids = cited_by_owner.get(&key).map_or(&[][..], Vec::as_slice);
        for id in direct_ids.iter().chain(cited_ids) {
            if !found.contains_key(id) {
                let neighbor_label = label_cached(tx, &mut labels, &neighbor)?;
                let record_label = label_cached(tx, &mut labels, &named[record_index])?;
                found.insert(
                    id.clone(),
                    format!("linked from {neighbor_label}, which is related to {record_label}"),
                );
            }
        }
    }
    Ok(found)
}

const COMMON_WORDS: [&str; 10] = [
    "a", "an", "and", "for", "in", "of", "on", "the", "to", "with",
];

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty() && !COMMON_WORDS.contains(word))
        .map(str::to_owned)
        .collect()
}

/// The same word, or one that only adds an ending to the other ("prototype", "prototypes").
fn alike(a: &str, b: &str) -> bool {
    a == b || (a.len().min(b.len()) >= 4 && (a.starts_with(b) || b.starts_with(a)))
}

/// Every Artifact whose title, summary or tags share a word with the query. Member
/// filenames are not looked at: a shared filename joins nothing.
fn matching_words(tx: &Connection, query: &[String]) -> Result<Vec<(Saved, String)>, Error> {
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let all = tx
        .prepare_cached(
            "SELECT id, title, summary, type, archived,
                    (SELECT group_concat(tag_name, ' ') FROM artifact_tags WHERE artifact_id=artifacts.id)
             FROM artifacts WHERE NOT archived",
        )?
        .query_map([], |row| Ok((saved_row(row)?, row.get::<_, Option<String>>(5)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut found = Vec::new();
    for (artifact, tags) in all {
        let text = words(&format!(
            "{} {} {}",
            artifact.title,
            artifact.summary.as_deref().unwrap_or_default(),
            tags.as_deref().unwrap_or_default()
        ));
        let shared: Vec<&str> = query
            .iter()
            .filter(|word| text.iter().any(|other| alike(word, other)))
            .map(String::as_str)
            .collect();
        if !shared.is_empty() {
            let reason = format!("its title, summary or tags mention {}", shared.join(", "));
            found.push((shared.len(), artifact, reason));
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
    Ok(found
        .into_iter()
        .map(|(_, artifact, reason)| (artifact, reason))
        .collect())
}

fn searched(
    tx: &Connection,
    named: &[Record],
    lookup: &ArtifactLookup,
) -> Result<ArtifactDiscovery, Error> {
    let wanted = lookup.artifact_type;
    let compatible = |artifact: &Saved| wanted.is_none_or(|kind| kind == artifact.artifact_type);

    let mut linked: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for record in named {
        for id in direct(tx, record)? {
            linked.entry(id).or_default().push(label(tx, record)?);
        }
    }
    let mut matches = Vec::new();
    let mut other_type = Vec::new();
    let mut missing = Vec::new();
    for (id, records) in &linked {
        let Some(artifact) = saved(tx, id)? else {
            missing.push(id.clone());
            continue;
        };
        if artifact.archived {
            continue;
        }
        let records = records.join(" and ");
        if compatible(&artifact) {
            let reason = format!("linked directly to {records}");
            matches.push(artifact.matched(tx, ArtifactMatchKind::Direct, reason)?);
        } else {
            let reason = format!("linked directly to {records}, with another type");
            other_type.push(artifact.matched(tx, ArtifactMatchKind::Direct, reason)?);
        }
    }

    if matches.len() > 1 {
        return Ok(ArtifactDiscovery {
            missing,
            ..ArtifactDiscovery::new(
                ArtifactLookupOutcome::Choose,
                "several Artifacts are linked directly; ask which one to continue",
                matches,
            )
        });
    }
    if !missing.is_empty() {
        matches.extend(other_type);
        return Ok(ArtifactDiscovery {
            missing,
            ..ArtifactDiscovery::new(
                ArtifactLookupOutcome::Incomplete,
                "a directly linked Artifact is not in this Workspace yet, so no match is established",
                matches,
            )
        });
    }
    if let Some(found) = matches.pop() {
        return Ok(ArtifactDiscovery::single(
            found,
            "the only Artifact linked directly",
        ));
    }

    // Nothing linked can simply be continued: gather what a person could choose from.
    let mut candidates = other_type;
    let mut add = |found: ArtifactMatch| {
        if candidates
            .iter()
            .all(|other| other.artifact_id != found.artifact_id)
        {
            candidates.push(found);
        }
    };
    for (id, reason) in related(tx, named)? {
        match saved(tx, &id)? {
            Some(artifact) if artifact.archived => {}
            Some(artifact) => add(artifact.matched(tx, ArtifactMatchKind::Related, reason)?),
            None => missing.push(id),
        }
    }
    let query = words(lookup.query.as_deref().unwrap_or_default());
    for (artifact, reason) in matching_words(tx, &query)? {
        add(artifact.matched(tx, ArtifactMatchKind::Workspace, reason)?);
    }

    let (outcome, reason) = if !candidates.is_empty() {
        (
            ArtifactLookupOutcome::Suggest,
            "nothing linked directly can be continued; ask whether to continue one of these or create another",
        )
    } else if !missing.is_empty() {
        (
            ArtifactLookupOutcome::Incomplete,
            "related work links an Artifact that is not in this Workspace yet",
        )
    } else if query.is_empty()
        && tx
            .prepare_cached("SELECT EXISTS(SELECT 1 FROM artifacts WHERE NOT archived)")?
            .query_row([], |row| row.get(0))?
    {
        (
            ArtifactLookupOutcome::Incomplete,
            "saved Artifacts were not searched; repeat with --query and words for the outcome",
        )
    } else {
        (
            ArtifactLookupOutcome::New,
            "no saved Artifact matches; a new one may be saved",
        )
    };
    Ok(ArtifactDiscovery {
        missing,
        ..ArtifactDiscovery::new(outcome, reason, candidates)
    })
}

impl Workspace {
    /// Decide which saved Artifact, if any, a handoff continues. Reads only, from one
    /// consistent view. Recheck after a person chooses by looking up the chosen ID.
    pub fn find_artifact(&self, lookup: &ArtifactLookup) -> Result<ArtifactDiscovery, Error> {
        read_scope::run(&self.connection, |tx| {
            if !lookup.targets.is_empty() {
                return chosen(tx, &lookup.targets);
            }
            let named = named_records(tx, lookup)?;
            searched(tx, &named, lookup)
        })
    }

    /// Direct-only Artifact matches for `lookup` without searching related records or words.
    pub(crate) fn find_direct_artifacts(
        &self,
        lookup: &ArtifactLookup,
    ) -> Result<Vec<ArtifactMatch>, Error> {
        read_scope::run(&self.connection, |tx| {
            let named = named_records(tx, lookup)?;
            let wanted = lookup.artifact_type;
            let compatible =
                |artifact: &Saved| wanted.is_none_or(|kind| kind == artifact.artifact_type);
            let mut linked: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for record in &named {
                for id in direct(tx, record)? {
                    linked.entry(id).or_default().push(label(tx, record)?);
                }
            }
            let mut matches = Vec::new();
            let mut other_type = Vec::new();
            let mut has_missing = false;
            for (id, records) in &linked {
                let Some(artifact) = saved(tx, id)? else {
                    has_missing = true;
                    continue;
                };
                if artifact.archived {
                    continue;
                }
                let records = records.join(" and ");
                if compatible(&artifact) {
                    let reason = format!("linked directly to {records}");
                    matches.push(artifact.matched(tx, ArtifactMatchKind::Direct, reason)?);
                } else {
                    let reason = format!("linked directly to {records}, with another type");
                    other_type.push(artifact.matched(tx, ArtifactMatchKind::Direct, reason)?);
                }
            }
            if matches.len() > 1 {
                return Ok(matches);
            }
            if has_missing {
                matches.extend(other_type);
                return Ok(matches);
            }
            if !matches.is_empty() {
                return Ok(matches);
            }
            Ok(other_type)
        })
    }
}

fn named_records(tx: &Connection, lookup: &ArtifactLookup) -> Result<Vec<Record>, Error> {
    let owners = [
        lookup.ticket.clone().map(ArtifactOwner::Ticket),
        lookup.plan.clone().map(ArtifactOwner::Plan),
        lookup.document.clone().map(ArtifactOwner::Document),
    ];
    let mut named = Vec::new();
    for owner in owners.into_iter().flatten() {
        let (kind, id) = artifact_links::owner_key(tx, &owner, false)?;
        named.push(Record { kind, id });
    }
    Ok(named)
}
