//! A Plan's own story: authored Plan updates, automatic Plan events, Implementation
//! evidence and direct files. They live in Plan tables, apart from the ticket tables, so a
//! Plan never shows or counts a member ticket's records and a ticket never shows a Plan's.
//! The rules (blank briefs, evidence validation, Details Documents) are shared with tickets.
//! These writes never check whether the Plan is archived: an archived Plan stays writable.

use crate::format::{
    ChangeToken::{Moves, Unchanged},
    Storage, Table,
};

pub(crate) const STORAGE: Storage = Storage::baseline(&[
    Table::exported("plan_attachments", "plan_id, attachment_id", Moves).legacy_export_order(26),
    Table::exported(
        "plan_events",
        "number, id, plan_id, kind, from_value, to_value, evidence_kind, occurred_at, editing_agent",
        Moves,
    ).legacy_export_order(25),
    Table::exported(
        "plan_evidence",
        "number, id, plan_id, kind, name, value, created_at, updated_at, editing_agent, versions",
        Moves,
    ).legacy_export_order(24),
    Table::exported("plan_update_reads", "plan_id, seen_through", Unchanged).legacy_export_order(27),
    Table::exported(
        "plan_updates",
        "number, id, plan_id, brief, reported_at, updated_at, editing_agent, supporting_document_id",
        Moves,
    ).legacy_export_order(23),
]);

use crate::{
    ActivityPatch, Attachment, ChatLinkKind, Error, Evidence, EvidenceInput, EvidenceKind,
    EvidenceViewPage, GithubPullRequest, LatestUpdate, Plan, UpdateBrief, Workspace,
    activities::{self, RecordOwner},
    attachments::{ATTACHMENT_COLUMNS, attachment_row},
    chats::auto_link::{AutoWriteOp, record_write},
    evidence, plans,
    pull_requests::group_linked_evidence,
    read_scope, write_scope,
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A Plan update a person or agent wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanUpdate {
    pub id: String,
    pub plan_id: String,
    pub brief: String,
    pub reported_at: String,
    pub updated_at: String,
    pub editing_agent: Option<String>,
    pub supporting_document_id: Option<String>,
    pub details: Option<UpdateDetails>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The supporting Document as the chip shows it. `attached`: an existing Document was
/// linked, not created by this update.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateDetails {
    pub heading: String,
    pub trashed: bool,
    pub attached: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A change to the Plan itself that the Plan's Activity records on its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanEvent {
    pub id: String,
    pub plan_id: String,
    pub occurred_at: String,
    pub editing_agent: Option<String>,
    #[serde(flatten)]
    pub change: PlanEventChange,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PlanEventChange {
    PlanRenamed {
        from: String,
        to: String,
    },
    PlanPurposeChanged,
    PlanReviewChosen {
        once: bool,
    },
    PlanResultAccepted,
    PlanChangeAsked {
        reference: String,
    },
    PlanSpecChanged {
        from: Option<String>,
        to: Option<String>,
        /// Read live, so a renamed Document shows its current heading.
        to_heading: Option<String>,
    },
    PlanArchivedOrReactivated {
        archived: bool,
    },
    PlanEvidenceChanged {
        evidence_kind: EvidenceKind,
        name: String,
        added: bool,
    },
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PlanFeedEntry {
    Authored { update: PlanUpdate },
    Automatic { event: PlanEvent },
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Everything the Plan Record column needs except the feed, read in one snapshot.
#[derive(Debug, Serialize)]
pub struct PlanRecord {
    pub plan_id: String,
    pub latest_update: Option<LatestUpdate>,
    pub update_count: u32,
    pub event_count: u32,
    pub seen_through: Option<String>,
    pub unread: bool,
    pub evidence: EvidenceViewPage,
    pub files: Vec<Attachment>,
}

/// Format version 128: the Plan tables, the Details Document origin column, change
/// tracking and sync capture. Nothing is backfilled, so the upgrade changes no existing row.
pub(crate) fn migrate(tx: &Transaction<'_>) -> Result<(), Error> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS plan_updates (
           number INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT NOT NULL UNIQUE,
           plan_id TEXT NOT NULL REFERENCES plans(id), brief TEXT NOT NULL,
           reported_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
           updated_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
           editing_agent TEXT, supporting_document_id TEXT REFERENCES documents(id));
         CREATE INDEX IF NOT EXISTS plan_updates_feed ON plan_updates(plan_id, reported_at DESC, number DESC);
         CREATE INDEX IF NOT EXISTS plan_updates_support_document ON plan_updates(supporting_document_id)
           WHERE supporting_document_id IS NOT NULL;
         CREATE TABLE IF NOT EXISTS plan_evidence (
           number INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT NOT NULL UNIQUE,
           plan_id TEXT NOT NULL REFERENCES plans(id),
           kind TEXT NOT NULL CHECK(kind IN ('pull_request','commit','branch','worktree','verification')),
           name TEXT NOT NULL, value TEXT NOT NULL,
           created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
           updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')), editing_agent TEXT);
         CREATE INDEX IF NOT EXISTS plan_evidence_by_plan ON plan_evidence(plan_id, created_at DESC, number DESC);
         CREATE TABLE IF NOT EXISTS plan_events (
           number INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT NOT NULL UNIQUE,
           plan_id TEXT NOT NULL REFERENCES plans(id),
           kind TEXT NOT NULL CHECK(kind IN ('plan_renamed','plan_purpose_changed','plan_spec_changed','plan_archived_or_reactivated','plan_evidence_changed')),
           from_value TEXT, to_value TEXT,
           evidence_kind TEXT CHECK(evidence_kind IS NULL OR evidence_kind IN ('pull_request','commit','branch','worktree','verification')),
           occurred_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')), editing_agent TEXT);
         CREATE INDEX IF NOT EXISTS plan_events_feed ON plan_events(plan_id, occurred_at DESC, number DESC);
         CREATE TABLE IF NOT EXISTS plan_attachments (
           plan_id TEXT NOT NULL REFERENCES plans(id), attachment_id TEXT NOT NULL REFERENCES attachments(id),
           PRIMARY KEY(plan_id, attachment_id));
         CREATE INDEX IF NOT EXISTS plan_attachments_by_attachment ON plan_attachments(attachment_id, plan_id);
         CREATE TABLE IF NOT EXISTS plan_update_reads (plan_id TEXT PRIMARY KEY REFERENCES plans(id), seen_through TEXT NOT NULL);
         CREATE TRIGGER IF NOT EXISTS embedded_plan_update_delete AFTER DELETE ON plan_updates
           BEGIN DELETE FROM embedded_attachments WHERE source_id = OLD.id; END;",
    )?;
    crate::format::add_column_if_missing(
        tx,
        "documents",
        "originating_plan_update_id",
        "TEXT REFERENCES plan_updates(id) ON DELETE SET NULL",
    )?;
    for table in [
        "plan_updates",
        "plan_evidence",
        "plan_events",
        "plan_attachments",
    ] {
        crate::change_token::track(tx, table)?;
    }
    crate::sync::migrate_capture(tx)
}

const UPDATE_COLUMNS: &str =
    "id, plan_id, brief, reported_at, updated_at, editing_agent, supporting_document_id";

fn update_row(conn: &Connection, row: &rusqlite::Row<'_>) -> Result<PlanUpdate, Error> {
    let mut update = PlanUpdate {
        id: row.get(0)?,
        plan_id: row.get(1)?,
        brief: row.get(2)?,
        reported_at: row.get(3)?,
        updated_at: row.get(4)?,
        editing_agent: row.get(5)?,
        supporting_document_id: row.get(6)?,
        details: None,
    };
    if let Some(document) = &update.supporting_document_id {
        update.details = conn
            .prepare_cached(&format!(
                "SELECT {}, d.trashed, d.originating_plan_update_id IS NOT ?2 FROM documents d WHERE d.id = ?1",
                crate::documents::HEADING
            ))?
            .query_row(params![document, update.id], |r| {
                Ok(UpdateDetails {
                    heading: r.get(0)?,
                    trashed: r.get(1)?,
                    attached: r.get(2)?,
                })
            })
            .optional()?;
    }
    Ok(update)
}

fn get_update(conn: &Connection, plan_id: &str, id: &str) -> Result<PlanUpdate, Error> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {UPDATE_COLUMNS} FROM plan_updates WHERE plan_id = ?1 AND id = ?2"
    ))?;
    let mut rows = statement.query(params![plan_id, id])?;
    match rows.next()? {
        Some(row) => update_row(conn, row),
        None => Err(Error::ActivityNotFound(id.to_owned())),
    }
}

pub(crate) const EVIDENCE_COLUMNS: &str =
    "id, kind, name, value, created_at, updated_at, editing_agent, NULL, versions";

fn edit_evidence(
    conn: &Connection,
    plan_id: &str,
    old: Evidence,
    input: &EvidenceInput,
) -> Result<Evidence, Error> {
    let id = old.id.clone();
    if evidence::Owner::Plan(plan_id).update(conn, old, input)? {
        record_write(
            conn,
            ChatLinkKind::Plan,
            plan_id,
            None,
            AutoWriteOp::Evidence,
            false,
            None,
        )?;
    }
    get_evidence(conn, plan_id, &id)
}

fn get_evidence(conn: &Connection, plan_id: &str, id: &str) -> Result<Evidence, Error> {
    conn.prepare_cached(&format!(
        "SELECT {EVIDENCE_COLUMNS} FROM plan_evidence WHERE plan_id = ?1 AND id = ?2"
    ))?
    .query_row(params![plan_id, id], evidence::row)
    .optional()?
    .ok_or_else(|| Error::EvidenceNotFound(id.to_owned()))
}

/// Records one automatic Plan event, in the transaction of the write that caused it.
pub(crate) fn record_event(
    tx: &Connection,
    plan_id: &str,
    change: PlanEventChange,
    agent: Option<&str>,
) -> Result<(), Error> {
    let (kind, from, to, evidence_kind) = match change {
        PlanEventChange::PlanRenamed { from, to } => ("plan_renamed", Some(from), Some(to), None),
        PlanEventChange::PlanPurposeChanged => ("plan_purpose_changed", None, None, None),
        // Read from the review's facts, so an older ticketd still reads the Plan.
        PlanEventChange::PlanReviewChosen { .. }
        | PlanEventChange::PlanResultAccepted
        | PlanEventChange::PlanChangeAsked { .. } => {
            return Ok(());
        }
        PlanEventChange::PlanSpecChanged { from, to, .. } => ("plan_spec_changed", from, to, None),
        PlanEventChange::PlanArchivedOrReactivated { archived } => {
            let (from, to) = if archived {
                ("active", "archived")
            } else {
                ("archived", "active")
            };
            (
                "plan_archived_or_reactivated",
                Some(from.to_owned()),
                Some(to.to_owned()),
                None,
            )
        }
        PlanEventChange::PlanEvidenceChanged {
            evidence_kind,
            name,
            added,
        } => (
            "plan_evidence_changed",
            (!added).then(|| name.clone()),
            added.then_some(name),
            Some(evidence::kind_string(evidence_kind)),
        ),
    };
    tx.execute(
        "INSERT INTO plan_events (id, plan_id, kind, from_value, to_value, evidence_kind, editing_agent)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            Uuid::new_v4().to_string(),
            plan_id,
            kind,
            from,
            to,
            evidence_kind,
            crate::history::clean_agent(agent),
        ],
    )?;
    Ok(())
}

fn event_from(row: &rusqlite::Row<'_>) -> Result<PlanEvent, Error> {
    // Columns: 1=id, 2=plan_id, 3=at, 4=editing_agent, 8=kind, 9=from, 10=to, 11=evidence_kind, 12=doc_heading.
    let kind: String = row.get(8)?;
    let from: Option<String> = row.get(9)?;
    let to: Option<String> = row.get(10)?;
    let evidence_kind: Option<String> = row.get(11)?;
    let change = match kind.as_str() {
        "plan_renamed" => PlanEventChange::PlanRenamed {
            from: from.unwrap_or_default(),
            to: to.unwrap_or_default(),
        },
        "plan_purpose_changed" => PlanEventChange::PlanPurposeChanged,
        "review_choice" => PlanEventChange::PlanReviewChosen {
            once: to.as_deref() == Some("1"),
        },
        "review_accepted" => PlanEventChange::PlanResultAccepted,
        "review_asked" => PlanEventChange::PlanChangeAsked {
            reference: to.unwrap_or_default(),
        },
        "plan_spec_changed" => PlanEventChange::PlanSpecChanged {
            from,
            to,
            to_heading: row.get(12)?,
        },
        "plan_archived_or_reactivated" => PlanEventChange::PlanArchivedOrReactivated {
            archived: to.as_deref() == Some("archived"),
        },
        "plan_evidence_changed" => PlanEventChange::PlanEvidenceChanged {
            evidence_kind: match evidence_kind.as_deref() {
                Some("pull_request") => EvidenceKind::PullRequest,
                Some("commit") => EvidenceKind::Commit,
                Some("branch") => EvidenceKind::Branch,
                Some("worktree") => EvidenceKind::Worktree,
                _ => EvidenceKind::Verification,
            },
            added: to.is_some(),
            name: to.or(from).unwrap_or_default(),
        },
        _ => return Err(rusqlite::Error::InvalidQuery.into()),
    };
    Ok(PlanEvent {
        id: row.get(1)?,
        plan_id: row.get(2)?,
        occurred_at: row.get(3)?,
        editing_agent: row.get(4)?,
        change,
    })
}

fn latest(conn: &Connection, plan_id: &str) -> Result<Option<LatestUpdate>, Error> {
    Ok(conn
        .prepare_cached(
            "SELECT id, brief, reported_at, updated_at, editing_agent, supporting_document_id
             FROM plan_updates WHERE plan_id = ?1 ORDER BY reported_at DESC, number DESC LIMIT 1",
        )?
        .query_row([plan_id], |row| {
            Ok(LatestUpdate {
                activity_id: row.get(0)?,
                brief: UpdateBrief::of(&row.get::<_, String>(1)?),
                reported_at: row.get(2)?,
                updated_at: row.get(3)?,
                editing_agent: row.get(4)?,
                supporting_document_id: row.get(5)?,
                origin: None,
            })
        })
        .optional()?)
}

fn view_page(
    conn: &Connection,
    plan_id: &str,
    limit: u32,
    offset: u32,
) -> Result<EvidenceViewPage, Error> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {EVIDENCE_COLUMNS} FROM plan_evidence WHERE plan_id = ?1
         ORDER BY created_at DESC, number DESC"
    ))?;
    let until = offset.saturating_add(limit.clamp(1, 100));
    let mut linked = Vec::new();
    let mut items = Vec::new();
    let mut ordinary_total: u32 = 0;
    let mut proof_top2 = evidence::ProofTop2::default();
    let mut rows = statement.query([plan_id])?;
    while let Some(next) = rows.next()? {
        let kind_str = next
            .get_ref(1)?
            .as_str()
            .map_err(|_| rusqlite::Error::InvalidQuery)?;
        let kind = evidence::parse_kind(kind_str).ok_or(rusqlite::Error::InvalidQuery)?;
        let pr_key = if kind == EvidenceKind::PullRequest {
            let value_str = next
                .get_ref(3)?
                .as_str()
                .map_err(|_| rusqlite::Error::InvalidQuery)?;
            GithubPullRequest::from_url(value_str)
        } else {
            None
        };
        let accepted_rank = (offset == 0)
            .then(|| evidence::proof_rank(kind))
            .flatten()
            .filter(|&rank| proof_top2.would_accept(rank));
        if let Some(key) = pr_key {
            let item = evidence::row(next)?;
            if let Some(rank) = accepted_rank {
                proof_top2.push(rank, item.clone());
            }
            linked.push((key, item));
        } else {
            let want_item = (offset..until).contains(&ordinary_total);
            match (want_item, accepted_rank) {
                (true, Some(rank)) => {
                    let item = evidence::row(next)?;
                    proof_top2.push(rank, item.clone());
                    items.push(item);
                }
                (true, None) => items.push(evidence::row(next)?),
                (false, Some(rank)) => proof_top2.push(rank, evidence::row(next)?),
                (false, None) => {}
            }
            ordinary_total += 1;
        }
    }
    let pull_requests = group_linked_evidence(linked);
    let linked_total: usize = pull_requests.iter().map(|group| group.evidence.len()).sum();
    Ok(EvidenceViewPage {
        items,
        total: ordinary_total + linked_total as u32,
        ordinary_total,
        proof: proof_top2.into_vec(),
        pull_requests,
    })
}

fn files(conn: &Connection, plan_id: &str) -> Result<Vec<Attachment>, Error> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {ATTACHMENT_COLUMNS} FROM attachments a
         JOIN plan_attachments p ON p.attachment_id = a.id
         WHERE p.plan_id = ?1 AND NOT EXISTS (SELECT 1 FROM active_attachment_merges m
           JOIN plan_attachments other ON other.attachment_id=m.target_id AND other.plan_id=p.plan_id
           WHERE m.source_id=a.id) ORDER BY a.rowid"
    ))?;
    Ok(statement
        .query_map([plan_id], attachment_row)?
        .collect::<Result<Vec<_>, _>>()?)
}

fn seen_through(conn: &Connection, plan_id: &str) -> Result<Option<String>, Error> {
    Ok(conn
        .prepare_cached("SELECT seen_through FROM plan_update_reads WHERE plan_id = ?1")?
        .query_row([plan_id], |row| row.get(0))
        .optional()?)
}

fn advance_read_marker(conn: &Connection, plan_id: &str, through: &str) -> Result<(), Error> {
    conn.prepare_cached(
        "INSERT INTO plan_update_reads (plan_id, seen_through) VALUES (?1, ?2)
         ON CONFLICT(plan_id) DO UPDATE SET seen_through = max(seen_through, excluded.seen_through)",
    )?
    .execute(params![plan_id, through])?;
    Ok(())
}

fn count(conn: &Connection, table: &str, plan_id: &str) -> Result<u32, Error> {
    Ok(conn
        .prepare_cached(&format!("SELECT COUNT(*) FROM {table} WHERE plan_id = ?1"))?
        .query_row([plan_id], |row| row.get(0))?)
}

/// The newest Plan evidence, for `plan context`.
pub(crate) fn context_evidence(conn: &Connection, plan_id: &str) -> Result<Vec<Evidence>, Error> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {EVIDENCE_COLUMNS} FROM plan_evidence WHERE plan_id = ?1
         ORDER BY created_at DESC, number DESC LIMIT 21"
    ))?;
    Ok(statement
        .query_map([plan_id], evidence::row)?
        .collect::<Result<_, _>>()?)
}

/// Direct Plan files, for `plan context`: at most 21, so the caller can tell more exist.
pub(crate) fn context_files(conn: &Connection, plan_id: &str) -> Result<Vec<Attachment>, Error> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {ATTACHMENT_COLUMNS} FROM attachments a
         JOIN plan_attachments p ON p.attachment_id = a.id
         WHERE p.plan_id = ?1 ORDER BY a.rowid LIMIT 21"
    ))?;
    Ok(statement
        .query_map([plan_id], attachment_row)?
        .collect::<Result<Vec<_>, _>>()?)
}

pub(crate) fn context_latest(
    conn: &Connection,
    plan_id: &str,
) -> Result<(Option<LatestUpdate>, u32), Error> {
    Ok((
        latest(conn, plan_id)?,
        count(conn, "plan_updates", plan_id)?,
    ))
}

impl Workspace {
    /// The Plan Record column's data, read in one snapshot.
    pub fn plan_record(&self, plan_id: &str) -> Result<PlanRecord, Error> {
        self.recover_uploads()?;
        read_scope::run(&self.connection, |tx| {
            plans::get(tx, plan_id)?;
            let latest_update = latest(tx, plan_id)?;
            let seen_through = seen_through(tx, plan_id)?;
            let unread = latest_update.as_ref().is_some_and(|latest| {
                seen_through
                    .as_deref()
                    .is_none_or(|seen| latest.reported_at.as_str() > seen)
            });
            Ok(PlanRecord {
                plan_id: plan_id.to_owned(),
                update_count: count(tx, "plan_updates", plan_id)?,
                event_count: count(tx, "plan_events", plan_id)?
                    + crate::plan_reviews::activity_count(tx, plan_id)?,
                latest_update,
                seen_through,
                unread,
                evidence: view_page(tx, plan_id, 100, 0)?,
                files: files(tx, plan_id)?,
            })
        })
    }

    /// Plan updates and automatic Plan events, newest first.
    pub fn plan_record_feed(
        &self,
        plan_id: &str,
        limit: u32,
        offset: u32,
        updates_only: bool,
    ) -> Result<Vec<PlanFeedEntry>, Error> {
        read_scope::run(&self.connection, |tx| {
            plans::get(tx, plan_id)?;
            let heading = crate::documents::HEADING;
            let shown = crate::plan_reviews::SHOWN_IN_ACTIVITY;
            let sql = if updates_only {
                format!(
                    "WITH page AS MATERIALIZED (
                        SELECT number AS seq, reported_at AS at
                          FROM plan_updates WHERE plan_id = ?1
                         ORDER BY reported_at DESC, number DESC LIMIT ?2 OFFSET ?3
                     )
                     SELECT 1, u.id, u.plan_id, page.at, u.editing_agent,
                            u.brief, u.supporting_document_id, u.updated_at,
                            NULL, NULL, NULL, NULL,
                            CASE WHEN d.id IS NOT NULL THEN {heading} END,
                            d.trashed,
                            d.originating_plan_update_id IS NOT u.id
                       FROM page
                       JOIN plan_updates u ON u.number = page.seq
                       LEFT JOIN documents d ON d.id = u.supporting_document_id
                      ORDER BY page.at DESC, page.seq DESC"
                )
            } else {
                format!(
                    "WITH page AS MATERIALIZED (
                        SELECT * FROM (
                            SELECT 1 AS authored, number AS seq, reported_at AS at
                              FROM plan_updates WHERE plan_id = ?1
                             ORDER BY reported_at DESC, number DESC
                             LIMIT (?2 + ?3)
                        )
                        UNION ALL
                        SELECT * FROM (
                            SELECT 0 AS authored, number AS seq, occurred_at AS at
                              FROM plan_events WHERE plan_id = ?1
                             ORDER BY occurred_at DESC, number DESC
                             LIMIT (?2 + ?3)
                        )
                        UNION ALL
                        SELECT * FROM (
                            SELECT 2 AS authored, rowid AS seq, created_at AS at
                              FROM plan_review_facts f WHERE f.plan_id = ?1 AND {shown}
                             ORDER BY created_at DESC, rowid DESC
                             LIMIT (?2 + ?3)
                        )
                        ORDER BY at DESC, authored DESC, seq DESC
                        LIMIT ?2 OFFSET ?3
                     )
                     SELECT page.authored,
                            CASE page.authored WHEN 1 THEN u.id WHEN 0 THEN e.id ELSE r.id END,
                            CASE page.authored WHEN 1 THEN u.plan_id WHEN 0 THEN e.plan_id
                                 ELSE r.plan_id END,
                            page.at,
                            CASE WHEN page.authored = 1 THEN u.editing_agent ELSE e.editing_agent END,
                            u.brief,
                            u.supporting_document_id,
                            u.updated_at,
                            CASE WHEN page.authored = 2 THEN 'review_' || r.kind ELSE e.kind END,
                            e.from_value,
                            CASE WHEN page.authored = 2 THEN CAST(COALESCE(
                                     json_extract(r.body, '$.once'),
                                     json_extract(r.body, '$.reference')) AS TEXT)
                                 ELSE e.to_value END,
                            e.evidence_kind,
                            CASE WHEN d.id IS NOT NULL THEN {heading} END,
                            d.trashed,
                            d.originating_plan_update_id IS NOT u.id
                       FROM page
                       LEFT JOIN plan_updates u ON page.authored = 1 AND u.number = page.seq
                       LEFT JOIN plan_events e ON page.authored = 0 AND e.number = page.seq
                       LEFT JOIN plan_review_facts r ON page.authored = 2 AND r.rowid = page.seq
                       LEFT JOIN documents d ON d.id = CASE
                           WHEN page.authored = 1 THEN u.supporting_document_id
                           WHEN e.kind = 'plan_spec_changed' THEN e.to_value
                       END
                      ORDER BY page.at DESC, page.authored DESC, page.seq DESC"
                )
            };
            let mut statement = tx.prepare_cached(&sql)?;
            let mut rows = statement.query(params![
                plan_id,
                i64::from(limit.clamp(1, 100)),
                i64::from(offset)
            ])?;
            let mut feed = Vec::new();
            while let Some(row) = rows.next()? {
                if row.get::<_, i64>(0)? == 1 {
                    let details = match row.get::<_, Option<String>>(12)? {
                        Some(heading) => Some(UpdateDetails {
                            heading,
                            trashed: row.get(13)?,
                            attached: row.get(14)?,
                        }),
                        None => None,
                    };
                    feed.push(PlanFeedEntry::Authored {
                        update: PlanUpdate {
                            id: row.get(1)?,
                            plan_id: row.get(2)?,
                            reported_at: row.get(3)?,
                            editing_agent: row.get(4)?,
                            brief: row.get(5)?,
                            supporting_document_id: row.get(6)?,
                            updated_at: row.get(7)?,
                            details,
                        },
                    });
                } else {
                    feed.push(PlanFeedEntry::Automatic {
                        event: event_from(row)?,
                    });
                }
            }
            Ok(feed)
        })
    }

    pub fn plan_update(&self, plan_id: &str, id: &str) -> Result<PlanUpdate, Error> {
        read_scope::run(&self.connection, |tx| {
            plans::get(tx, plan_id)?;
            get_update(tx, plan_id, id)
        })
    }

    /// The latest Plan update, bounded like a ticket's.
    pub fn latest_plan_update(&self, plan_id: &str) -> Result<Option<LatestUpdate>, Error> {
        read_scope::run(&self.connection, |tx| {
            plans::get(tx, plan_id)?;
            latest(tx, plan_id)
        })
    }

    pub fn add_plan_update(
        &mut self,
        plan_id: &str,
        brief: &str,
        agent: Option<&str>,
        details: Option<&str>,
        existing_document_id: Option<&str>,
    ) -> Result<PlanUpdate, Error> {
        // Blank details are no details: an untouched empty capture creates nothing.
        let details = details.filter(|text| !text.trim().is_empty());
        if details.is_some() && existing_document_id.is_some() {
            return Err(Error::ConflictingActivitySupport);
        }
        write_scope::run(&self.connection, |tx| {
            plans::get(tx, plan_id)?;
            if activities::is_blank_brief(brief) {
                return Err(Error::EmptyActivityBrief);
            }
            let agent = crate::history::clean_agent(agent);
            let id = Uuid::new_v4().to_string();
            tx.execute(
                "INSERT INTO plan_updates (id, plan_id, brief, editing_agent) VALUES (?1, ?2, ?3, ?4)",
                params![id, plan_id, brief, agent],
            )?;
            let document_id = if let Some(body) = details {
                Some(activities::create_details_document(
                    tx,
                    RecordOwner::Plan,
                    &id,
                    body,
                    agent,
                )?)
            } else if let Some(document) = existing_document_id {
                activities::linkable_document(tx, document)?;
                Some(document.to_owned())
            } else {
                None
            };
            tx.execute(
                "UPDATE plan_updates SET supporting_document_id = ?1 WHERE id = ?2",
                params![document_id, id],
            )?;
            crate::embedded_attachments::index(tx, &id, brief)?;
            record_write(
                tx,
                ChatLinkKind::Plan,
                plan_id,
                None,
                AutoWriteOp::Plan,
                false,
                None,
            )?;
            let update = get_update(tx, plan_id, &id)?;
            if agent.is_none() && crate::inbox::is_acting_local_person(tx)? {
                advance_read_marker(tx, plan_id, &update.reported_at)?;
            }
            Ok(update)
        })
    }

    pub fn edit_plan_update(
        &mut self,
        plan_id: &str,
        id: &str,
        patch: ActivityPatch,
    ) -> Result<PlanUpdate, Error> {
        if patch
            .brief
            .as_ref()
            .is_some_and(|brief| activities::is_blank_brief(brief))
        {
            return Err(Error::EmptyActivityBrief);
        }
        write_scope::run(&self.connection, |tx| {
            plans::get(tx, plan_id)?;
            let agent = crate::history::clean_agent(patch.editing_agent.as_deref());
            let current = get_update(tx, plan_id, id)?;
            let brief_changed = patch
                .brief
                .as_ref()
                .is_some_and(|brief| *brief != current.brief);
            // Saving what is already stored changes nothing, `updated_at` included.
            if !brief_changed
                && agent.is_none_or(|agent| current.editing_agent.as_deref() == Some(agent))
            {
                return Ok(current);
            }
            tx.execute(
                "UPDATE plan_updates SET brief = COALESCE(?1, brief), editing_agent = COALESCE(?2, editing_agent),
                        updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                 WHERE plan_id = ?3 AND id = ?4",
                params![patch.brief, agent, plan_id, id],
            )?;
            let updated = get_update(tx, plan_id, id)?;
            if brief_changed {
                crate::embedded_attachments::index(tx, id, &updated.brief)?;
                record_write(
                    tx,
                    ChatLinkKind::Plan,
                    plan_id,
                    None,
                    AutoWriteOp::Plan,
                    false,
                    None,
                )?;
            }
            Ok(updated)
        })
    }

    pub fn delete_plan_update(&mut self, plan_id: &str, id: &str) -> Result<(), Error> {
        write_scope::run(&self.connection, |tx| {
            plans::get(tx, plan_id)?;
            get_update(tx, plan_id, id)?;
            // A Details Document that was never kept goes to the "opened" list so it
            // does not vanish with the update, as for tickets.
            tx.execute(
                "INSERT INTO document_opens (document_id) SELECT id FROM documents
                 WHERE originating_plan_update_id = ?1 AND kept = 0 ON CONFLICT(document_id) DO NOTHING",
                [id],
            )?;
            tx.execute(
                "DELETE FROM plan_updates WHERE plan_id = ?1 AND id = ?2",
                params![plan_id, id],
            )?;
            Ok(())
        })
    }

    pub fn add_plan_evidence(
        &mut self,
        plan_id: &str,
        input: EvidenceInput,
    ) -> Result<Evidence, Error> {
        self.record_plan_evidence(plan_id, input, false)
    }

    pub fn record_plan_evidence(
        &mut self,
        plan_id: &str,
        input: EvidenceInput,
        force_new: bool,
    ) -> Result<Evidence, Error> {
        evidence::validate(&input)?;
        write_scope::run(&self.connection, |tx| {
            plans::get(tx, plan_id)?;
            if !force_new && let Some(old) = evidence::Owner::Plan(plan_id).oldest(tx, &input)? {
                return edit_evidence(tx, plan_id, old, &input);
            }
            let id = Uuid::new_v4().to_string();
            tx.execute(
                "INSERT INTO plan_evidence (id, plan_id, kind, name, value, editing_agent)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    id,
                    plan_id,
                    evidence::kind_string(input.kind),
                    input.name,
                    input.value,
                    crate::history::clean_agent(input.editing_agent.as_deref())
                ],
            )?;
            record_event(
                tx,
                plan_id,
                PlanEventChange::PlanEvidenceChanged {
                    evidence_kind: input.kind,
                    name: input.name.clone(),
                    added: true,
                },
                input.editing_agent.as_deref(),
            )?;
            record_write(
                tx,
                ChatLinkKind::Plan,
                plan_id,
                None,
                AutoWriteOp::Evidence,
                false,
                None,
            )?;
            get_evidence(tx, plan_id, &id)
        })
    }

    pub fn edit_plan_evidence(
        &mut self,
        plan_id: &str,
        id: &str,
        input: EvidenceInput,
    ) -> Result<Evidence, Error> {
        evidence::validate(&input)?;
        write_scope::run(&self.connection, |tx| {
            plans::get(tx, plan_id)?;
            edit_evidence(tx, plan_id, get_evidence(tx, plan_id, id)?, &input)
        })
    }

    pub fn delete_plan_evidence(&mut self, plan_id: &str, id: &str) -> Result<(), Error> {
        self.remove_plan_evidence(plan_id, id).map(|_| ())
    }

    pub(crate) fn remove_plan_evidence(
        &mut self,
        plan_id: &str,
        id: &str,
    ) -> Result<Evidence, Error> {
        write_scope::run(&self.connection, |tx| {
            plans::get(tx, plan_id)?;
            let old = get_evidence(tx, plan_id, id)?;
            tx.execute(
                "DELETE FROM plan_evidence WHERE plan_id = ?1 AND id = ?2",
                params![plan_id, id],
            )?;
            record_event(
                tx,
                plan_id,
                PlanEventChange::PlanEvidenceChanged {
                    evidence_kind: old.kind,
                    name: old.name.clone(),
                    added: false,
                },
                None,
            )?;
            Ok(old)
        })
    }

    /// Plan evidence, oldest first.
    pub fn plan_evidence(
        &self,
        plan_id: &str,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<Evidence>, Error> {
        read_scope::run(&self.connection, |tx| {
            plans::get(tx, plan_id)?;
            let mut statement = tx.prepare_cached(&format!(
                "SELECT {EVIDENCE_COLUMNS} FROM plan_evidence WHERE plan_id = ?1
                 ORDER BY number LIMIT ?2 OFFSET ?3"
            ))?;
            Ok(statement
                .query_map(params![plan_id, limit.clamp(1, 100), offset], evidence::row)?
                .collect::<Result<Vec<_>, _>>()?)
        })
    }

    pub fn plan_evidence_view_page(
        &self,
        plan_id: &str,
        limit: u32,
        offset: u32,
    ) -> Result<EvidenceViewPage, Error> {
        read_scope::run(&self.connection, |tx| {
            plans::get(tx, plan_id)?;
            view_page(tx, plan_id, limit, offset)
        })
    }

    pub fn set_plan_attachment(
        &mut self,
        plan_id: &str,
        attachment_id: &str,
        present: bool,
    ) -> Result<Plan, Error> {
        write_scope::run(&self.connection, |tx| {
            let attachment = crate::attachments::read_attachment(tx, attachment_id)?;
            // Check the Plan first so missing targets fail before validating bytes.
            plans::get(tx, plan_id)?;
            if present {
                crate::attachment_cleanup::restore_reference(tx, attachment_id)?;
                crate::attachments::validate_attachment_reference(tx, &attachment)?;
                tx.execute(
                    "INSERT OR IGNORE INTO plan_attachments (plan_id, attachment_id) VALUES (?1, ?2)",
                    params![plan_id, attachment_id],
                )?;
            } else {
                tx.execute(
                    "DELETE FROM plan_attachments WHERE plan_id = ?1 AND attachment_id = ?2",
                    params![plan_id, attachment_id],
                )?;
            }
            plans::get(tx, plan_id)
        })
    }

    /// Direct Plan files only, in the order they were registered.
    pub fn plan_attachments(&self, plan_id: &str) -> Result<Vec<Attachment>, Error> {
        self.prepare_discovery()?;
        read_scope::run(&self.connection, |tx| {
            plans::get(tx, plan_id)?;
            files(tx, plan_id)
        })
    }

    /// Remember that this device has seen the Plan's updates up to `through`. Never moves back.
    pub fn mark_plan_updates_read(&mut self, plan_id: &str, through: &str) -> Result<(), Error> {
        write_scope::run(&self.connection, |tx| {
            plans::get(tx, plan_id)?;
            advance_read_marker(tx, plan_id, through)
        })
    }

    /// Mark the update reported at `from`, and those after it, as not seen on this
    /// device. Only a person does, from its Inbox row.
    pub fn mark_plan_updates_unread(&mut self, plan_id: &str, from: &str) -> Result<(), Error> {
        write_scope::run(&self.connection, |tx| {
            plans::get(tx, plan_id)?;
            tx.prepare_cached(
                "UPDATE plan_update_reads
                    SET seen_through = min(seen_through, COALESCE((SELECT MAX(reported_at)
                          FROM plan_updates WHERE plan_id = ?1 AND reported_at < ?2), ''))
                  WHERE plan_id = ?1",
            )?
            .execute(params![plan_id, from])?;
            Ok(())
        })
    }
}
