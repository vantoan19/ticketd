use crate::format::{ChangeToken::Moves, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[
    Table::exported(
        "contextual_relationships",
        "kind, source_id, target_id",
        Moves,
    )
    .legacy_export_order(44),
    Table::exported(
        "dependencies",
        "blocker_id, dependent_id, created_at",
        Moves,
    )
    .legacy_export_order(43),
]);

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::write_scope::{self, WriteScope};
use crate::{Error, Status, Ticket, Workspace, history, ticket_change};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prerequisite {
    pub reference: String,
    pub title: String,
    pub status: Status,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_status: Option<crate::ProjectStatusRef>,
    pub trashed: bool,
    /// Still has to be Done before the ticket that depends on it is Ready.
    #[serde(default = "unresolved_by_default")]
    pub unresolved: bool,
}

fn unresolved_by_default() -> bool {
    true
}

pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch("CREATE TABLE IF NOT EXISTS dependencies (blocker_id TEXT NOT NULL REFERENCES tickets(id), dependent_id TEXT NOT NULL REFERENCES tickets(id), PRIMARY KEY (blocker_id, dependent_id));")?;
    Ok(())
}

/// Whether `to` can be reached from `from` by following dependencies from a
/// blocker to its dependents, as if the optional `excluding` edge (blocker id,
/// dependent id) did not exist. Adding a dependency from `to` to `from` would
/// close a cycle exactly when this is true.
pub(crate) fn reaches(
    connection: &Connection,
    from: &str,
    to: &str,
    excluding: Option<(&str, &str)>,
) -> Result<bool, Error> {
    // Ticket ids are never empty, so an empty pair excludes nothing.
    let (excluded_blocker, excluded_dependent) = excluding.unwrap_or(("", ""));
    Ok(connection
        .prepare_cached(
            "WITH RECURSIVE reachable(id) AS (\
               SELECT dependent_id FROM dependencies \
                 WHERE blocker_id = ?1 AND NOT (blocker_id = ?3 AND dependent_id = ?4) \
               UNION \
               SELECT d.dependent_id FROM dependencies d JOIN reachable ON d.blocker_id = reachable.id \
                 WHERE NOT (d.blocker_id = ?3 AND d.dependent_id = ?4)) \
             SELECT EXISTS(SELECT 1 FROM reachable WHERE id = ?2)",
        )?
        .query_row(
            params![from, to, excluded_blocker, excluded_dependent],
            |row| row.get(0),
        )?)
}

/// Reference chain `from -> ... -> to` following blocker-to-dependent edges,
/// used to explain a refused cycle. Empty when `to` is unreachable.
fn chain(connection: &Connection, from: &str, to: &str) -> Result<Vec<String>, Error> {
    let mut previous: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut queue = std::collections::VecDeque::from([from.to_owned()]);
    let mut statement = connection.prepare(
        "SELECT dependent_id FROM dependencies WHERE blocker_id = ?1 ORDER BY dependent_id",
    )?;
    while let Some(current) = queue.pop_front() {
        if current == to {
            break;
        }
        let next = statement
            .query_map([&current], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        for id in next {
            if id != from && !previous.contains_key(&id) {
                previous.insert(id.clone(), current.clone());
                queue.push_back(id);
            }
        }
    }
    let mut ids = vec![to.to_owned()];
    while let Some(parent) = previous.get(ids.last().map_or("", String::as_str)) {
        ids.push(parent.clone());
    }
    ids.reverse();
    ids.into_iter()
        .map(|id| {
            connection
                .query_row("SELECT reference FROM tickets WHERE id = ?1", [id], |r| {
                    r.get(0)
                })
                .map_err(Error::from)
        })
        .collect()
}

pub(crate) fn id(connection: &Connection, reference: &str) -> Result<String, Error> {
    connection
        .prepare_cached("SELECT id FROM tickets WHERE reference = ?1")?
        .query_row([reference], |row| row.get(0))
        .optional()?
        .ok_or_else(|| Error::NotFound(reference.into()))
}

fn id_and_trashed(connection: &Connection, reference: &str) -> Result<(String, bool), Error> {
    connection
        .prepare_cached("SELECT id, trashed FROM tickets WHERE reference = ?1")?
        .query_row([reference], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?
        .ok_or_else(|| Error::NotFound(reference.into()))
}

impl Workspace {
    pub fn add_dependency(
        &mut self,
        blocker: &str,
        dependent: &str,
        agent: Option<&str>,
    ) -> Result<Ticket, Error> {
        ticket_change::commit(&self.connection, dependent, |tx| {
            add_dependency(tx, blocker, dependent, agent)
        })
    }
    pub fn remove_dependency(
        &mut self,
        blocker: &str,
        dependent: &str,
        agent: Option<&str>,
    ) -> Result<Ticket, Error> {
        ticket_change::commit(&self.connection, dependent, |tx| {
            remove_dependency(tx, blocker, dependent, agent)
        })
    }
}

/// Make `blocker` block `dependent`: both must be visible, and the edge must not close a
/// cycle.
pub(crate) fn add_dependency(
    tx: &WriteScope<'_>,
    blocker: &str,
    dependent: &str,
    agent: Option<&str>,
) -> Result<(), Error> {
    let (blocker_id, blocker_trashed) = id_and_trashed(tx, blocker)?;
    let (dependent_id, dependent_trashed) = id_and_trashed(tx, dependent)?;
    if blocker_trashed {
        return Err(Error::Trashed(blocker.into()));
    }
    if dependent_trashed {
        return Err(Error::Trashed(dependent.into()));
    }
    if blocker_id == dependent_id {
        return Err(Error::DependencySelf(blocker.into()));
    }
    if reaches(tx, &dependent_id, &blocker_id, None)? {
        let path = chain(tx, &dependent_id, &blocker_id)?;
        let between = path.get(1..path.len().saturating_sub(1)).unwrap_or(&[]);
        let detail = if between.is_empty() {
            format!("{dependent} already blocks {blocker}.")
        } else {
            format!(
                "{dependent} already reaches {blocker} through {}.",
                between.join(" → ")
            )
        };
        return Err(Error::DependencyCycle {
            blocker: blocker.into(),
            dependent: dependent.into(),
            detail,
        });
    }
    let changed = tx
        .prepare_cached(
            "INSERT OR IGNORE INTO dependencies (blocker_id, dependent_id) VALUES (?1, ?2)",
        )?
        .execute(params![blocker_id, dependent_id])?;
    if changed != 0 {
        history::record(tx, &dependent_id, "dependency", "", blocker, agent)?;
        history::record(tx, &blocker_id, "relationship:blocks", "", dependent, agent)?;
    }
    Ok(())
}

fn resolve_blocker_refs(
    tx: &Connection,
    refs: &[&str],
) -> Result<HashMap<String, (String, bool)>, Error> {
    if refs.is_empty() {
        return Ok(HashMap::new());
    }
    if refs.len() == 1 {
        let mut map = HashMap::with_capacity(1);
        if let Some((id, trashed)) = tx
            .prepare_cached("SELECT id, trashed FROM tickets WHERE reference = ?1")?
            .query_row([refs[0]], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?))
            })
            .optional()?
        {
            map.insert(refs[0].to_owned(), (id, trashed));
        }
        return Ok(map);
    }
    let refs_json = serde_json::to_string(refs)?;
    let mut stmt = tx.prepare_cached(
        "SELECT reference, id, trashed FROM tickets
          WHERE reference IN (SELECT value FROM json_each(?1))",
    )?;
    let map = stmt
        .query_map([refs_json], |row| {
            Ok((
                row.get::<_, String>(0)?,
                (row.get::<_, String>(1)?, row.get::<_, bool>(2)?),
            ))
        })?
        .collect::<Result<HashMap<_, _>, _>>()?;
    Ok(map)
}

fn reachable_from(tx: &Connection, from: &str) -> Result<HashSet<String>, Error> {
    let mut direct_stmt =
        tx.prepare_cached("SELECT dependent_id FROM dependencies WHERE blocker_id = ?1")?;
    let mut direct_rows = direct_stmt.query([from])?;
    let has_direct = direct_rows.next()?.is_some();
    drop(direct_rows);
    drop(direct_stmt);
    if !has_direct {
        return Ok(HashSet::new());
    }
    let mut stmt = tx.prepare_cached(
        "WITH RECURSIVE reachable(id) AS (
             SELECT dependent_id FROM dependencies WHERE blocker_id = ?1
             UNION
             SELECT d.dependent_id FROM dependencies d JOIN reachable ON d.blocker_id = reachable.id
         )
         SELECT id FROM reachable",
    )?;
    let reachable = stmt
        .query_map([from], |row| row.get::<_, String>(0))?
        .collect::<Result<HashSet<_>, _>>()?;
    Ok(reachable)
}

fn record_dependency_history(
    tx: &WriteScope<'_>,
    dependent: (&str, &str),
    blocker: (&str, &str),
    agent: Option<&str>,
    adding: bool,
    record_inbox: bool,
) -> Result<(), Error> {
    let (dependent_ref, dependent_id) = dependent;
    let (blocker_ref, blocker_id) = blocker;
    let (from_dep, to_dep, from_blk, to_blk) = if adding {
        ("", blocker_ref, "", dependent_ref)
    } else {
        (blocker_ref, "", dependent_ref, "")
    };
    if record_inbox {
        history::record(tx, dependent_id, "dependency", from_dep, to_dep, agent)?;
        history::record(
            tx,
            blocker_id,
            "relationship:blocks",
            from_blk,
            to_blk,
            agent,
        )?;
    } else {
        let clean = history::clean_agent(agent);
        history::insert(tx, dependent_id, "dependency", from_dep, to_dep, clean)?;
        history::insert(
            tx,
            blocker_id,
            "relationship:blocks",
            from_blk,
            to_blk,
            clean,
        )?;
    }
    Ok(())
}

/// Batch-add blockers for an already-verified editable dependent ticket.
///
/// Resolves all distinct blocker references in one query and computes the set of
/// tickets reachable from `dependent` at most once (invariant across valid incoming
/// edges `B -> D`), preserving exact input-order error precedence.
pub(crate) fn add_dependencies_for(
    tx: &WriteScope<'_>,
    dependent: (&str, &str),
    blockers: &[String],
    names: &ticket_change::Names,
    agent: Option<&str>,
    deadline: &ticket_change::Deadline,
    record_inbox: bool,
) -> Result<(), Error> {
    if blockers.is_empty() {
        return Ok(());
    }
    deadline.check()?;
    let (dependent_ref, dependent_id) = dependent;
    let mut resolved: Vec<Result<String, Error>> = Vec::with_capacity(blockers.len());
    let mut unique_refs: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for raw in blockers {
        match ticket_change::resolve(names, raw) {
            Ok(reference) => {
                if seen.insert(reference.clone()) {
                    unique_refs.push(reference.clone());
                }
                resolved.push(Ok(reference));
            }
            Err(error) => {
                resolved.push(Err(error));
                break;
            }
        }
    }
    let ref_slices: Vec<&str> = unique_refs.iter().map(String::as_str).collect();
    let found = resolve_blocker_refs(tx, &ref_slices)?;
    let mut reachable: Option<HashSet<String>> = None;
    for entry in resolved {
        deadline.check()?;
        let blocker = entry?;
        let (blocker_id, blocker_trashed) = found
            .get(&blocker)
            .ok_or_else(|| Error::NotFound(blocker.clone()))?;
        if *blocker_trashed {
            return Err(Error::Trashed(blocker));
        }
        if blocker_id == dependent_id {
            return Err(Error::DependencySelf(blocker));
        }
        if reachable.is_none() {
            reachable = Some(reachable_from(tx, dependent_id)?);
        }
        if reachable
            .as_ref()
            .is_some_and(|set| set.contains(blocker_id.as_str()))
        {
            let path = chain(tx, dependent_id, blocker_id)?;
            let between = path.get(1..path.len().saturating_sub(1)).unwrap_or(&[]);
            let detail = if between.is_empty() {
                format!("{dependent_ref} already blocks {blocker}.")
            } else {
                format!(
                    "{dependent_ref} already reaches {blocker} through {}.",
                    between.join(" → ")
                )
            };
            return Err(Error::DependencyCycle {
                blocker,
                dependent: dependent_ref.to_owned(),
                detail,
            });
        }
        let changed = tx
            .prepare_cached(
                "INSERT OR IGNORE INTO dependencies (blocker_id, dependent_id) VALUES (?1, ?2)",
            )?
            .execute(params![blocker_id, dependent_id])?;
        if changed != 0 {
            record_dependency_history(
                tx,
                (dependent_ref, dependent_id),
                (&blocker, blocker_id),
                agent,
                true,
                record_inbox,
            )?;
        }
    }
    Ok(())
}

/// Batch-remove blockers for an already-verified editable dependent ticket.
pub(crate) fn remove_dependencies_for(
    tx: &WriteScope<'_>,
    dependent: (&str, &str),
    blockers: &[String],
    names: &ticket_change::Names,
    agent: Option<&str>,
    deadline: &ticket_change::Deadline,
    record_inbox: bool,
) -> Result<(), Error> {
    if blockers.is_empty() {
        return Ok(());
    }
    deadline.check()?;
    let (dependent_ref, dependent_id) = dependent;
    let mut resolved: Vec<Result<String, Error>> = Vec::with_capacity(blockers.len());
    let mut unique_refs: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for raw in blockers {
        match ticket_change::resolve(names, raw) {
            Ok(reference) => {
                if seen.insert(reference.clone()) {
                    unique_refs.push(reference.clone());
                }
                resolved.push(Ok(reference));
            }
            Err(error) => {
                resolved.push(Err(error));
                break;
            }
        }
    }
    let ref_slices: Vec<&str> = unique_refs.iter().map(String::as_str).collect();
    let found = resolve_blocker_refs(tx, &ref_slices)?;
    for entry in resolved {
        deadline.check()?;
        let blocker = entry?;
        let (blocker_id, _) = found
            .get(&blocker)
            .ok_or_else(|| Error::NotFound(blocker.clone()))?;
        let changed = tx
            .prepare_cached("DELETE FROM dependencies WHERE blocker_id = ?1 AND dependent_id = ?2")?
            .execute(params![blocker_id, dependent_id])?;
        if changed != 0 {
            record_dependency_history(
                tx,
                (dependent_ref, dependent_id),
                (&blocker, blocker_id),
                agent,
                false,
                record_inbox,
            )?;
        }
    }
    Ok(())
}

/// Remove the edge. Either visible endpoint may detach an edge to a trashed ticket.
pub(crate) fn remove_dependency(
    tx: &WriteScope<'_>,
    blocker: &str,
    dependent: &str,
    agent: Option<&str>,
) -> Result<(), Error> {
    let (blocker_id, blocker_trashed) = id_and_trashed(tx, blocker)?;
    let (dependent_id, dependent_trashed) = id_and_trashed(tx, dependent)?;
    if blocker_trashed && dependent_trashed {
        return Err(Error::Trashed(dependent.into()));
    }
    let changed = tx
        .prepare_cached("DELETE FROM dependencies WHERE blocker_id = ?1 AND dependent_id = ?2")?
        .execute(params![blocker_id, dependent_id])?;
    if changed != 0 {
        history::record(tx, &dependent_id, "dependency", blocker, "", agent)?;
        history::record(tx, &blocker_id, "relationship:blocks", dependent, "", agent)?;
    }
    Ok(())
}

/// Related is symmetric; Discovered points from the work to the discovered ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RelationshipKind {
    Related,
    Discovered,
}

impl Workspace {
    pub fn add_contextual_relationship(
        &mut self,
        source: &str,
        target: &str,
        kind: RelationshipKind,
        agent: Option<&str>,
    ) -> Result<Ticket, Error> {
        self.change_contextual_relationship(source, target, kind, agent, true)
    }

    pub fn remove_contextual_relationship(
        &mut self,
        source: &str,
        target: &str,
        kind: RelationshipKind,
        agent: Option<&str>,
    ) -> Result<Ticket, Error> {
        self.change_contextual_relationship(source, target, kind, agent, false)
    }

    fn change_contextual_relationship(
        &mut self,
        source: &str,
        target: &str,
        kind: RelationshipKind,
        agent: Option<&str>,
        add: bool,
    ) -> Result<Ticket, Error> {
        write_scope::run(&self.connection, |tx| {
            let (source_id, source_trashed) = id_and_trashed(tx, source)?;
            let (target_id, target_trashed) = id_and_trashed(tx, target)?;
            if source_id == target_id {
                return Err(Error::RelationshipSelfLink);
            }
            if add {
                if source_trashed {
                    return Err(Error::Trashed(source.into()));
                }
                if target_trashed {
                    return Err(Error::Trashed(target.into()));
                }
            } else if source_trashed && target_trashed {
                // Either visible endpoint may detach a relationship to a trashed ticket.
                return Err(Error::Trashed(target.into()));
            }
            let (first, second) = if kind == RelationshipKind::Related && source_id > target_id {
                (&target_id, &source_id)
            } else {
                (&source_id, &target_id)
            };
            let kind_name = match kind {
                RelationshipKind::Related => "related",
                RelationshipKind::Discovered => "discovered",
            };
            let changed = if add {
                tx.prepare_cached("INSERT OR IGNORE INTO contextual_relationships(kind,source_id,target_id) VALUES (?1,?2,?3)")?
                    .execute(params![kind_name, first, second])?
            } else {
                tx.prepare_cached("DELETE FROM contextual_relationships WHERE kind=?1 AND source_id=?2 AND target_id=?3")?
                    .execute(params![kind_name, first, second])?
            };
            if changed != 0 {
                let (from_target, to_target) = if add { ("", target) } else { (target, "") };
                let (from_source, to_source) = if add { ("", source) } else { (source, "") };
                let (source_kind, target_kind) = match kind {
                    RelationshipKind::Related => ("relationship:related", "relationship:related"),
                    RelationshipKind::Discovered => {
                        ("relationship:discovery", "relationship:discovered-while")
                    }
                };
                history::record(tx, &source_id, source_kind, from_target, to_target, agent)?;
                history::record(tx, &target_id, target_kind, from_source, to_source, agent)?;
            }
            crate::read_ticket(tx, source)
        })
    }
}
