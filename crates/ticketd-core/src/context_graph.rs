#[derive(Clone, Copy)]
enum GroupBacking {
    Dependencies,
    PlanTickets,
    PlanDocuments,
    NumericMentions,
    ActivityGraphNumbers,
    ContextMentions,
    ActivityGraphTargets,
    ActivityMentions,
    SupportingDocuments,
    TicketParents,
    Related,
    Discovered,
    TicketDocuments,
}

#[derive(Clone, Copy)]
struct GroupSpec {
    sql: &'static str,
    kind: &'static str,
    backing: GroupBacking,
    can_touch_document: bool,
}

const GROUPS: [GroupSpec; 24] = [
    GroupSpec {
        sql: "SELECT blocker_id, dependent_id, NULL FROM dependencies WHERE blocker_id = ?1 ORDER BY dependent_id LIMIT ?2",
        kind: "blocks",
        backing: GroupBacking::Dependencies,
        can_touch_document: false,
    },
    GroupSpec {
        sql: "SELECT blocker_id, dependent_id, NULL FROM dependencies WHERE dependent_id = ?1 ORDER BY blocker_id LIMIT ?2",
        kind: "blocks",
        backing: GroupBacking::Dependencies,
        can_touch_document: false,
    },
    GroupSpec {
        sql: "SELECT plan_id, id, NULL FROM tickets WHERE plan_id = ?1 ORDER BY trashed, number LIMIT ?2",
        kind: "membership",
        backing: GroupBacking::PlanTickets,
        can_touch_document: false,
    },
    GroupSpec {
        sql: "SELECT plan_id, id, NULL FROM tickets WHERE id = ?1 AND plan_id IS NOT NULL LIMIT ?2",
        kind: "membership",
        backing: GroupBacking::PlanTickets,
        can_touch_document: false,
    },
    GroupSpec {
        sql: "SELECT pd.plan_id, pd.document_id, CASE WHEN p.spec_document_id = pd.document_id THEN 'Primary spec' ELSE NULL END FROM plan_documents pd JOIN plans p ON p.id = pd.plan_id WHERE pd.plan_id = ?1 ORDER BY pd.document_id LIMIT ?2",
        kind: "document",
        backing: GroupBacking::PlanDocuments,
        can_touch_document: true,
    },
    GroupSpec {
        sql: "SELECT pd.plan_id, pd.document_id, CASE WHEN p.spec_document_id = pd.document_id THEN 'Primary spec' ELSE NULL END FROM plan_documents pd JOIN plans p ON p.id = pd.plan_id WHERE pd.document_id = ?1 ORDER BY pd.plan_id LIMIT ?2",
        kind: "document",
        backing: GroupBacking::PlanDocuments,
        can_touch_document: true,
    },
    GroupSpec {
        sql: "SELECT m.source_id, COALESCE(t.id, ''), MIN(m.passage) FROM numeric_mentions m LEFT JOIN tickets t ON t.reference = m.reference WHERE m.source_id = ?1 AND m.activity = 0 GROUP BY m.reference ORDER BY m.reference LIMIT ?2",
        kind: "mention",
        backing: GroupBacking::NumericMentions,
        can_touch_document: true,
    },
    GroupSpec {
        sql: "SELECT m.source_id, t.id, MIN(m.passage) FROM tickets t JOIN numeric_mentions m ON m.reference = t.reference AND m.activity = 0 WHERE t.id = ?1 GROUP BY m.source_id ORDER BY m.source_id LIMIT ?2",
        kind: "mention",
        backing: GroupBacking::NumericMentions,
        can_touch_document: true,
    },
    GroupSpec {
        sql: "SELECT m.ticket_id, COALESCE(t.id, ''), MIN(m.passage) FROM activity_graph_numbers m LEFT JOIN tickets t ON t.reference = m.reference WHERE m.ticket_id = ?1 GROUP BY m.reference ORDER BY m.reference LIMIT ?2",
        kind: "activity",
        backing: GroupBacking::ActivityGraphNumbers,
        can_touch_document: false,
    },
    GroupSpec {
        sql: "SELECT a.ticket_id, t.id, MIN(m.passage) FROM tickets t JOIN numeric_mentions m ON m.reference = t.reference AND m.activity = 1 JOIN activities a ON a.id = m.source_id WHERE t.id = ?1 GROUP BY a.ticket_id ORDER BY a.ticket_id LIMIT ?2",
        kind: "activity",
        backing: GroupBacking::NumericMentions,
        can_touch_document: false,
    },
    GroupSpec {
        sql: "SELECT source_id, target_id, MIN(passage) FROM context_mentions WHERE source_id = ?1 GROUP BY target_id ORDER BY target_id LIMIT ?2",
        kind: "mention",
        backing: GroupBacking::ContextMentions,
        can_touch_document: true,
    },
    GroupSpec {
        sql: "SELECT source_id, target_id, MIN(passage) FROM context_mentions WHERE target_id = ?1 GROUP BY source_id ORDER BY source_id LIMIT ?2",
        kind: "mention",
        backing: GroupBacking::ContextMentions,
        can_touch_document: true,
    },
    GroupSpec {
        sql: "SELECT ticket_id, target_id, MIN(passage) FROM activity_graph_targets WHERE ticket_id = ?1 GROUP BY target_id ORDER BY target_id LIMIT ?2",
        kind: "activity",
        backing: GroupBacking::ActivityGraphTargets,
        can_touch_document: true,
    },
    GroupSpec {
        sql: "SELECT a.ticket_id, m.target_id, MIN(m.passage) FROM activity_mentions m JOIN activities a ON a.id = m.activity_id WHERE m.target_id = ?1 GROUP BY a.ticket_id ORDER BY a.ticket_id LIMIT ?2",
        kind: "activity",
        backing: GroupBacking::ActivityMentions,
        can_touch_document: true,
    },
    GroupSpec {
        sql: "SELECT ticket_id, supporting_document_id, substr(brief, 1, 512) FROM activities WHERE ticket_id = ?1 AND supporting_document_id IS NOT NULL GROUP BY supporting_document_id ORDER BY supporting_document_id LIMIT ?2",
        kind: "support",
        backing: GroupBacking::SupportingDocuments,
        can_touch_document: true,
    },
    GroupSpec {
        sql: "SELECT ticket_id, supporting_document_id, substr(brief, 1, 512) FROM activities WHERE supporting_document_id = ?1 GROUP BY ticket_id ORDER BY ticket_id LIMIT ?2",
        kind: "support",
        backing: GroupBacking::SupportingDocuments,
        can_touch_document: true,
    },
    GroupSpec {
        sql: "SELECT parent_id, child_id, NULL FROM ticket_parents WHERE parent_id = ?1 ORDER BY child_id LIMIT ?2",
        kind: "subticket",
        backing: GroupBacking::TicketParents,
        can_touch_document: false,
    },
    GroupSpec {
        sql: "SELECT parent_id, child_id, NULL FROM ticket_parents WHERE child_id = ?1 ORDER BY parent_id LIMIT ?2",
        kind: "subticket",
        backing: GroupBacking::TicketParents,
        can_touch_document: false,
    },
    GroupSpec {
        sql: "SELECT source_id, target_id, NULL FROM contextual_relationships WHERE kind = 'related' AND source_id = ?1 ORDER BY target_id LIMIT ?2",
        kind: "related",
        backing: GroupBacking::Related,
        can_touch_document: false,
    },
    GroupSpec {
        sql: "SELECT source_id, target_id, NULL FROM contextual_relationships WHERE kind = 'related' AND target_id = ?1 ORDER BY source_id LIMIT ?2",
        kind: "related",
        backing: GroupBacking::Related,
        can_touch_document: false,
    },
    GroupSpec {
        sql: "SELECT source_id, target_id, NULL FROM contextual_relationships WHERE kind = 'discovered' AND source_id = ?1 ORDER BY target_id LIMIT ?2",
        kind: "discovered",
        backing: GroupBacking::Discovered,
        can_touch_document: false,
    },
    GroupSpec {
        sql: "SELECT source_id, target_id, NULL FROM contextual_relationships WHERE kind = 'discovered' AND target_id = ?1 ORDER BY source_id LIMIT ?2",
        kind: "discovered",
        backing: GroupBacking::Discovered,
        can_touch_document: false,
    },
    GroupSpec {
        sql: "SELECT ticket_id, document_id, NULL FROM ticket_documents WHERE ticket_id = ?1 ORDER BY document_id LIMIT ?2",
        kind: "attached",
        backing: GroupBacking::TicketDocuments,
        can_touch_document: true,
    },
    GroupSpec {
        sql: "SELECT ticket_id, document_id, NULL FROM ticket_documents WHERE document_id = ?1 ORDER BY ticket_id LIMIT ?2",
        kind: "attached",
        backing: GroupBacking::TicketDocuments,
        can_touch_document: true,
    },
];

struct GraphProbe {
    dependencies: bool,
    plan_tickets: bool,
    plan_documents: bool,
    numeric_mentions: bool,
    activity_graph_numbers: bool,
    context_mentions: bool,
    activity_graph_targets: bool,
    activity_mentions: bool,
    supporting_documents: bool,
    ticket_parents: bool,
    related: bool,
    discovered: bool,
    ticket_documents: bool,
    has_hidden_details: bool,
    has_project_statuses: bool,
    has_ticket_tags: bool,
    has_document_tags: bool,
}

impl GraphProbe {
    fn has(&self, backing: GroupBacking) -> bool {
        match backing {
            GroupBacking::Dependencies => self.dependencies,
            GroupBacking::PlanTickets => self.plan_tickets,
            GroupBacking::PlanDocuments => self.plan_documents,
            GroupBacking::NumericMentions => self.numeric_mentions,
            GroupBacking::ActivityGraphNumbers => self.activity_graph_numbers,
            GroupBacking::ContextMentions => self.context_mentions,
            GroupBacking::ActivityGraphTargets => self.activity_graph_targets,
            GroupBacking::ActivityMentions => self.activity_mentions,
            GroupBacking::SupportingDocuments => self.supporting_documents,
            GroupBacking::TicketParents => self.ticket_parents,
            GroupBacking::Related => self.related,
            GroupBacking::Discovered => self.discovered,
            GroupBacking::TicketDocuments => self.ticket_documents,
        }
    }
}

fn probe_graph(tx: &rusqlite::Connection) -> Result<GraphProbe, Error> {
    Ok(tx
        .prepare_cached(concat!(
            "SELECT
                EXISTS(SELECT 1 FROM dependencies),
                EXISTS(SELECT 1 FROM tickets WHERE plan_id IS NOT NULL),
                EXISTS(SELECT 1 FROM plan_documents),
                EXISTS(SELECT 1 FROM numeric_mentions),
                EXISTS(SELECT 1 FROM activity_graph_numbers),
                EXISTS(SELECT 1 FROM context_mentions),
                EXISTS(SELECT 1 FROM activity_graph_targets),
                EXISTS(SELECT 1 FROM activity_mentions),
                EXISTS(SELECT 1 FROM activities WHERE supporting_document_id IS NOT NULL),
                EXISTS(SELECT 1 FROM ticket_parents),
                EXISTS(SELECT 1 FROM contextual_relationships WHERE kind = 'related'),
                EXISTS(SELECT 1 FROM contextual_relationships WHERE kind = 'discovered'),
                EXISTS(SELECT 1 FROM ticket_documents),
                EXISTS(SELECT 1 FROM documents d WHERE ",
            document_visibility!(hidden),
            "),
                EXISTS(SELECT 1 FROM project_statuses),
                EXISTS(SELECT 1 FROM ticket_tags),
                EXISTS(SELECT 1 FROM document_tags)"
        ))?
        .query_row([], |row| {
            Ok(GraphProbe {
                dependencies: row.get(0)?,
                plan_tickets: row.get(1)?,
                plan_documents: row.get(2)?,
                numeric_mentions: row.get(3)?,
                activity_graph_numbers: row.get(4)?,
                context_mentions: row.get(5)?,
                activity_graph_targets: row.get(6)?,
                activity_mentions: row.get(7)?,
                supporting_documents: row.get(8)?,
                ticket_parents: row.get(9)?,
                related: row.get(10)?,
                discovered: row.get(11)?,
                ticket_documents: row.get(12)?,
                has_hidden_details: row.get(13)?,
                has_project_statuses: row.get(14)?,
                has_ticket_tags: row.get(15)?,
                has_document_tags: row.get(16)?,
            })
        })?)
}

use crate::{Error, Workspace, documents::document_visibility};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const MAX_NODES: usize = 100;
const MAX_EXPANSIONS: usize = 8;
const GROUP_LIMIT: usize = 50;
const MAX_EDGES: usize = 300;

/// Most recently changed first: a ticket or Document by its last update, a Plan by its newest
/// ticket. Used for paging and for listing the shown items.
const RECENCY: &str = "COALESCE((SELECT updated_at FROM tickets WHERE id = e.id), (SELECT updated_at FROM documents WHERE id = e.id), (SELECT MAX(updated_at) FROM tickets WHERE plan_id = e.id), '')";

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct ContextGraphNode {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub ticket_reference: Option<String>,
    pub state: Option<String>,
    /// Tickets only, when one shows a status of its Project.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_status: Option<crate::ProjectStatusRef>,
    pub trashed: bool,
    pub activity_detail: bool,
}
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct ContextGraphEdge {
    pub source: String,
    pub target: String,
    pub kind: String,
    pub explanation: Option<String>,
}
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextGraphPage {
    pub anchor: String,
    pub group: usize,
    /// A continuation's `next_offset` is accepted as is, so what a graph emits can be passed back.
    #[serde(alias = "next_offset")]
    pub offset: usize,
}
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct ContextGraphContinuation {
    pub anchor: String,
    pub group: usize,
    pub kind: String,
    pub next_offset: Option<usize>,
}
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct ContextGraph {
    pub center: String,
    pub nodes: Vec<ContextGraphNode>,
    pub edges: Vec<ContextGraphEdge>,
    pub omitted: bool,
    pub omitted_groups: Vec<String>,
    pub continuations: Vec<ContextGraphContinuation>,
    pub hidden_details: bool,
    pub max_nodes: usize,
    pub max_edges: usize,
    pub max_work: usize,
}

impl Workspace {
    pub fn context_graph(
        &self,
        reference: &str,
        include_details: bool,
    ) -> Result<ContextGraph, Error> {
        self.context_graph_expanded(reference, include_details, &[])
    }

    pub fn context_graph_expanded(
        &self,
        reference: &str,
        include_details: bool,
        expanded_ids: &[String],
    ) -> Result<ContextGraph, Error> {
        self.context_graph_with_pages(reference, include_details, expanded_ids, &[])
    }

    pub fn context_graph_with_pages(
        &self,
        reference: &str,
        include_details: bool,
        expanded_ids: &[String],
        pages: &[ContextGraphPage],
    ) -> Result<ContextGraph, Error> {
        if expanded_ids.len() + pages.len() > MAX_EXPANSIONS {
            return Err(Error::InvalidBatch(format!(
                "at most {MAX_EXPANSIONS} graph expansions are allowed"
            )));
        }
        crate::read_scope::run(&self.connection, |tx| {
            let center: String = if reference.starts_with("T-") {
                crate::relationships::id(tx, reference)?
            } else {
                tx.query_row("SELECT id FROM entities WHERE id = ?1", [reference], |r| {
                    r.get(0)
                })
                .optional()?
                .ok_or_else(|| Error::NotFound(reference.to_owned()))?
            };
            let probe = probe_graph(tx)?;
            // Each independently indexed direction has its own limit: a hub in one
            // relationship cannot consume all the work reserved for other groups.
            let groups = GROUPS;
            let mut ids = BTreeSet::from([center.clone()]);
            let mut edges = Vec::new();
            let mut hidden_details = false;
            let mut seen = BTreeSet::new();
            let mut omitted = false;
            let mut omitted_groups = BTreeSet::new();
            let mut continuations = BTreeMap::<(String, usize), ContextGraphContinuation>::new();
            let mut anchors = vec![(center.clone(), None)];
            anchors.extend(expanded_ids.iter().cloned().map(|id| (id, None)));
            // A page implies every earlier page of its group: the continuation chain is
            // walked in order, so asking for page N alone still loads pages 1..N.
            let mut wanted_pages = BTreeSet::new();
            for page in pages {
                if page.group >= groups.len()
                    || page.offset == 0
                    || page.offset > 200
                    || page.offset % GROUP_LIMIT != 0
                {
                    return Err(Error::InvalidBatch("invalid graph continuation".into()));
                }
                for offset in (GROUP_LIMIT..=page.offset).step_by(GROUP_LIMIT) {
                    wanted_pages.insert((page.anchor.clone(), page.group, offset));
                }
            }
            for (anchor, group, offset) in wanted_pages {
                anchors.push((anchor, Some((group, offset))));
            }
            let mut queue = VecDeque::from(anchors);
            let mut queried = BTreeSet::new();
            let mut stalled = 0;
            while let Some((anchor, page)) = queue.pop_front() {
                if !ids.contains(&anchor)
                    || page.is_some_and(|(group, _)| !queried.contains(&(anchor.clone(), group)))
                {
                    queue.push_back((anchor, page));
                    stalled += 1;
                    if stalled >= queue.len() {
                        // What is left targets items that are no longer visible (deleted,
                        // trashed details, or dropped by a newer snapshot): ignore it.
                        break;
                    }
                    continue;
                }
                stalled = 0;
                if let Some((group, offset)) = page
                    && continuations
                        .get(&(anchor.clone(), group))
                        .and_then(|item| item.next_offset)
                        != Some(offset)
                {
                    // A fresh snapshot can have fewer rows; do not skip ahead.
                    continue;
                }
                let mut candidate_groups = Vec::new();
                for (group, spec) in groups.iter().enumerate() {
                    if page.is_some_and(|(selected, _)| selected != group) {
                        continue;
                    }
                    let key = (anchor.clone(), group);
                    if !probe.has(spec.backing) {
                        queried.insert(key.clone());
                        continuations.remove(&key);
                        continue;
                    }
                    let offset = page.map_or(0, |(_, offset)| offset);
                    let sql = format!("{} OFFSET ?3", group_with_bound_limit(spec.sql));
                    let mut statement = tx.prepare_cached(&sql)?;
                    let rows = statement
                        .query_map(
                            params![anchor, (GROUP_LIMIT + 1) as i64, offset as i64],
                            |r| {
                                Ok((
                                    r.get::<_, String>(0)?,
                                    r.get::<_, String>(1)?,
                                    r.get::<_, Option<String>>(2)?,
                                ))
                            },
                        )?
                        .collect::<Result<Vec<_>, _>>()?;
                    queried.insert(key.clone());
                    if rows.len() > GROUP_LIMIT {
                        continuations.insert(
                            key,
                            ContextGraphContinuation {
                                anchor: anchor.clone(),
                                group,
                                kind: spec.kind.to_owned(),
                                next_offset: (offset < 200).then_some(offset + GROUP_LIMIT),
                            },
                        );
                    } else {
                        continuations.remove(&key);
                    }
                    let mut candidates = Vec::new();
                    for (source, target, explanation) in rows.into_iter().take(GROUP_LIMIT) {
                        if target.is_empty() {
                            continue;
                        }
                        let kind = if spec.kind == "document" && explanation.is_some() {
                            "spec"
                        } else {
                            spec.kind
                        };
                        candidates.push((source, target, kind.to_owned(), explanation));
                    }
                    candidate_groups.push(candidates.into_iter());
                }
                let mut candidates = Vec::new();
                loop {
                    let before = candidates.len();
                    for group in &mut candidate_groups {
                        if let Some(candidate) = group.next() {
                            candidates.push(candidate);
                        }
                    }
                    if before == candidates.len() {
                        break;
                    }
                }
                let mut hidden = BTreeSet::new();
                if !include_details && probe.has_hidden_details && !candidates.is_empty() {
                    let mut candidate_ids = BTreeSet::from([anchor.as_str()]);
                    for (source, target, _, _) in &candidates {
                        candidate_ids.insert(source.as_str());
                        candidate_ids.insert(target.as_str());
                    }
                    let ids_json = serde_json::to_string(&candidate_ids)?;
                    let mut statement = tx.prepare_cached(
                        concat!(
                            "SELECT d.id FROM documents d WHERE d.id IN (SELECT value FROM json_each(?1)) AND ",
                            document_visibility!(hidden),
                        ),
                    )?;
                    hidden.extend(
                        statement
                            .query_map([ids_json], |r| r.get::<_, String>(0))?
                            .collect::<Result<Vec<_>, _>>()?,
                    );
                }
                for (source, target, kind, explanation) in candidates {
                    if !seen.insert((
                        source.clone(),
                        target.clone(),
                        kind.clone(),
                        explanation.clone(),
                    )) {
                        continue;
                    }
                    let other = if source == anchor { &target } else { &source };
                    if !ids.contains(other) {
                        if hidden.contains(other) && !include_details && other != &center {
                            hidden_details = true;
                            continue;
                        }
                        if !ids.contains(other) && ids.len() == MAX_NODES {
                            omitted = true;
                            omitted_groups.insert(kind.clone());
                            continue;
                        }
                        if edges.len() == MAX_EDGES {
                            omitted = true;
                            omitted_groups.insert(kind.clone());
                            break;
                        }
                        ids.insert(other.clone());
                    }
                    if edges.len() == MAX_EDGES {
                        omitted = true;
                        omitted_groups.insert(kind.clone());
                        break;
                    }
                    edges.push(ContextGraphEdge {
                        source,
                        target,
                        kind,
                        explanation,
                    });
                }
            }
            // Check edges between selected neighbors under an independent, bounded
            // per-anchor quota. Each subquery can stop on its adjacency index.
            let anchors = GraphAnchors::new(ids.iter().filter(|id| *id != &center))?;
            const INDUCED_QUOTA: usize = 2;
            let mut over_quota = Vec::new();
            for spec in &groups {
                if !probe.has(spec.backing) {
                    continue;
                }
                let rows = anchors.adjacency_rows(tx, spec.sql, INDUCED_QUOTA)?;
                for (index, (source, target, explanation)) in rows {
                    let kind = if spec.kind == "document" && explanation.is_some() {
                        "spec"
                    } else {
                        spec.kind
                    };
                    let key = (
                        source.clone(),
                        target.clone(),
                        kind.to_owned(),
                        explanation.clone(),
                    );
                    if index >= INDUCED_QUOTA {
                        over_quota.push(key);
                        continue;
                    }
                    if !ids.contains(&source) || !ids.contains(&target) {
                        continue;
                    }
                    if !seen.insert(key) {
                        continue;
                    }
                    if edges.len() == MAX_EDGES {
                        omitted = true;
                        omitted_groups.insert(kind.to_owned());
                        break;
                    }
                    edges.push(ContextGraphEdge {
                        source,
                        target,
                        kind: kind.to_owned(),
                        explanation,
                    });
                }
            }
            // The quota only hides a connection that joins two visible items and that
            // no other row drew; a plan's tickets are usually emitted from each
            // ticket's own membership row.
            for key in over_quota {
                if ids.contains(&key.0) && ids.contains(&key.1) && !seen.contains(&key) {
                    omitted = true;
                    omitted_groups.insert(key.2);
                }
            }
            for continuation in continuations.values_mut() {
                omitted = true;
                omitted_groups.insert(continuation.kind.clone());
                if ids.len() >= MAX_NODES || edges.len() >= MAX_EDGES {
                    continuation.next_offset = None;
                }
            }
            let nodes = graph_nodes(tx, &ids, probe.has_project_statuses)?;
            Ok(ContextGraph {
                center,
                nodes,
                edges,
                omitted,
                omitted_groups: omitted_groups.into_iter().collect(),
                continuations: continuations.into_values().collect(),
                hidden_details,
                max_nodes: MAX_NODES,
                max_edges: MAX_EDGES,
                max_work: groups.len()
                    * ((MAX_EXPANSIONS + 1) * (GROUP_LIMIT + 1)
                        + (MAX_NODES - 1) * (INDUCED_QUOTA + 1))
                    + MAX_EXPANSIONS * (200 + GROUP_LIMIT + 1),
            })
        })
    }
}

fn graph_nodes(
    tx: &rusqlite::Connection,
    ids: &BTreeSet<String>,
    has_project_statuses: bool,
) -> Result<Vec<ContextGraphNode>, Error> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let ids_json = serde_json::to_string(ids)?;
    let status_ref = if has_project_statuses {
        crate::statuses::ref_sql("tickets")
    } else {
        "NULL".to_owned()
    };
    let sql = format!(
        "SELECT id, 'ticket', reference || ' · ' || substr(title, 1, 200), status, trashed, 0, reference, {status_ref} FROM tickets WHERE id IN (SELECT value FROM json_each(?1)) UNION ALL SELECT d.id, 'document', {}, NULL, d.trashed, {hidden}, NULL, NULL FROM documents d WHERE d.id IN (SELECT value FROM json_each(?1)) UNION ALL SELECT id, 'plan', substr(name, 1, 200), CASE WHEN archived THEN 'Archived' ELSE 'Active' END, 0, 0, NULL, NULL FROM plans WHERE id IN (SELECT value FROM json_each(?1))",
        crate::documents::HEADING,
        hidden = document_visibility!(hidden),
    );
    let mut statement = tx.prepare_cached(&sql)?;
    let mut nodes = statement
        .query_map([ids_json], |r| {
            Ok(ContextGraphNode {
                id: r.get(0)?,
                kind: r.get(1)?,
                label: r.get(2)?,
                state: r.get(3)?,
                trashed: r.get(4)?,
                activity_detail: r.get(5)?,
                ticket_reference: r.get(6)?,
                project_status: r.get(7)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    nodes.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(nodes)
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A bounded page of workspace candidates. The cursor advances through the
/// underlying identities even when filters reject every candidate in a page.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct WorkspaceGraphRequest {
    pub cursor: Option<String>,
    pub search: Option<String>,
    pub kind: Option<String>,
    pub tag: Option<String>,
    pub relationship: Option<String>,
    pub include_details: bool,
    pub adjacency_limit: usize,
    pub visible_ids: Vec<String>,
    pub hydrate_only: bool,
    pub node_limit: Option<usize>,
    pub edge_limit: Option<usize>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct WorkspaceGraph {
    pub node_tags: BTreeMap<String, String>,
    /// How many connections each shown item has in the whole workspace, shown or not.
    pub connection_counts: BTreeMap<String, usize>,
    pub nodes: Vec<ContextGraphNode>,
    /// Items matching the search, type and tag filters across the workspace.
    pub total: usize,
    pub edges: Vec<ContextGraphEdge>,
    pub next_cursor: Option<String>,
    pub omitted: bool,
    pub omitted_groups: Vec<String>,
}

/// The item types a workspace graph can be limited to.
const NODE_KINDS: [&str; 3] = ["ticket", "document", "plan"];

/// The relationship names a workspace graph can be limited to: every group's kind, and `spec`,
/// the name of a Plan's primary-spec connection.
fn relationship_names() -> Vec<&'static str> {
    let mut names: Vec<&str> = GROUPS.iter().map(|group| group.kind).collect();
    names.push("spec");
    names.sort_unstable();
    names.dedup();
    names
}

/// Reject a filter or cursor that could only produce an empty or restarted page, so a caller
/// is told instead of looping on a first page that never advances.
fn validate_workspace_request(request: &WorkspaceGraphRequest) -> Result<(), Error> {
    if let Some(kind) = request.kind.as_deref().filter(|kind| !kind.is_empty())
        && !NODE_KINDS.contains(&kind)
    {
        return Err(Error::InvalidGraphRequest(format!(
            "unknown kind '{kind}'; use one of {}",
            NODE_KINDS.join(", ")
        )));
    }
    if let Some(wanted) = request
        .relationship
        .as_deref()
        .filter(|name| !name.is_empty())
    {
        let names = relationship_names();
        if !names.contains(&wanted) {
            return Err(Error::InvalidGraphRequest(format!(
                "unknown relationship '{wanted}'; use one of {}",
                names.join(", ")
            )));
        }
    }
    if let Some(cursor) = request
        .cursor
        .as_deref()
        .filter(|cursor| !cursor.is_empty())
        && !cursor.contains('|')
    {
        return Err(Error::InvalidGraphRequest(
            "invalid cursor; pass a next_cursor returned by a previous page".into(),
        ));
    }
    Ok(())
}

impl Workspace {
    pub fn workspace_graph(
        &self,
        request: &WorkspaceGraphRequest,
    ) -> Result<WorkspaceGraph, Error> {
        validate_workspace_request(request)?;
        crate::read_scope::run(&self.connection, |tx| {
            let probe = probe_graph(tx)?;
            let node_limit = if request.hydrate_only {
                request.node_limit.unwrap_or(100).clamp(1, 250)
            } else {
                100
            };
            let edge_limit = request.edge_limit.unwrap_or(MAX_EDGES).clamp(1, 600);
            let visible_truncated = request.visible_ids.len() > node_limit;
            let mut ids: BTreeSet<String> = request
                .visible_ids
                .iter()
                .take(node_limit)
                .cloned()
                .collect();
            let remaining = node_limit.saturating_sub(ids.len()).min(50);
            // Filters select candidates before paging so a match anywhere in the
            // workspace is reachable, not only within the first page of identities.
            let mut filter =
                String::from("FROM entities e WHERE e.kind IN ('ticket','document','plan')");
            let mut args: Vec<rusqlite::types::Value> = Vec::new();
            // Trash is not part of the workspace map; a connected item that is trashed
            // later stays visible (marked) until the next full load.
            filter.push_str(" AND NOT COALESCE((SELECT trashed FROM tickets WHERE id = e.id), (SELECT trashed FROM documents WHERE id = e.id), 0)");
            if let Some(kind) = request.kind.as_deref().filter(|s| !s.is_empty()) {
                filter.push_str(" AND e.kind = ?");
                args.push(kind.to_owned().into());
            }
            if !request.include_details && probe.has_hidden_details {
                filter.push_str(concat!(
                    " AND NOT EXISTS (SELECT 1 FROM documents d WHERE d.id = e.id AND ",
                    document_visibility!(hidden),
                    ")"
                ));
            }
            if let Some(search) = request.search.as_deref().filter(|s| !s.trim().is_empty()) {
                // Same rule as Document search: every word is a prefix term, so partial words
                // match as the user types.
                let words: Vec<&str> = search.split_whitespace().collect();
                let expression = words
                    .iter()
                    .map(|word| format!("\"{}\"*", word.replace('"', "\"\"")))
                    .collect::<Vec<_>>()
                    .join(" ");
                filter.push_str(" AND (");
                for (index, (table, fts)) in [
                    ("tickets", "ticket_graph_fts"),
                    ("documents", "document_fts"),
                    ("plans", "plan_graph_fts"),
                ]
                .into_iter()
                .enumerate()
                {
                    if index > 0 {
                        filter.push_str(" OR ");
                    }
                    filter.push_str(&format!(
                    "e.id IN (SELECT {table}.id FROM {fts} CROSS JOIN {table} ON {table}.rowid = {fts}.rowid WHERE {fts} MATCH ?)"
                ));
                    args.push(expression.clone().into());
                }
                // A Document is also found by its visible heading, which can come from the
                // originating update's brief and is not in the full-text index. Compute
                // `lower({HEADING})` once per row in a non-flattened derived table before
                // per-word `LIKE` filters.
                filter.push_str(&format!(
                    " OR e.id IN (SELECT id FROM (SELECT d.id AS id, lower({}) AS heading FROM documents d LIMIT -1) WHERE ",
                    crate::documents::HEADING
                ));
                for (index, word) in words.iter().enumerate() {
                    if index > 0 {
                        filter.push_str(" AND ");
                    }
                    filter.push_str("heading LIKE ? ESCAPE '\\'");
                    let escaped = word
                        .to_ascii_lowercase()
                        .replace('\\', "\\\\")
                        .replace('%', "\\%")
                        .replace('_', "\\_");
                    args.push(format!("%{escaped}%").into());
                }
                filter.push_str("))");
            }
            if let Some(tag) = request.tag.as_deref().filter(|s| !s.is_empty()) {
                let tag = tag.trim().to_lowercase();
                filter.push_str(" AND (e.id IN (SELECT ticket_id FROM ticket_tags WHERE tag_name = ?) OR e.id IN (SELECT document_id FROM document_tags WHERE tag_name = ?))");
                args.push(tag.clone().into());
                args.push(tag.into());
            }
            let total: usize = tx.query_row(
                &format!("SELECT COUNT(*) {filter}"),
                rusqlite::params_from_iter(args.iter()),
                |row| row.get::<_, i64>(0),
            )? as usize;
            let mut candidates = if request.hydrate_only {
                Vec::new()
            } else {
                let mut page_args = args.clone();
                // The cursor is the last item's recency and id; paging continues strictly after it.
                let after = match request.cursor.as_deref().and_then(|c| c.split_once('|')) {
                    Some((recency, id)) => {
                        page_args.push(recency.to_owned().into());
                        page_args.push(recency.to_owned().into());
                        page_args.push(id.to_owned().into());
                        format!(" AND ({RECENCY} < ? OR ({RECENCY} = ? AND e.id > ?))")
                    }
                    None => String::new(),
                };
                page_args.push(((remaining + 1) as i64).into());
                // A relationship filter selects candidates before paging too, so a match
                // deep in the workspace is not hidden behind pages of unrelated items.
                let mut related = String::new();
                if let Some(wanted) = request.relationship.as_deref() {
                    // `spec` is the primary-spec flavour of a Document connection.
                    let (group_kind, only_spec) = if wanted == "spec" {
                        ("document", " AND c IS NOT NULL")
                    } else {
                        (wanted, "")
                    };
                    let probes: Vec<String> = GROUPS
                        .iter()
                        .filter(|group| group.kind == group_kind && probe.has(group.backing))
                        .map(|group| {
                            format!(
                                "EXISTS (WITH g(a, b, c) AS ({}) SELECT 1 FROM g WHERE b <> ''{only_spec})",
                                group.sql.replace("?1", "e.id").replace("?2", "1000")
                            )
                        })
                        .collect();
                    related = if probes.is_empty() {
                        " AND 0".to_owned()
                    } else {
                        format!(" AND ({})", probes.join(" OR "))
                    };
                }
                let mut stmt = tx.prepare(&format!(
                "SELECT e.id, {RECENCY} AS recency {filter}{related}{after} ORDER BY recency DESC, e.id LIMIT ?"
            ))?;
                stmt.query_map(rusqlite::params_from_iter(page_args.iter()), |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?
            };
            let more = candidates.len() > remaining;
            candidates.truncate(remaining);
            let next_cursor = if more {
                candidates
                    .last()
                    .map(|(id, recency)| format!("{recency}|{id}"))
                    .or_else(|| request.cursor.clone())
            } else {
                None
            };
            ids.extend(candidates.into_iter().map(|(id, _)| id));
            let mut nodes = graph_nodes(tx, &ids, probe.has_project_statuses)?;
            nodes.retain(|node| {
                ids.contains(&node.id)
                    && (request.include_details || !node.activity_detail)
                    && request.kind.as_deref().is_none_or(|kind| kind == node.kind)
            });
            ids = nodes.iter().map(|node| node.id.clone()).collect();
            let mut node_tags = BTreeMap::new();
            if !ids.is_empty() && (probe.has_ticket_tags || probe.has_document_tags) {
                let ids_json = serde_json::to_string(&ids)?;
                let mut stmt = tx.prepare_cached(
                    "SELECT e.id, coalesce((SELECT group_concat(tag_name, ', ') FROM (SELECT tag_name FROM ticket_tags WHERE ticket_id=e.id ORDER BY tag_name)), (SELECT group_concat(tag_name, ', ') FROM (SELECT tag_name FROM document_tags WHERE document_id=e.id ORDER BY tag_name))) FROM entities e WHERE e.id IN (SELECT value FROM json_each(?1))",
                )?;
                for row in stmt.query_map([ids_json], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
                })? {
                    let (id, tag) = row?;
                    if let Some(tag) = tag {
                        node_tags.insert(
                            id,
                            request
                                .tag
                                .as_ref()
                                .map_or(tag, |t| t.trim().to_lowercase()),
                        );
                    }
                }
            }
            let mut edges = Vec::new();
            let mut seen = BTreeSet::new();
            let mut omitted_groups = BTreeSet::new();
            let adjacency_limit = request.adjacency_limit.clamp(3, 12);
            let mut over_limit = Vec::new();
            let mut anchors = GraphAnchors::new(ids.iter())?;
            for group in &GROUPS {
                if !probe.has(group.backing)
                    || request
                        .relationship
                        .as_deref()
                        .is_some_and(|filter| filter != group.kind)
                {
                    continue;
                }
                let rows = anchors.adjacency_rows(tx, group.sql, adjacency_limit)?;
                for (index, (source, target, explanation)) in rows {
                    let edge_kind = if group.kind == "document" && explanation.is_some() {
                        "spec"
                    } else {
                        group.kind
                    };
                    let key = (
                        source.clone(),
                        target.clone(),
                        edge_kind.to_owned(),
                        explanation.clone(),
                    );
                    if index >= adjacency_limit {
                        over_limit.push(key);
                        continue;
                    }
                    // An edge to an item outside this page is not hidden by a limit;
                    // it appears once that item is loaded.
                    if !ids.contains(&source) || !ids.contains(&target) {
                        continue;
                    }
                    if !seen.insert(key) {
                        continue;
                    }
                    if edges.len() == edge_limit {
                        omitted_groups.insert(group.kind.to_owned());
                        continue;
                    }
                    edges.push(ContextGraphEdge {
                        source,
                        target,
                        kind: edge_kind.to_owned(),
                        explanation,
                    });
                }
            }
            // Only a connection between two shown items that no other row drew is hidden.
            for key in over_limit {
                if ids.contains(&key.0) && ids.contains(&key.1) && !seen.contains(&key) {
                    omitted_groups.insert(key.2);
                }
            }
            if request.relationship.is_some() {
                let connected: BTreeSet<&String> = edges
                    .iter()
                    .flat_map(|edge| [&edge.source, &edge.target])
                    .collect();
                nodes.retain(|node| connected.contains(&node.id));
                anchors = GraphAnchors::new(nodes.iter().map(|node| &node.id))?;
            }
            // List the shown items newest first, like paging does.
            let mut recency = BTreeMap::new();
            if !nodes.is_empty() {
                let node_ids: Vec<&str> = nodes.iter().map(|node| node.id.as_str()).collect();
                let ids_json = serde_json::to_string(&node_ids)?;
                let mut stmt = tx.prepare_cached(&format!(
                    "SELECT e.id, {RECENCY} FROM entities e WHERE e.id IN (SELECT value FROM json_each(?1))"
                ))?;
                for row in stmt.query_map([ids_json], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })? {
                    let (id, key) = row?;
                    recency.insert(id, key);
                }
            }
            let connection_counts =
                anchors.connection_counts(tx, request.include_details, &probe)?;
            nodes.sort_by(|a, b| {
                recency
                    .get(&b.id)
                    .cmp(&recency.get(&a.id))
                    .then_with(|| a.id.cmp(&b.id))
            });
            Ok(WorkspaceGraph {
                node_tags,
                connection_counts,
                nodes,
                total,
                edges,
                next_cursor,
                omitted: more || visible_truncated || !omitted_groups.is_empty(),
                omitted_groups: omitted_groups.into_iter().collect(),
            })
        })
    }
}

type EdgeFields = (String, String, Option<String>);

fn group_with_bound_limit(sql: &str) -> String {
    // A bare LIMIT parameter makes SQLite recompile the statement on bind.
    sql.replace("?2", "CAST(?2 AS INTEGER)")
}

// Bind one ID directly. For larger sets, JSON gives SQLite a table of anchors
// so it only compiles each indexed lookup once per direction.
enum GraphAnchors<'a> {
    Empty,
    One(&'a str),
    Batch(String),
}

impl<'a> GraphAnchors<'a> {
    fn new(ids: impl Iterator<Item = &'a String>) -> Result<Self, Error> {
        let ids = ids.collect::<Vec<_>>();
        Ok(match ids.as_slice() {
            [] => Self::Empty,
            [id] => Self::One(id),
            _ => Self::Batch(serde_json::to_string(&ids)?),
        })
    }

    // Return each anchor's ordered neighbors and one extra row to detect omissions.
    // The index starts at zero again for every anchor.
    fn adjacency_rows(
        &self,
        tx: &rusqlite::Connection,
        sql: &str,
        quota: usize,
    ) -> Result<Vec<(usize, EdgeFields)>, Error> {
        let mut rows = Vec::new();
        let ids = match self {
            Self::Empty => return Ok(rows),
            Self::One(id) => {
                let mut stmt = tx.prepare_cached(&group_with_bound_limit(sql))?;
                let mut neighbors = stmt.query(params![id, quota + 1])?;
                while let Some(row) = neighbors.next()? {
                    rows.push((rows.len(), (row.get(0)?, row.get(1)?, row.get(2)?)));
                }
                return Ok(rows);
            }
            Self::Batch(ids) => ids,
        };
        let group = group_with_bound_limit(sql).replace("?1", "anchor.value");
        let mut stmt = tx.prepare_cached(&format!(
            "SELECT (
                WITH edges(source, target, explanation) AS ({group})
                SELECT json_group_array(json_array(source, target, explanation)) FROM edges
             ) FROM json_each(?1) AS anchor ORDER BY anchor.key"
        ))?;
        let batches = stmt.query_map(params![ids, quota + 1], |row| row.get::<_, String>(0))?;
        for batch in batches {
            let neighbors: Vec<EdgeFields> = serde_json::from_str(&batch?)?;
            rows.extend(neighbors.into_iter().enumerate());
        }
        Ok(rows)
    }

    fn connection_counts(
        &self,
        tx: &rusqlite::Connection,
        include_details: bool,
        probe: &GraphProbe,
    ) -> Result<BTreeMap<String, usize>, Error> {
        let mut counts = BTreeMap::new();
        let (anchor, from, ids) = match self {
            Self::Empty => return Ok(counts),
            Self::One(id) => ("?1", "", *id),
            Self::Batch(ids) => ("anchor.value", "FROM json_each(?1) AS anchor", ids.as_str()),
        };
        for group in &GROUPS {
            if !probe.has(group.backing) {
                continue;
            }
            let visible = if !include_details
                && probe.has_hidden_details
                && group.can_touch_document
            {
                concat!(
                    " AND NOT EXISTS (SELECT 1 FROM documents d WHERE d.id IN (edges.source, edges.target) AND ",
                    document_visibility!(hidden),
                    ")"
                )
            } else {
                ""
            };
            // Each direction counts up to 1,000 rows per node before excluding
            // unresolved mentions and hidden update details.
            let group_sql = group.sql.replace("?1", anchor).replace("?2", "1000");
            let mut stmt = tx.prepare_cached(&format!(
                "SELECT {anchor} AS anchor, (
                    WITH edges(source, target, explanation) AS ({group_sql})
                    SELECT COUNT(*) FROM edges WHERE target <> ''{visible}
                 ) {from}"
            ))?;
            let mut rows = stmt.query([ids])?;
            while let Some(row) = rows.next()? {
                let count: usize = row.get(1)?;
                if count > 0 {
                    *counts.entry(row.get::<_, String>(0)?).or_default() += count;
                }
            }
        }
        Ok(counts)
    }
}

#[cfg(test)]
mod tests {
    use super::{Workspace, WorkspaceGraphRequest};
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    #[test]
    fn graph_reads_compile_bounded_sql_as_the_visible_set_grows() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let plan = workspace.create_plan("Hub").unwrap();
        let mut visible_ids = vec![plan.id.clone()];

        // SQLite authorizes column reads when compiling SQL. Counting them catches
        // repeated per-anchor subqueries even when they run as one statement.
        let reads = Arc::new(AtomicUsize::new(0));
        let counter = reads.clone();
        workspace
            .connection
            .authorizer(Some(move |context: AuthContext<'_>| {
                if matches!(context.action, AuthAction::Read { .. }) {
                    counter.fetch_add(1, Ordering::Relaxed);
                }
                Authorization::Allow
            }));
        let mut measure = |members: usize| {
            while visible_ids.len() <= members {
                let ticket = workspace
                    .create_ticket_in_context("Member", None, Some(&plan.id))
                    .unwrap();
                visible_ids.push(ticket.id);
            }
            reads.store(0, Ordering::Relaxed);
            let map = workspace
                .workspace_graph(&WorkspaceGraphRequest {
                    visible_ids: visible_ids.clone(),
                    hydrate_only: true,
                    ..Default::default()
                })
                .unwrap();
            let map_reads = reads.swap(0, Ordering::Relaxed);
            assert_eq!(map.connection_counts[&plan.id], members);
            assert_eq!(map.edges.len(), members);

            let graph = workspace.context_graph(&plan.id, false).unwrap();
            assert_eq!(graph.edges.len(), members);
            (map_reads, reads.load(Ordering::Relaxed))
        };

        let (small_map, small_graph) = measure(2);
        let (large_map, large_graph) = measure(16);
        assert!(small_map > 0 && small_graph > 0);
        assert!(
            large_map <= small_map * 2 && large_graph <= small_graph * 2,
            "column reads during preparation grew from {small_map} to {large_map} for the workspace graph, and from {small_graph} to {large_graph} for the plan"
        );
    }
}
