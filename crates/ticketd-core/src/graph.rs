use std::collections::{BTreeSet, HashMap, HashSet};

use serde::Serialize;

use crate::{Error, Status, Workspace, relationships};

const MAX_NODES: usize = 50;
const MAX_DEPTH: usize = 2;
const MAX_EDGES: usize = 300;
const MAX_WORK: usize = 3000;
/// Outside tickets a Plan graph adds beyond its members, so a dense Plan still shows them.
const MAX_OUTSIDE: usize = 20;

const DEPENDENCY_BLOCKERS_SQL: &str = "SELECT anchor.value, (
    WITH neighbors(neighbor) AS (
        SELECT d.blocker_id
        FROM dependencies d
        JOIN tickets t ON t.id = d.blocker_id
        WHERE d.dependent_id = anchor.value
        ORDER BY t.number
        LIMIT CAST(?2 AS INTEGER)
    )
    SELECT json_group_array(neighbor) FROM neighbors
)
FROM json_each(?1) AS anchor
ORDER BY anchor.key";

const DEPENDENCY_DEPENDENTS_SQL: &str = "SELECT anchor.value, (
    WITH neighbors(neighbor) AS (
        SELECT d.dependent_id
        FROM dependencies d
        JOIN tickets t ON t.id = d.dependent_id
        WHERE d.blocker_id = anchor.value
        ORDER BY t.number
        LIMIT CAST(?2 AS INTEGER)
    )
    SELECT json_group_array(neighbor) FROM neighbors
)
FROM json_each(?1) AS anchor
ORDER BY anchor.key";

const PLAN_DEPENDENCY_BLOCKERS_SQL: &str = "SELECT anchor.value, (
    WITH neighbors(neighbor, in_plan) AS (
        SELECT d.blocker_id, (t.plan_id IS ?3)
        FROM dependencies d
        JOIN tickets t ON t.id = d.blocker_id
        WHERE d.dependent_id = anchor.value
        ORDER BY d.blocker_id
        LIMIT CAST(?2 AS INTEGER)
    )
    SELECT json_group_array(json_array(neighbor, in_plan)) FROM neighbors
)
FROM json_each(?1) AS anchor
ORDER BY anchor.key";

const PLAN_DEPENDENCY_DEPENDENTS_SQL: &str = "SELECT anchor.value, (
    WITH neighbors(neighbor, in_plan) AS (
        SELECT d.dependent_id, (t.plan_id IS ?3)
        FROM dependencies d
        JOIN tickets t ON t.id = d.dependent_id
        WHERE d.blocker_id = anchor.value
        ORDER BY d.dependent_id
        LIMIT CAST(?2 AS INTEGER)
    )
    SELECT json_group_array(json_array(neighbor, in_plan)) FROM neighbors
)
FROM json_each(?1) AS anchor
ORDER BY anchor.key";

struct GraphTableProbe {
    has_project_statuses: bool,
    has_external_ownership: bool,
    has_dependencies: bool,
}

fn probe_graph_tables(tx: &rusqlite::Connection) -> Result<GraphTableProbe, Error> {
    Ok(tx
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM project_statuses),
                    EXISTS(SELECT 1 FROM external_ownership),
                    EXISTS(SELECT 1 FROM dependencies)",
        )?
        .query_row([], |row| {
            Ok(GraphTableProbe {
                has_project_statuses: row.get(0)?,
                has_external_ownership: row.get(1)?,
                has_dependencies: row.get(2)?,
            })
        })?)
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct GraphNode {
    pub id: String,
    pub trashed: bool,
    pub reference: String,
    pub title: String,
    pub status: Status,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_status: Option<crate::ProjectStatusRef>,
    pub availability: Option<String>,
    pub boundary: bool,
    pub project_id: Option<String>,
}
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct GraphEdge {
    pub blocker: String,
    pub dependent: String,
}
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct DependencyGraph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub max_nodes: usize,
    pub max_depth: usize,
    pub max_edges: usize,
    pub max_work: usize,
    /// Some neighbors were omitted, or the work budget prevented checking them.
    pub omitted_neighbors: bool,
    /// Some edges between displayed nodes were omitted or could not be checked.
    pub omitted_edges: bool,
    pub truncated: bool,
    /// For a Plan graph, every non-trashed member, shown or not.
    pub total_members: Option<usize>,
    /// For a Plan graph, every distinct ticket outside the Plan that is linked to a member
    /// (within the work budget), drawn or not.
    pub outside_total: Option<usize>,
}

impl Workspace {
    pub fn dependency_graph(&self, reference: &str) -> Result<DependencyGraph, Error> {
        crate::read_scope::run(&self.connection, |tx| {
            let root = relationships::id(tx, reference)?;
            let probe = probe_graph_tables(tx)?;
            let mut ids = vec![root.clone()];
            let mut depths = HashMap::from([(root.clone(), 0)]);
            let mut frontier = vec![root];
            let mut candidates = BTreeSet::new();
            let mut omitted_neighbors = false;
            let mut incomplete = false;
            let mut work = 0;
            if probe.has_dependencies {
                for depth in 0..=MAX_DEPTH {
                    if frontier.is_empty() {
                        break;
                    }
                    // Each term is independently limited per anchor. The two covering
                    // indexes make the budget effective even for very high-degree tickets.
                    let quota = (MAX_WORK - work) / (frontier.len() * 2);
                    if quota == 0 {
                        incomplete = true;
                        break;
                    }
                    let frontier_json = serde_json::to_string(&frontier)?;
                    let limit = (quota + 1) as i64;
                    let mut next = Vec::new();
                    // Blockers take the node budget before dependents; each group keeps
                    // its frontier and ticket-number order.
                    for (sql, outgoing) in [
                        (DEPENDENCY_BLOCKERS_SQL, false),
                        (DEPENDENCY_DEPENDENTS_SQL, true),
                    ] {
                        let mut statement = tx.prepare_cached(sql)?;
                        let batches = statement
                            .query_map(rusqlite::params![&frontier_json, limit], |row| {
                                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                            })?
                            .collect::<Result<Vec<_>, _>>()?;
                        drop(statement);
                        for (id, batch) in batches {
                            let neighbors: Vec<String> = serde_json::from_str(&batch)?;
                            if neighbors.len() > quota {
                                incomplete = true;
                            }
                            for neighbor in neighbors.into_iter().take(quota) {
                                work += 1;
                                let edge = if outgoing {
                                    (id.clone(), neighbor.clone())
                                } else {
                                    (neighbor.clone(), id.clone())
                                };
                                candidates.insert(edge);
                                if let std::collections::hash_map::Entry::Vacant(entry) =
                                    depths.entry(neighbor.clone())
                                {
                                    if depth == MAX_DEPTH || ids.len() == MAX_NODES {
                                        omitted_neighbors = true;
                                    } else {
                                        entry.insert(depth + 1);
                                        ids.push(neighbor.clone());
                                        next.push(neighbor);
                                    }
                                }
                            }
                        }
                    }
                    frontier = next;
                }
            }
            omitted_neighbors |= incomplete;
            let (nodes, references) = graph_nodes(tx, &ids, &BTreeSet::new(), &probe)?;
            let mut edges = Vec::new();
            let mut omitted_edges = incomplete;
            for (blocker, dependent) in candidates {
                if let (Some(blocker), Some(dependent)) =
                    (references.get(&blocker), references.get(&dependent))
                {
                    if edges.len() == MAX_EDGES {
                        omitted_edges = true;
                        break;
                    }
                    edges.push(GraphEdge {
                        blocker: blocker.clone(),
                        dependent: dependent.clone(),
                    });
                }
            }
            Ok(DependencyGraph {
                nodes,
                edges,
                max_nodes: MAX_NODES,
                max_depth: MAX_DEPTH,
                max_edges: MAX_EDGES,
                max_work: MAX_WORK,
                omitted_neighbors,
                omitted_edges,
                truncated: omitted_neighbors || omitted_edges,
                total_members: None,
                outside_total: None,
            })
        })
    }
    /// A bounded Plan scope, including prerequisites just outside that scope.
    pub fn plan_dependency_graph(&self, plan: &str) -> Result<DependencyGraph, Error> {
        crate::read_scope::run(&self.connection, |tx| {
            crate::plans::get(tx, plan)?;
            let probe = probe_graph_tables(tx)?;
            let mut stmt = tx.prepare_cached(
                "SELECT id FROM tickets WHERE plan_id = ?1 AND trashed = 0 ORDER BY number LIMIT ?2",
            )?;
            let mut ids = stmt
                .query_map(rusqlite::params![plan, MAX_NODES + 1], |row| {
                    row.get::<_, String>(0)
                })?
                .collect::<Result<Vec<_>, _>>()?;
            drop(stmt);
            let total_members: usize = tx
                .prepare_cached("SELECT COUNT(*) FROM tickets WHERE plan_id = ?1 AND trashed = 0")?
                .query_row([plan], |row| row.get(0))?;
            let mut omitted_neighbors = ids.len() > MAX_NODES;
            ids.truncate(MAX_NODES);
            let members = ids.clone();
            let mut id_set: HashSet<String> = ids.iter().cloned().collect();
            let mut boundaries = BTreeSet::new();
            let mut outside_seen = BTreeSet::new();
            let mut candidates = BTreeSet::new();
            let mut incomplete = false;
            let quota = MAX_WORK / (members.len().max(1) * 2);
            if !members.is_empty() && probe.has_dependencies {
                // Prerequisites and tickets that wait on a member, both outside the Plan.
                let members_json = serde_json::to_string(&members)?;
                let limit = (quota + 1) as i64;
                let blockers_by_member = {
                    let mut stmt = tx.prepare_cached(PLAN_DEPENDENCY_BLOCKERS_SQL)?;
                    stmt.query_map(rusqlite::params![&members_json, limit, plan], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                    })?
                    .collect::<Result<Vec<_>, _>>()?
                };
                let dependents_by_member = {
                    let mut stmt = tx.prepare_cached(PLAN_DEPENDENCY_DEPENDENTS_SQL)?;
                    stmt.query_map(rusqlite::params![&members_json, limit, plan], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                    })?
                    .collect::<Result<Vec<_>, _>>()?
                };
                for ((member, blockers_batch), (_, dependents_batch)) in
                    blockers_by_member.into_iter().zip(dependents_by_member)
                {
                    for (outgoing, batch) in [(false, blockers_batch), (true, dependents_batch)] {
                        let neighbors: Vec<(String, u8)> = serde_json::from_str(&batch)?;
                        if neighbors.len() > quota {
                            incomplete = true;
                        }
                        for (neighbor, in_plan) in neighbors.into_iter().take(quota) {
                            if !id_set.contains(&neighbor) {
                                // A member past the node limit is omitted, not an outside ticket.
                                if in_plan != 0 {
                                    omitted_neighbors = true;
                                    continue;
                                }
                                outside_seen.insert(neighbor.clone());
                                if boundaries.len() == MAX_OUTSIDE {
                                    omitted_neighbors = true;
                                    continue;
                                }
                                boundaries.insert(neighbor.clone());
                                id_set.insert(neighbor.clone());
                                ids.push(neighbor.clone());
                            }
                            candidates.insert(if outgoing {
                                (member.clone(), neighbor)
                            } else {
                                (neighbor, member.clone())
                            });
                        }
                    }
                }
            }
            let (nodes, references) = graph_nodes(tx, &ids, &boundaries, &probe)?;
            let mut edges = Vec::new();
            let mut omitted_edges = incomplete;
            for (blocker, dependent) in candidates {
                if edges.len() == MAX_EDGES {
                    omitted_edges = true;
                    break;
                }
                if let (Some(blocker), Some(dependent)) =
                    (references.get(&blocker), references.get(&dependent))
                {
                    edges.push(GraphEdge {
                        blocker: blocker.clone(),
                        dependent: dependent.clone(),
                    });
                }
            }
            omitted_neighbors |= incomplete;
            Ok(DependencyGraph {
                nodes,
                edges,
                max_nodes: MAX_NODES,
                max_depth: 1,
                max_edges: MAX_EDGES,
                max_work: MAX_WORK,
                omitted_neighbors,
                omitted_edges,
                truncated: omitted_neighbors || omitted_edges,
                total_members: Some(total_members),
                outside_total: Some(outside_seen.len()),
            })
        })
    }
}

fn graph_nodes(
    tx: &rusqlite::Connection,
    ids: &[String],
    boundaries: &BTreeSet<String>,
    probe: &GraphTableProbe,
) -> Result<(Vec<GraphNode>, HashMap<String, String>), Error> {
    if ids.is_empty() {
        return Ok((Vec::new(), HashMap::new()));
    }
    let ids_json = serde_json::to_string(&ids)?;
    let indicator = crate::readiness::indicator_sql_with(
        "t",
        probe.has_external_ownership,
        probe.has_dependencies,
    );
    let status_ref = if probe.has_project_statuses {
        crate::statuses::ref_sql("t")
    } else {
        "NULL".to_owned()
    };
    let sql = format!(
        "SELECT t.id, t.reference, t.title, t.status, t.trashed, {indicator}, t.project_id, {status_ref} FROM tickets t WHERE t.id IN (SELECT value FROM json_each(?1))"
    );
    let mut statement = tx.prepare_cached(&sql)?;
    let rows = statement
        .query_map([ids_json], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, bool>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<crate::ProjectStatusRef>>(7)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    drop(statement);
    let mut metadata = HashMap::new();
    for (id, reference, title, status, trashed, availability, project_id, project_status) in rows {
        let status: Status = status.parse().map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, Box::new(e))
        })?;
        metadata.insert(
            id.clone(),
            GraphNode {
                id,
                trashed,
                reference,
                title,
                status,
                project_status,
                availability,
                boundary: false,
                project_id,
            },
        );
    }
    let mut nodes = Vec::new();
    let mut references = HashMap::new();
    for id in ids {
        if let Some(mut node) = metadata.remove(id) {
            node.boundary = boundaries.contains(id);
            references.insert(id.clone(), node.reference.clone());
            nodes.push(node);
        }
    }
    Ok((nodes, references))
}
