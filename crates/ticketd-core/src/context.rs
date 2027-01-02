use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{
    Error, GithubPullRequestCheckStatus, GithubPullRequestProblem, GithubPullRequestReviewDecision,
    GithubPullRequestRevision, GithubPullRequestState, GithubPullRequestWatch, Status, Workspace,
    source::github::GithubSource, ticket_from_row,
};

const PAGE: usize = 20;
const TEXT: usize = 4096;
const LABEL: usize = 256;

#[derive(Debug, Default, Deserialize)]
pub struct ContextOptions {
    pub project: bool,
    pub plan: bool,
    pub relationships: bool,
    pub activities: bool,
    #[serde(default)]
    pub latest_update: bool,
    #[serde(default)]
    pub evidence: bool,
    /// The linked GitHub pull requests and their device-local observations.
    #[serde(default)]
    pub pull_requests: bool,
    pub backlinks: bool,
    /// The Documents the ticket attaches, mentions in its text or mentions in an update.
    #[serde(default)]
    pub documents: bool,
    /// The source's comments and events for an externally sourced ticket.
    #[serde(default)]
    pub conversation: bool,
    pub offset: u32,
}
#[derive(Debug, Serialize)]
pub struct BoundedText {
    pub text: String,
    pub truncated: bool,
}
#[derive(Debug, Serialize)]
pub struct ContextPage<T> {
    pub items: Vec<T>,
    pub next_offset: Option<u32>,
}
#[derive(Debug, Serialize)]
pub struct ContextTicket {
    pub reference: String,
    pub id: String,
    pub title: BoundedText,
    pub body: BoundedText,
    pub status: Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_status: Option<crate::ProjectStatusRef>,
    pub trashed: bool,
    pub availability: Option<String>,
    pub tags: ContextPage<BoundedText>,
}
#[derive(Debug, Serialize)]
pub struct ContextLink {
    pub id: String,
    pub name: BoundedText,
    pub archived: Option<bool>,
}
#[derive(Debug, Serialize)]
pub struct ContextRelated {
    pub reference: String,
    pub title: BoundedText,
    pub status: Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_status: Option<crate::ProjectStatusRef>,
    pub trashed: bool,
    pub unresolved: bool,
}
/// How far along a ticket's subtickets are, over all of them rather than the page shown.
#[derive(Debug, Serialize)]
pub struct ContextProgress {
    pub total: u64,
    pub done: u64,
}
#[derive(Debug, Serialize)]
pub struct ContextRelationships {
    pub parent: Option<ContextRelated>,
    pub children: ContextPage<ContextRelated>,
    pub children_progress: ContextProgress,
    pub prerequisites: ContextPage<ContextRelated>,
    pub blocking: ContextPage<ContextRelated>,
    pub related: ContextPage<ContextRelated>,
    pub discovered_while: ContextPage<ContextRelated>,
    pub discoveries: ContextPage<ContextRelated>,
    pub duplicate_of: Option<ContextRelated>,
    /// The canonical issue an external source named for this duplicate: an
    /// external reference (possibly resolved to a local ticket) or explicitly unknown.
    pub external_duplicate_of: Option<crate::source::DuplicateTarget>,
    pub duplicates: ContextPage<ContextRelated>,
}
#[derive(Debug, Serialize)]
pub struct ContextActivity {
    pub id: String,
    pub supporting_document_id: Option<String>,
    pub fetch_details: Option<String>,
    /// The command that reads the whole brief; present only when `brief` was cut short.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fetch_brief: Option<String>,
    pub brief: BoundedText,
    pub reported_at: String,
    pub updated_at: String,
    pub editing_agent: Option<BoundedText>,
}
/// A Document the ticket relates to, with how it got there.
#[derive(Debug, Serialize)]
pub struct ContextDocument {
    pub id: String,
    /// `explicit` (attached), `description` (mentioned in the ticket text) or
    /// `update` (mentioned in an update; `activity_id` names it).
    pub source: String,
    pub activity_id: Option<String>,
    pub heading: BoundedText,
    pub trashed: bool,
    pub fetch: String,
}
#[derive(Debug, Serialize)]
pub struct ContextEvidence {
    pub id: String,
    pub kind: String,
    pub name: BoundedText,
    pub value: BoundedText,
    pub created_at: String,
    pub updated_at: String,
    pub editing_agent: Option<BoundedText>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextPullRequestFreshness {
    Current,
    Stale,
    Missing,
    Unavailable,
}
#[derive(Debug, Serialize)]
pub struct ContextPullRequestKey {
    pub repository: BoundedText,
    pub number: u32,
}

#[derive(Debug, Serialize)]
pub struct ContextPullRequestChecks {
    pub status: GithubPullRequestCheckStatus,
    pub head_sha: String,
    pub revision: Option<GithubPullRequestRevision>,
}

#[derive(Debug, Serialize)]
pub struct ContextPullRequestReview {
    pub decision: GithubPullRequestReviewDecision,
}

#[derive(Debug, Serialize)]
pub struct ContextPullRequestObservation {
    pub title: BoundedText,
    pub state: GithubPullRequestState,
    pub ended_at: Option<DateTime<Utc>>,
    pub last_checked_at: DateTime<Utc>,
    pub review: Option<ContextPullRequestReview>,
    pub checks: Option<ContextPullRequestChecks>,
}

#[derive(Debug, Serialize)]
pub struct ContextPullRequest {
    pub key: ContextPullRequestKey,
    pub freshness: ContextPullRequestFreshness,
    pub observation: Option<ContextPullRequestObservation>,
    pub problem: Option<GithubPullRequestProblem>,
    pub login: Option<BoundedText>,
}

impl ContextPullRequest {
    fn from_watch(watch: GithubPullRequestWatch, now: DateTime<Utc>) -> Self {
        let freshness = match (&watch.observation, &watch.problem) {
            (Some(_), None) if watch.fresh_until.is_none_or(|deadline| deadline > now) => {
                ContextPullRequestFreshness::Current
            }
            (Some(_), _) => ContextPullRequestFreshness::Stale,
            (None, None) => ContextPullRequestFreshness::Missing,
            (None, Some(_)) => ContextPullRequestFreshness::Unavailable,
        };
        Self {
            key: ContextPullRequestKey {
                repository: text(watch.key.repository, LABEL),
                number: watch.key.number,
            },
            freshness,
            observation: watch
                .observation
                .map(|observation| ContextPullRequestObservation {
                    title: text(observation.title, LABEL),
                    state: observation.state,
                    ended_at: observation.ended_at,
                    last_checked_at: observation.last_checked_at,
                    review: observation.review.map(|review| ContextPullRequestReview {
                        decision: review.decision,
                    }),
                    checks: observation.checks.map(|checks| ContextPullRequestChecks {
                        status: checks.status,
                        head_sha: checks.head_sha,
                        revision: checks.revision,
                    }),
                }),
            problem: watch.problem,
            login: watch.login.map(|login| text(login, LABEL)),
        }
    }
}
/// One entry of the source conversation. Authors here are the source's own
/// identities; they are never the `editing_agent` of a note.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContextSourceEntry {
    Comment {
        id: String,
        author: String,
        body: BoundedText,
        url: String,
        created_at: String,
        edited_at: Option<String>,
    },
    Event {
        id: String,
        event: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        state_category: Option<crate::source::StateCategory>,
        actor: Option<String>,
        subject: Option<String>,
        created_at: String,
    },
}
/// The ticket's latest authored update in the same bounded shape as `ContextActivity`:
/// attribution is a `BoundedText` like the rest of the context's user text.
#[derive(Debug, Serialize)]
pub struct ContextLatestUpdate {
    pub activity_id: String,
    pub supporting_document_id: Option<String>,
    pub brief: crate::UpdateBrief,
    pub reported_at: String,
    pub updated_at: String,
    pub editing_agent: Option<BoundedText>,
}
impl From<crate::LatestUpdate> for ContextLatestUpdate {
    fn from(update: crate::LatestUpdate) -> Self {
        Self {
            activity_id: update.activity_id,
            supporting_document_id: update.supporting_document_id,
            brief: update.brief,
            reported_at: update.reported_at,
            updated_at: update.updated_at,
            editing_agent: update.editing_agent.map(|agent| text(agent, LABEL)),
        }
    }
}
#[derive(Debug, Serialize)]
pub struct TicketContext {
    pub ticket: ContextTicket,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<Option<ContextLink>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<Option<ContextLink>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relationships: Option<ContextRelationships>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activities: Option<ContextPage<ContextActivity>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_update: Option<Option<ContextLatestUpdate>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<ContextPage<ContextEvidence>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pull_requests: Option<ContextPage<ContextPullRequest>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backlinks: Option<ContextPage<crate::Backlink>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub documents: Option<ContextPage<ContextDocument>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_conversation: Option<ContextPage<ContextSourceEntry>>,
}
fn text(value: String, limit: usize) -> BoundedText {
    let mut chars = value.chars();
    let text = chars.by_ref().take(limit).collect();
    BoundedText {
        text,
        truncated: chars.next().is_some(),
    }
}
fn page<T>(mut items: Vec<T>, offset: u32) -> ContextPage<T> {
    let more = items.len() > PAGE;
    items.truncate(PAGE);
    ContextPage {
        items,
        next_offset: if more {
            offset.checked_add(PAGE as u32)
        } else {
            None
        },
    }
}
fn empty_page<T>() -> ContextPage<T> {
    ContextPage {
        items: Vec::new(),
        next_offset: None,
    }
}

fn related(
    conn: &Connection,
    sql: &str,
    id: &str,
    offset: u32,
    has_project_statuses: bool,
) -> Result<ContextPage<ContextRelated>, Error> {
    // Every caller selects from a ticket row named `t` ordered by `t.number`.
    let sql = if has_project_statuses {
        let inner = sql.replacen(
            "t.trashed FROM",
            "t.trashed, t.project_status_id, t.project_id, t.type_id, t.number FROM",
            1,
        );
        format!(
            "WITH page AS MATERIALIZED ({inner}) \
             SELECT t.reference, t.title, t.status, t.trashed, {} \
               FROM page t ORDER BY t.number",
            crate::statuses::ref_sql("t"),
        )
    } else {
        sql.replacen("t.trashed FROM", "t.trashed, NULL FROM", 1)
    };
    let mut stmt = conn.prepare_cached(&sql)?;
    let items = stmt
        .query_map(params![id, PAGE as u32 + 1, offset], |r| {
            let status: Status = r.get::<_, String>(2)?.parse().map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    2,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?;
            Ok(ContextRelated {
                reference: r.get::<_, String>(0)?,
                title: text(r.get(1)?, LABEL),
                status,
                project_status: r.get(4)?,
                trashed: r.get(3)?,
                unresolved: crate::readiness::unresolved(status),
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(page(items, offset))
}
fn related_checked(
    conn: &Connection,
    sql: &str,
    id: &str,
    offset: u32,
    has_project_statuses: bool,
) -> Result<ContextPage<ContextRelated>, Error> {
    let sql = if has_project_statuses {
        let inner = sql.replacen(
            "t.trashed FROM",
            "t.trashed, t.project_status_id, t.project_id, t.type_id, t.number, (t.id IS NULL) AS _missing FROM",
            1,
        );
        format!(
            "WITH page AS MATERIALIZED ({inner}) \
             SELECT t.reference, t.title, t.status, t.trashed, {} \
               FROM page t ORDER BY t._missing DESC, t.number",
            crate::statuses::ref_sql("t"),
        )
    } else {
        sql.replacen("t.trashed FROM", "t.trashed, NULL FROM", 1)
    };
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut rows = stmt.query(params![id, PAGE as u32 + 1, offset])?;
    let mut items = Vec::new();
    while let Some(r) = rows.next()? {
        let Some(reference) = r.get::<_, Option<String>>(0)? else {
            return Err(Error::MissingRelatedTicket);
        };
        let status: Status = r.get::<_, String>(2)?.parse().map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(e))
        })?;
        items.push(ContextRelated {
            reference,
            title: text(r.get(1)?, LABEL),
            status,
            project_status: r.get(4)?,
            trashed: r.get(3)?,
            unresolved: crate::readiness::unresolved(status),
        });
    }
    Ok(page(items, offset))
}

impl Workspace {
    pub fn ticket_context(
        &self,
        reference: &str,
        options: ContextOptions,
    ) -> Result<TicketContext, Error> {
        let (mut context, pull_request_scope) = crate::read_scope::run(&self.connection, |tx| {
            struct InitialTicket {
                ticket: crate::Ticket,
                availability: Option<String>,
                project_status: Option<crate::ProjectStatusRef>,
                has_tags: bool,
                project_link: Option<ContextLink>,
                plan_link: Option<ContextLink>,
            }
            let initial = tx
                .prepare_cached(&format!(
                    "SELECT t.id, t.reference, t.title, t.status, t.body, t.project_id, t.plan_id, t.trashed, \
                            {}, {}, t.number AS local_number, \
                            EXISTS(SELECT 1 FROM ticket_tags WHERE ticket_id = t.id), \
                            pr.id, pr.name, \
                            pl.id, pl.name, pl.archived \
                       FROM tickets t \
                       LEFT JOIN projects pr ON ?2 AND pr.id = t.project_id \
                       LEFT JOIN plans pl ON ?3 AND pl.id = t.plan_id \
                      WHERE t.reference = ?1",
                    crate::readiness::indicator_sql("t"),
                    crate::statuses::ref_sql("t"),
                ))?
                .query_row(params![reference, options.project, options.plan], |row| {
                    let project_link = match (
                        row.get::<_, Option<String>>(12)?,
                        row.get::<_, Option<String>>(13)?,
                    ) {
                        (Some(id), Some(name)) => Some(ContextLink {
                            id,
                            name: text(name, LABEL),
                            archived: None,
                        }),
                        _ => None,
                    };
                    let plan_link = match (
                        row.get::<_, Option<String>>(14)?,
                        row.get::<_, Option<String>>(15)?,
                        row.get::<_, Option<bool>>(16)?,
                    ) {
                        (Some(id), Some(name), Some(archived)) => Some(ContextLink {
                            id,
                            name: text(name, LABEL),
                            archived: Some(archived),
                        }),
                        _ => None,
                    };
                    Ok(InitialTicket {
                        ticket: ticket_from_row(row)?,
                        availability: row.get(8)?,
                        project_status: row.get(9)?,
                        has_tags: row.get(11)?,
                        project_link,
                        plan_link,
                    })
                })
                .optional()?
                .ok_or_else(|| Error::NotFound(reference.to_owned()))?;
            let ticket = initial.ticket;
            let availability = initial.availability;
            let project_status = initial.project_status;
            let id = ticket.id.clone();
            let tags = if initial.has_tags {
                let mut stmt = tx.prepare_cached("SELECT tag_name FROM ticket_tags WHERE ticket_id = ?1 ORDER BY tag_name LIMIT ?2 OFFSET ?3")?;
                let rows = stmt
                    .query_map(params![id, PAGE as u32 + 1, options.offset], |r| {
                        Ok(text(r.get(0)?, LABEL))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                page(rows, options.offset)
            } else {
                empty_page()
            };
            let project = if options.project {
                Some(match ticket.project_id {
                    Some(pid) => Some(initial.project_link.ok_or(Error::ProjectNotFound(pid))?),
                    None => None,
                })
            } else {
                None
            };
            let plan = if options.plan {
                Some(match ticket.plan_id {
                    Some(plid) => Some(initial.plan_link.ok_or(Error::PlanNotFound(plid))?),
                    None => None,
                })
            } else {
                None
            };
            let relationships = if options.relationships {
                struct RelationshipProbe {
                    missing: bool,
                    children_total: u64,
                    children_done: u64,
                    has_project_statuses: bool,
                    has_parent: bool,
                    has_related: bool,
                    has_discovered_while: bool,
                    has_discoveries: bool,
                    has_duplicate_of: bool,
                    has_duplicates: bool,
                    has_external_duplicate_target: bool,
                    has_prerequisites: bool,
                    has_blocking: bool,
                }
                let check_missing_inline = options.offset == 0;
                let probe_sql = if check_missing_inline {
                    "SELECT (cp.raw_total <> cp.total),
                         cp.total,
                         cp.done,
                         EXISTS(SELECT 1 FROM project_statuses),
                         EXISTS(SELECT 1 FROM ticket_parents WHERE child_id = ?1),
                         EXISTS(
                             SELECT 1 FROM contextual_relationships WHERE kind = 'related' AND source_id = ?1
                             UNION ALL
                             SELECT 1 FROM contextual_relationships WHERE kind = 'related' AND target_id = ?1 AND source_id <> ?1
                         ),
                         EXISTS(SELECT 1 FROM contextual_relationships WHERE kind = 'discovered' AND target_id = ?1),
                         EXISTS(SELECT 1 FROM contextual_relationships WHERE kind = 'discovered' AND source_id = ?1),
                         EXISTS(SELECT 1 FROM duplicate_tickets WHERE source_id = ?1),
                         EXISTS(SELECT 1 FROM duplicate_tickets WHERE canonical_id = ?1),
                         EXISTS(SELECT 1 FROM external_duplicate_targets WHERE ticket_id = ?1),
                         EXISTS(SELECT 1 FROM dependencies WHERE dependent_id = ?1),
                         EXISTS(SELECT 1 FROM dependencies WHERE blocker_id = ?1)
                         FROM (
                             SELECT COUNT(*) AS raw_total, COUNT(t.id) AS total, COALESCE(SUM(t.status = 'Done'), 0) AS done
                               FROM ticket_parents p LEFT JOIN tickets t ON t.id = p.child_id
                              WHERE p.parent_id = ?1
                         ) cp"
                } else {
                    "SELECT EXISTS(
                             SELECT 1 FROM ticket_parents p LEFT JOIN tickets t ON t.id = p.parent_id WHERE p.child_id = ?1 AND t.id IS NULL
                             UNION ALL
                             SELECT 1 FROM ticket_parents p LEFT JOIN tickets t ON t.id = p.child_id WHERE p.parent_id = ?1 AND t.id IS NULL
                             UNION ALL
                             SELECT 1 FROM dependencies d LEFT JOIN tickets t ON t.id = d.dependent_id WHERE d.blocker_id = ?1 AND t.id IS NULL
                             UNION ALL
                             SELECT 1 FROM dependencies d LEFT JOIN tickets t ON t.id = d.blocker_id WHERE d.dependent_id = ?1 AND t.id IS NULL
                         ),
                         cp.total,
                         cp.done,
                         EXISTS(SELECT 1 FROM project_statuses),
                         EXISTS(SELECT 1 FROM ticket_parents WHERE child_id = ?1),
                         EXISTS(
                             SELECT 1 FROM contextual_relationships WHERE kind = 'related' AND source_id = ?1
                             UNION ALL
                             SELECT 1 FROM contextual_relationships WHERE kind = 'related' AND target_id = ?1 AND source_id <> ?1
                         ),
                         EXISTS(SELECT 1 FROM contextual_relationships WHERE kind = 'discovered' AND target_id = ?1),
                         EXISTS(SELECT 1 FROM contextual_relationships WHERE kind = 'discovered' AND source_id = ?1),
                         EXISTS(SELECT 1 FROM duplicate_tickets WHERE source_id = ?1),
                         EXISTS(SELECT 1 FROM duplicate_tickets WHERE canonical_id = ?1),
                         EXISTS(SELECT 1 FROM external_duplicate_targets WHERE ticket_id = ?1),
                         EXISTS(SELECT 1 FROM dependencies WHERE dependent_id = ?1),
                         EXISTS(SELECT 1 FROM dependencies WHERE blocker_id = ?1)
                         FROM (
                             SELECT COUNT(*) AS total, COALESCE(SUM(t.status = 'Done'), 0) AS done
                               FROM ticket_parents p JOIN tickets t ON t.id = p.child_id
                              WHERE p.parent_id = ?1
                         ) cp"
                };
                let probe = tx.prepare_cached(probe_sql)?.query_row([&id], |r| {
                    Ok(RelationshipProbe {
                        missing: r.get(0)?,
                        children_total: r.get(1)?,
                        children_done: r.get(2)?,
                        has_project_statuses: r.get(3)?,
                        has_parent: r.get(4)?,
                        has_related: r.get(5)?,
                        has_discovered_while: r.get(6)?,
                        has_discoveries: r.get(7)?,
                        has_duplicate_of: r.get(8)?,
                        has_duplicates: r.get(9)?,
                        has_external_duplicate_target: r.get(10)?,
                        has_prerequisites: r.get(11)?,
                        has_blocking: r.get(12)?,
                    })
                })?;
                if probe.missing {
                    return Err(Error::MissingRelatedTicket);
                }
                let ps = probe.has_project_statuses;
                let parent = if probe.has_parent {
                    if check_missing_inline {
                        related_checked(tx, "SELECT t.reference,t.title,t.status,t.trashed FROM ticket_parents p LEFT JOIN tickets t ON t.id=p.parent_id WHERE p.child_id=?1 ORDER BY (t.id IS NULL) DESC, t.number LIMIT ?2 OFFSET ?3", &id, 0, ps)?.items.into_iter().next()
                    } else {
                        related(tx, "SELECT t.reference,t.title,t.status,t.trashed FROM ticket_parents p JOIN tickets t ON t.id=p.parent_id WHERE p.child_id=?1 ORDER BY t.number LIMIT ?2 OFFSET ?3", &id, 0, ps)?.items.into_iter().next()
                    }
                } else {
                    None
                };
                let children_progress = ContextProgress {
                    total: probe.children_total,
                    done: probe.children_done,
                };
                let children = if children_progress.total == 0 {
                    empty_page()
                } else {
                    related(
                        tx,
                        "SELECT t.reference,t.title,t.status,t.trashed FROM ticket_parents p JOIN tickets t ON t.id=p.child_id WHERE p.parent_id=?1 ORDER BY t.number LIMIT ?2 OFFSET ?3",
                        &id,
                        options.offset,
                        ps,
                    )?
                };
                Some(ContextRelationships {
                    parent,
                    related: if probe.has_related {
                        related(
                            tx,
                            "SELECT t.reference,t.title,t.status,t.trashed FROM (SELECT r.target_id AS other_id FROM contextual_relationships r WHERE r.kind='related' AND r.source_id=?1 UNION ALL SELECT r.source_id AS other_id FROM contextual_relationships r WHERE r.kind='related' AND r.target_id=?1 AND r.source_id<>?1) r JOIN tickets t ON t.id=r.other_id ORDER BY t.number LIMIT ?2 OFFSET ?3",
                            &id,
                            options.offset,
                            ps,
                        )?
                    } else {
                        empty_page()
                    },
                    discovered_while: if probe.has_discovered_while {
                        related(
                            tx,
                            "SELECT t.reference,t.title,t.status,t.trashed FROM contextual_relationships r JOIN tickets t ON t.id=r.source_id WHERE r.kind='discovered' AND r.target_id=?1 ORDER BY t.number LIMIT ?2 OFFSET ?3",
                            &id,
                            options.offset,
                            ps,
                        )?
                    } else {
                        empty_page()
                    },
                    discoveries: if probe.has_discoveries {
                        related(
                            tx,
                            "SELECT t.reference,t.title,t.status,t.trashed FROM contextual_relationships r JOIN tickets t ON t.id=r.target_id WHERE r.kind='discovered' AND r.source_id=?1 ORDER BY t.number LIMIT ?2 OFFSET ?3",
                            &id,
                            options.offset,
                            ps,
                        )?
                    } else {
                        empty_page()
                    },
                    duplicate_of: if probe.has_duplicate_of {
                        related(tx, "SELECT t.reference,t.title,t.status,t.trashed FROM duplicate_tickets d JOIN tickets t ON t.id=d.canonical_id WHERE d.source_id=?1 ORDER BY t.number LIMIT ?2 OFFSET ?3", &id, 0, ps)?.items.into_iter().next()
                    } else {
                        None
                    },
                    external_duplicate_of: if probe.has_external_duplicate_target {
                        crate::source::duplicate_target(tx, &id)?
                    } else {
                        None
                    },
                    duplicates: if probe.has_duplicates {
                        related(
                            tx,
                            "SELECT t.reference,t.title,t.status,t.trashed FROM duplicate_tickets d JOIN tickets t ON t.id=d.source_id WHERE d.canonical_id=?1 ORDER BY t.number LIMIT ?2 OFFSET ?3",
                            &id,
                            options.offset,
                            ps,
                        )?
                    } else {
                        empty_page()
                    },
                    children_progress,
                    children,
                    prerequisites: if probe.has_prerequisites {
                        if check_missing_inline {
                            related_checked(
                                tx,
                                "SELECT t.reference,t.title,t.status,t.trashed FROM dependencies d LEFT JOIN tickets t ON t.id=d.blocker_id WHERE d.dependent_id=?1 ORDER BY (t.id IS NULL) DESC, t.number LIMIT ?2 OFFSET ?3",
                                &id,
                                0,
                                ps,
                            )?
                        } else {
                            related(
                                tx,
                                "SELECT t.reference,t.title,t.status,t.trashed FROM dependencies d JOIN tickets t ON t.id=d.blocker_id WHERE d.dependent_id=?1 ORDER BY t.number LIMIT ?2 OFFSET ?3",
                                &id,
                                options.offset,
                                ps,
                            )?
                        }
                    } else {
                        empty_page()
                    },
                    blocking: if probe.has_blocking {
                        if check_missing_inline {
                            related_checked(
                                tx,
                                "SELECT t.reference,t.title,t.status,t.trashed FROM dependencies d LEFT JOIN tickets t ON t.id=d.dependent_id WHERE d.blocker_id=?1 ORDER BY (t.id IS NULL) DESC, t.number LIMIT ?2 OFFSET ?3",
                                &id,
                                0,
                                ps,
                            )?
                        } else {
                            related(
                                tx,
                                "SELECT t.reference,t.title,t.status,t.trashed FROM dependencies d JOIN tickets t ON t.id=d.dependent_id WHERE d.blocker_id=?1 ORDER BY t.number LIMIT ?2 OFFSET ?3",
                                &id,
                                options.offset,
                                ps,
                            )?
                        }
                    } else {
                        empty_page()
                    },
                })
            } else {
                None
            };
            let activities = if options.activities {
                let mut stmt = tx.prepare_cached("SELECT id,brief,reported_at,updated_at,editing_agent,supporting_document_id FROM activities WHERE ticket_id=?1 ORDER BY number DESC LIMIT ?2 OFFSET ?3")?;
                let rows = stmt
                    .query_map(params![id, PAGE as u32 + 1, options.offset], |r| {
                        let supporting_document_id: Option<String> = r.get(5)?;
                        let activity_id: String = r.get(0)?;
                        let brief = text(r.get(1)?, TEXT);
                        Ok(ContextActivity {
                            fetch_brief: brief.truncated.then(|| {
                                format!("ticketd activity show {reference} {activity_id}")
                            }),
                            id: activity_id,
                            fetch_details: supporting_document_id
                                .as_ref()
                                .map(|id| format!("ticketd document read {id}")),
                            supporting_document_id,
                            brief,
                            reported_at: r.get(2)?,
                            updated_at: r.get(3)?,
                            editing_agent: r.get::<_, Option<String>>(4)?.map(|v| text(v, LABEL)),
                        })
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                Some(page(rows, options.offset))
            } else {
                None
            };
            let evidence = if options.evidence {
                let mut stmt = tx.prepare_cached("SELECT id,kind,name,value,created_at,updated_at,editing_agent FROM evidence WHERE ticket_id=?1 ORDER BY number LIMIT ?2 OFFSET ?3")?;
                let rows = stmt
                    .query_map(params![id, PAGE as u32 + 1, options.offset], |r| {
                        Ok(ContextEvidence {
                            id: r.get(0)?,
                            kind: r.get(1)?,
                            name: text(r.get(2)?, LABEL),
                            value: text(r.get(3)?, TEXT),
                            created_at: r.get(4)?,
                            updated_at: r.get(5)?,
                            editing_agent: r.get::<_, Option<String>>(6)?.map(|v| text(v, LABEL)),
                        })
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                Some(page(rows, options.offset))
            } else {
                None
            };
            let pull_request_scope = options
                .pull_requests
                .then(|| self.ticket_pull_request_scope(&id, options.offset as usize, PAGE + 1))
                .transpose()?;
            let backlinks = if options.backlinks {
                Some(page(
                    crate::backlinks::query(tx, reference, PAGE as u32 + 1, options.offset)?,
                    options.offset,
                ))
            } else {
                None
            };
            let documents = if options.documents {
                // One row per Document, by the strongest source: attached, then
                // mentioned in the description, then mentioned in an update.
                // Filter non-Document mentions, deduplicate, and paginate before joining
                // `documents` and evaluating `HEADING`.
                let mut stmt = tx.prepare_cached(&format!(
                    "WITH raw AS (
                        SELECT document_id AS did, 'explicit' AS source, NULL AS activity_id, 0 AS rank, rowid AS position
                          FROM ticket_documents WHERE ticket_id = ?1
                        UNION ALL
                        SELECT target_id, 'description', NULL, 1, rowid
                          FROM context_mentions WHERE source_id = ?1
                           AND EXISTS (SELECT 1 FROM documents d_doc WHERE d_doc.id = target_id)
                        UNION ALL
                        SELECT m.target_id, 'update', m.activity_id, 2, m.rowid
                          FROM activity_mentions m JOIN activities a ON a.id = m.activity_id
                         WHERE a.ticket_id = ?1
                           AND EXISTS (SELECT 1 FROM documents d_doc WHERE d_doc.id = m.target_id)
                     ),
                     deduped AS (
                        SELECT did, source, activity_id, rank, position,
                               ROW_NUMBER() OVER (PARTITION BY did ORDER BY rank, position) AS rn
                          FROM raw
                     ),
                     page AS (
                        SELECT did, source, activity_id, rank, position
                          FROM deduped
                         WHERE rn = 1
                         ORDER BY rank, position
                         LIMIT ?2 OFFSET ?3
                     )
                     SELECT d.id, {}, d.trashed, page.source, page.activity_id
                       FROM page
                       JOIN documents d ON d.id = page.did
                      ORDER BY page.rank, page.position",
                    crate::documents::HEADING
                ))?;
                let rows = stmt
                    .query_map(params![id, PAGE as u32 + 1, options.offset], |r| {
                        let document_id: String = r.get(0)?;
                        Ok(ContextDocument {
                            fetch: format!("ticketd document read {document_id}"),
                            id: document_id,
                            heading: text(r.get(1)?, LABEL),
                            trashed: r.get(2)?,
                            source: r.get(3)?,
                            activity_id: r.get(4)?,
                        })
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                Some(page(rows, options.offset))
            } else {
                None
            };
            let source_conversation = if options.conversation {
                let entries = crate::source::conversation_entries(tx, &id)?
                    .into_iter()
                    .skip(options.offset as usize)
                    .take(PAGE + 1)
                    .map(|entry| match entry {
                        crate::source::ConversationEntry::Comment {
                            id,
                            author,
                            body,
                            url,
                            created_at,
                            edited_at,
                        } => ContextSourceEntry::Comment {
                            id,
                            author: text(author, LABEL).text,
                            body: text(body, TEXT),
                            url,
                            created_at,
                            edited_at,
                        },
                        crate::source::ConversationEntry::Event {
                            id,
                            event,
                            state_category,
                            actor,
                            subject,
                            created_at,
                        } => ContextSourceEntry::Event {
                            id,
                            event,
                            state_category,
                            actor,
                            subject,
                            created_at,
                        },
                    })
                    .collect();
                Some(page(entries, options.offset))
            } else {
                None
            };
            let latest_update = if options.latest_update {
                Some(crate::activities::latest(tx, &id)?.map(Into::into))
            } else {
                None
            };
            let context = TicketContext {
                ticket: ContextTicket {
                    id: ticket.id,
                    reference: ticket.reference,
                    title: text(ticket.title, LABEL),
                    body: text(ticket.body, TEXT),
                    status: ticket.status,
                    project_status,
                    trashed: ticket.trashed,
                    availability,
                    tags,
                },
                project,
                plan,
                relationships,
                activities,
                latest_update,
                evidence,
                pull_requests: None,
                backlinks,
                documents,
                source_conversation,
            };
            Ok((context, pull_request_scope))
        })?;
        // Resolving the local credential may invoke gh. Release the Workspace's
        // snapshot before doing so. The cache read rechecks the login and its
        // credential before returning GitHub observations.
        if let Some(mut scope) = pull_request_scope {
            let next_offset = (scope.keys.len() > PAGE).then(|| options.offset + PAGE as u32);
            scope.keys.truncate(PAGE);
            let watches =
                self.cached_pull_requests(scope, &GithubSource::for_pull_requests(), &Utc::now)?;
            let now = Utc::now();
            let items = watches
                .into_iter()
                .map(|watch| ContextPullRequest::from_watch(watch, now))
                .collect();
            context.pull_requests = Some(ContextPage { items, next_offset });
        }
        Ok(context)
    }
}
