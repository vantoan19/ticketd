//! A Plan's review: ticket by ticket, or once at the end. Every choice, report and
//! answer is a fact that is added and never changed (ADR 0105).

mod change;

pub use change::{PlanChangeRoute, PlanChangeTarget};

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::format::{ChangeToken::Moves, Storage, Table, named::Migration};
use crate::workflow_runs::{ReportRun, ReportWriting, is_newer, linked_items};
use crate::workflows::check_counts::passed_check_counts;
use crate::workflows::outcomes::{self, OutcomeWay};
use crate::{Error, Status, StatusChoice, StepWho, Ticket, Workspace, plans, read_scope};

/// Whether the app offers "once at the end": the report's Agent can start.
pub(crate) const REPORTS_CAN_START: bool = true;

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "plan-reviews.facts",
        requires: &["workflows.chat-work"],
        apply: migrate,
        tables: &[
            Table::exported(
                "plan_review_facts",
                "id, plan_id, kind, body, created_at",
                Moves,
            ),
            Table::exported(
                "workflow_steps",
                "status_id, start, who, says, always_asks",
                Moves,
            ),
        ],
    }],
};

fn migrate(connection: &Transaction<'_>) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE plan_review_facts (
            id TEXT NOT NULL PRIMARY KEY,
            plan_id TEXT NOT NULL,
            kind TEXT NOT NULL,
            body TEXT NOT NULL,
            created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
        );
        CREATE INDEX plan_review_facts_plan ON plan_review_facts(plan_id, created_at, id);",
    )?;
    crate::format::add_column_if_missing(
        connection,
        "workflow_steps",
        "always_asks",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    crate::sync::capture::migrate_plan_review_capture(connection)?;
    crate::sync::engine::adopt_step_always_asks(connection)?;
    crate::change_token::track(connection, "plan_review_facts")
}

/// What one fact says. `by` is the Agent that wrote a report; choices and answers
/// are a person's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Fact {
    Choice {
        once: bool,
        #[serde(default)]
        agent: Option<String>,
    },
    Report {
        update: String,
        tickets: Vec<SeenTicket>,
        version: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        points: Vec<ReportPoint>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        not_tried: Vec<String>,
    },
    /// A person's request for a change, and the ticket it became or reopened.
    Asked {
        report: String,
        words: String,
        ticket: String,
        reference: String,
        /// How a reopened ticket stood; none for a new one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        back: Option<change::Back>,
    },
    Accepted {
        report: String,
    },
    Undone {
        fact: String,
    },
}

impl Fact {
    fn kind(&self) -> &'static str {
        match self {
            Self::Choice { .. } => "choice",
            Self::Report { .. } => "report",
            Self::Accepted { .. } => "accepted",
            Self::Asked { .. } => "asked",
            Self::Undone { .. } => "undone",
        }
    }
}

/// How one point of the spec, or of the purpose, stands.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointMet {
    Met,
    Failed,
    NotTried,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportPoint {
    pub met: PointMet,
    pub asked: String,
    /// What shows it, in a few words.
    pub proof: String,
    /// The ticket whose check or evidence the proof is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub ticket: Option<String>,
    /// The File that shows it, of a ticket of the Plan or of the Plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub file: Option<String>,
}

/// What a report holds beside its words.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReportProof {
    pub points: Vec<ReportPoint>,
    pub not_tried: Vec<String>,
}

/// A request for a change that a report answers, or that waits for the next one.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanRequest {
    pub id: String,
    pub words: String,
    pub reference: String,
    pub asked_at: String,
}

/// A ticket as a report saw it.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeenTicket {
    pub id: String,
    pub reference: String,
    /// The stay at its step. Another one means the ticket moved since.
    pub visit: String,
    /// The Agent that moved it there; none for a person or a source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub closed_by: Option<String>,
}

#[derive(Debug, Clone)]
struct Stored {
    id: String,
    created_at: String,
    fact: Fact,
}

/// What "once at the end" means for an open ticket.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnceFor {
    /// A passed check closes it.
    Closes,
    /// It waits for you already.
    Waits,
    /// Its review always asks.
    AlwaysAsks,
    /// No Agent checks it.
    Unchecked,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenPlanTicket {
    pub reference: String,
    pub title: String,
    pub once: OnceFor,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanReport {
    pub id: String,
    pub update_id: String,
    pub brief: String,
    pub written_at: String,
    pub agent: Option<String>,
    pub tickets: Vec<SeenTicket>,
    /// The commits, pull request changes, Files and Artifact versions it saw.
    pub version: Vec<String>,
    /// It saw the tickets as they are now. Only such a report can be accepted.
    pub current: bool,
    /// Work was linked that it did not see.
    pub newer_work: bool,
    pub points: Vec<ReportPoint>,
    pub not_tried: Vec<String>,
    /// The request this report answers first.
    pub asked: Option<PlanRequest>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanAcceptance {
    pub id: String,
    pub report: String,
    pub accepted_at: String,
    pub version: Vec<String>,
}

/// What opened or arrived after the result was accepted.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanChangedSince {
    pub opened: Vec<String>,
    pub newer_work: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanReview {
    pub plan_id: String,
    pub once: bool,
    /// The saved Agent that writes the report.
    pub agent: Option<String>,
    /// Whether "once at the end" can be chosen on this version.
    pub can_choose: bool,
    pub open: Vec<OpenPlanTicket>,
    pub done: u32,
    pub report: Option<PlanReport>,
    pub accepted: Option<PlanAcceptance>,
    pub changed: Option<PlanChangedSince>,
    /// A request for a change that no report answered yet.
    pub request: Option<PlanRequest>,
    /// The report's Agent at work on this computer, or why it stopped.
    pub writing: Option<ReportWriting>,
    /// Whether the report starts by itself on this computer.
    pub starts_here: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PlanReviewChange {
    Choose {
        once: bool,
        #[serde(default)]
        agent: Option<String>,
    },
    /// Accept the report a person read.
    Accept { report: String },
    /// Ask for a change to the report a person read: a new ticket in the Plan, or a
    /// Done one opened again.
    Ask {
        report: String,
        words: String,
        target: PlanChangeTarget,
    },
    /// Take a choice, an acceptance or a request back.
    Undo { fact: String },
}

/// One report in a person's Inbox.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingPlanReport {
    pub plan_id: String,
    pub plan_name: String,
    pub report: String,
    pub brief: String,
    pub written_at: String,
    pub agent: Option<String>,
}

impl Workspace {
    /// How this Plan is reviewed, its newest report and what changed since.
    pub fn plan_review(&self, plan: &str) -> Result<PlanReview, Error> {
        read_scope::run(&self.connection, |tx| view(tx, plan))
    }

    /// Choose, accept or undo. Only a person does, in the app. A repeated
    /// `request_id` adds nothing.
    pub fn change_plan_review(
        &mut self,
        request_id: &str,
        plan: &str,
        change: PlanReviewChange,
    ) -> Result<PlanReview, Error> {
        let id = fact_id(request_id)?;
        self.in_write_scope(|workspace| {
            let connection = &workspace.connection;
            plans::get(connection, plan)?;
            if !outcomes::person_decides(connection, None)? {
                return Err(Error::ProjectStatus(
                    "Only a person chooses and answers a Plan's review, in ticketd.".into(),
                ));
            }
            if exists(connection, &id)? {
                return view(connection, plan);
            }
            let facts = facts(connection, plan)?;
            let fact = match change {
                PlanReviewChange::Choose { once, agent } => {
                    plans::ensure_active(connection, plan)?;
                    if let Some(agent) = &agent
                        && !crate::agents::exists(connection, agent)?
                    {
                        return Err(refused("that Agent is unavailable"));
                    }
                    if once
                        && let Some(agent) = &agent
                        && let Some(name) = crate::workflow_runs::needs_driving(connection, agent)?
                    {
                        return Err(refused(&format!(
                            "{name} runs with an app you drive, which can't write a report \
                             alone. Choose another Agent"
                        )));
                    }
                    Fact::Choice { once, agent }
                }
                PlanReviewChange::Accept { report } => {
                    let newest = newest_report(&facts);
                    if newest.is_none_or(|found| found.stored.id != report) {
                        return Err(refused("a newer report is there. Read it first"));
                    }
                    let members = members(connection, plan)?;
                    if newest.is_some_and(|found| !saw(found.tickets, &members)) {
                        return Err(refused("the Plan changed since this report"));
                    }
                    Fact::Accepted { report }
                }
                PlanReviewChange::Ask {
                    report,
                    words,
                    target,
                } => {
                    plans::ensure_active(connection, plan)?;
                    let newest = newest_report(&facts);
                    let members = members(connection, plan)?;
                    if newest.is_none_or(|found| found.stored.id != report) {
                        return Err(refused("a newer report is there. Read it first"));
                    }
                    if newest.is_some_and(|found| !saw(found.tickets, &members)) {
                        return Err(refused("the Plan changed since this report"));
                    }
                    workspace.ask_for_change(plan, report, &words, target)?
                }
                PlanReviewChange::Undo { fact } => {
                    let Some(taken) = facts.iter().find(|stored| stored.id == fact) else {
                        return Err(refused("there is nothing to undo"));
                    };
                    match &taken.fact {
                        Fact::Choice { .. } | Fact::Accepted { .. } => {}
                        Fact::Asked {
                            reference, back, ..
                        } => workspace.take_back_change(reference, back.as_ref())?,
                        Fact::Report { .. } | Fact::Undone { .. } => {
                            return Err(refused("there is nothing to undo"));
                        }
                    }
                    Fact::Undone { fact }
                }
            };
            insert(&workspace.connection, &id, plan, &fact)?;
            // The Plan's worktree is tidied some days after you accept; Undo keeps it.
            match &fact {
                Fact::Accepted { .. } => {
                    workspace.record_plan_report_accepted(plan, chrono::Utc::now())?;
                }
                Fact::Undone { fact }
                    if facts.iter().any(|stored| {
                        &stored.id == fact && matches!(stored.fact, Fact::Accepted { .. })
                    }) =>
                {
                    workspace.forget_plan_report_accepted(plan)?;
                }
                _ => {}
            }
            if let Some(once) = match &fact {
                Fact::Choice { once, .. } => Some(*once),
                Fact::Undone { .. } => Some(reviewed_once(&workspace.connection, plan)?),
                _ => None,
            } {
                crate::workflow_runs::follow_review_choice(&workspace.connection, plan, once)?;
            }
            view(&workspace.connection, plan)
        })
    }

    /// The report about a Plan that is reviewed once, as its Plan update. It counts
    /// for the tickets as they are now. From a Chat, only the report's own Agent
    /// writes it, and it leaves the Plan's folder as it found it.
    pub fn report_plan_review(
        &mut self,
        request_id: &str,
        plan: &str,
        brief: &str,
        proof: ReportProof,
        agent: Option<&str>,
    ) -> Result<PlanReview, Error> {
        let id = fact_id(request_id)?;
        if exists(&self.connection, &id)? {
            return self.plan_review(plan);
        }
        let run = self.check_report_writer(plan)?;
        self.in_write_scope(|workspace| {
            if exists(&workspace.connection, &id)? {
                return view(&workspace.connection, plan);
            }
            plans::ensure_active(&workspace.connection, plan)?;
            ensure_report_due(&workspace.connection, plan)?;
            let members = members(&workspace.connection, plan)?;
            check_points(&workspace.connection, plan, &members, &proof.points)?;
            // A started Agent reports on what its folder was made from.
            let (tickets, version) = match run.as_ref().map(ReportRun::looked_at).transpose()? {
                Some(Some((tickets, version))) => {
                    if !saw(&tickets, &members) {
                        return Err(refused("the Plan's tickets changed since you started"));
                    }
                    (tickets, version)
                }
                _ => {
                    let version = version(&workspace.connection, &members)?;
                    (members.into_iter().map(|(_, seen)| seen).collect(), version)
                }
            };
            let agent = run.as_ref().map(|run| run.agent_name.as_str()).or(agent);
            let update = workspace.add_plan_update(plan, brief, agent, None, None)?;
            let fact = Fact::Report {
                update: update.id,
                tickets,
                version,
                points: proof.points.clone(),
                not_tried: proof.not_tried.clone(),
            };
            insert(&workspace.connection, &id, plan, &fact)?;
            if let Some(run) = &run {
                workspace.report_given(&run.run)?;
            }
            view(&workspace.connection, plan)
        })
    }

    /// Reports nobody answered yet, of the Plans that are reviewed once.
    pub fn waiting_plan_reports(&self) -> Result<Vec<WaitingPlanReport>, Error> {
        read_scope::run(&self.connection, |tx| {
            let plans = tx
                .prepare_cached(
                    "SELECT p.id, p.name FROM plans p
                      WHERE p.archived = 0 AND EXISTS (SELECT 1 FROM plan_review_facts f
                             WHERE f.plan_id = p.id AND f.kind = 'report')
                      ORDER BY p.name, p.id",
                )?
                .query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let mut waiting = Vec::new();
            for (plan_id, plan_name) in plans {
                let review = view(tx, &plan_id)?;
                let Some(report) = review.report else {
                    continue;
                };
                if review.once && report.current && review.accepted.is_none() {
                    waiting.push(WaitingPlanReport {
                        plan_id,
                        plan_name,
                        report: report.id,
                        brief: report.brief,
                        written_at: report.written_at,
                        agent: report.agent,
                    });
                }
            }
            Ok(waiting)
        })
    }
}

/// The facts of a Plan `?1` that its Activity shows, for a query that names them `f`:
/// choices and acceptances nobody took back.
pub(crate) const SHOWN_IN_ACTIVITY: &str = "f.kind IN ('choice', 'accepted', 'asked')
    AND f.id NOT IN (SELECT json_extract(u.body, '$.fact') FROM plan_review_facts u
                      WHERE u.plan_id = ?1 AND u.kind = 'undone')";

pub(crate) fn activity_count(connection: &Connection, plan: &str) -> Result<u32, Error> {
    Ok(connection
        .prepare_cached(&format!(
            "SELECT count(*) FROM plan_review_facts f WHERE f.plan_id = ?1 AND {SHOWN_IN_ACTIVITY}"
        ))?
        .query_row([plan], |row| row.get(0))?)
}

/// A report comes when the Plan is reviewed once, no ticket is open and one is Done.
pub(crate) fn ensure_report_due(connection: &Connection, plan: &str) -> Result<(), Error> {
    if !reviewed_once(connection, plan)? {
        return Err(refused("this Plan is reviewed ticket by ticket"));
    }
    let members = members(connection, plan)?;
    if members.iter().any(|(ticket, _)| is_open(ticket.status)) {
        return Err(refused("a ticket of this Plan is still open"));
    }
    if !members
        .iter()
        .any(|(ticket, _)| ticket.status == Status::Done)
    {
        return Err(refused("no ticket of this Plan is Done"));
    }
    Ok(())
}

/// The Plan's tickets with their visits: what a report is about.
pub(crate) fn ticket_list(connection: &Connection, plan: &str) -> Result<String, Error> {
    let seen: Vec<String> = members(connection, plan)?
        .into_iter()
        .map(|(_, seen)| format!("{}:{}", seen.id, seen.visit))
        .collect();
    Ok(seen.join(" "))
}

/// The tickets and linked work a report written now would be about.
pub(crate) fn looked_at(
    connection: &Connection,
    plan: &str,
) -> Result<(Vec<SeenTicket>, Vec<String>), Error> {
    let members = members(connection, plan)?;
    let version = version(connection, &members)?;
    Ok((members.into_iter().map(|(_, seen)| seen).collect(), version))
}

/// Whether a report already counts for the Plan as it is.
pub(crate) fn reported(connection: &Connection, plan: &str) -> Result<bool, Error> {
    let facts = facts(connection, plan)?;
    let members = members(connection, plan)?;
    Ok(newest_report(&facts).is_some_and(|report| saw(report.tickets, &members)))
}

/// A failed or outdated check never stands in a report as passed.
fn check_points(
    connection: &Connection,
    plan: &str,
    members: &[(Ticket, SeenTicket)],
    points: &[ReportPoint],
) -> Result<(), Error> {
    for point in points {
        if point.asked.trim().is_empty() {
            return Err(refused("a point of the report has no words"));
        }
        if let Some(file) = &point.file
            && !plan_holds_file(connection, plan, file)?
        {
            return Err(refused(&format!(
                "the File {file} is not linked in this Plan or to one of its tickets"
            )));
        }
        let Some(reference) = &point.ticket else {
            continue;
        };
        let Some((ticket, _)) = members
            .iter()
            .find(|(ticket, _)| &ticket.reference == reference)
        else {
            return Err(refused(&format!("{reference} is not in this Plan")));
        };
        if point.met == PointMet::Met
            && crate::workflow_runs::check_stands(connection, &ticket.id)? == Some(false)
        {
            return Err(refused(&format!(
                "the check of {reference} failed or no longer counts. Give that point as failed or not tried"
            )));
        }
    }
    Ok(())
}

fn plan_holds_file(connection: &Connection, plan: &str, file: &str) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(
                 SELECT 1 FROM plan_attachments WHERE plan_id = ?1 AND attachment_id = ?2
                 UNION ALL
                 SELECT 1 FROM ticket_attachments a JOIN tickets t ON t.id = a.ticket_id
                  WHERE t.plan_id = ?1 AND t.trashed = 0 AND a.attachment_id = ?2)",
        )?
        .query_row([plan, file], |row| row.get(0))?)
}

fn refused(message: &str) -> Error {
    Error::ProjectStatus(message.into())
}

fn fact_id(request_id: &str) -> Result<String, Error> {
    if request_id.trim().is_empty() {
        return Err(refused("give the change a request ID"));
    }
    Ok(Uuid::new_v5(
        &Uuid::NAMESPACE_OID,
        format!("plan-review:{request_id}").as_bytes(),
    )
    .to_string())
}

fn exists(connection: &Connection, id: &str) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM plan_review_facts WHERE id = ?1)")?
        .query_row([id], |row| row.get(0))?)
}

fn insert(connection: &Connection, id: &str, plan: &str, fact: &Fact) -> Result<(), Error> {
    // Later than every fact here, so a second choice in the same millisecond stays second.
    connection
        .prepare_cached(
            "INSERT INTO plan_review_facts (id, plan_id, kind, body, created_at)
             VALUES (?1, ?2, ?3, ?4, MAX(strftime('%Y-%m-%dT%H:%M:%fZ','now'),
               COALESCE((SELECT strftime('%Y-%m-%dT%H:%M:%fZ', MAX(created_at), '+0.001 seconds')
                           FROM plan_review_facts WHERE plan_id = ?2), '')))",
        )?
        .execute(params![id, plan, fact.kind(), serde_json::to_string(fact)?])?;
    Ok(())
}

/// A fact another computer wrote. Facts never change, so one that is here stays.
pub(crate) fn apply_synced(
    connection: &Connection,
    id: &str,
    plan: &str,
    created_at: &str,
    body: &str,
) -> Result<(), Error> {
    let fact: Fact = serde_json::from_str(body)
        .map_err(|error| Error::SyncFile(format!("invalid Plan review: {error}")))?;
    connection
        .prepare_cached(
            "INSERT OR IGNORE INTO plan_review_facts (id, plan_id, kind, body, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?
        .execute(params![id, plan, fact.kind(), body, created_at])?;
    Ok(())
}

/// Every fact of the Plan that nobody took back, oldest first.
fn facts(connection: &Connection, plan: &str) -> Result<Vec<Stored>, Error> {
    let rows = connection
        .prepare_cached(
            "SELECT id, created_at, body FROM plan_review_facts
              WHERE plan_id = ?1 ORDER BY created_at, id",
        )?
        .query_map([plan], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut facts = Vec::with_capacity(rows.len());
    for (id, created_at, body) in rows {
        // A kind a newer ticketd added says nothing here.
        if let Ok(fact) = serde_json::from_str(&body) {
            facts.push(Stored {
                id,
                created_at,
                fact,
            });
        }
    }
    let undone: BTreeSet<String> = facts
        .iter()
        .filter_map(|stored| match &stored.fact {
            Fact::Undone { fact } => Some(fact.clone()),
            _ => None,
        })
        .collect();
    facts.retain(|stored| !undone.contains(&stored.id));
    Ok(facts)
}

fn choice(facts: &[Stored]) -> Option<(bool, Option<String>)> {
    facts.iter().rev().find_map(|stored| match &stored.fact {
        Fact::Choice { once, agent } => Some((*once, agent.clone())),
        _ => None,
    })
}

#[derive(Clone, Copy)]
struct Report<'a> {
    /// Its place among the facts.
    at: usize,
    stored: &'a Stored,
    update: &'a str,
    tickets: &'a [SeenTicket],
    version: &'a [String],
    points: &'a [ReportPoint],
    not_tried: &'a [String],
}

/// A request no report answered yet.
pub(crate) fn unanswered_request(
    connection: &Connection,
    plan: &str,
) -> Result<Option<PlanRequest>, Error> {
    let facts = facts(connection, plan)?;
    let from = newest_report(&facts).map_or(0, |report| report.at);
    Ok(newest_request(&facts[from..]))
}

/// The Agent chosen to write the report.
pub(crate) fn report_agent(connection: &Connection, plan: &str) -> Result<Option<String>, Error> {
    Ok(choice(&facts(connection, plan)?).and_then(|(_, agent)| agent))
}

fn newest_report(facts: &[Stored]) -> Option<Report<'_>> {
    facts
        .iter()
        .enumerate()
        .rev()
        .find_map(|(at, stored)| match &stored.fact {
            Fact::Report {
                update,
                tickets,
                version,
                points,
                not_tried,
            } => Some(Report {
                at,
                stored,
                update,
                tickets,
                version,
                points,
                not_tried,
            }),
            _ => None,
        })
}

/// The newest request among `facts`.
fn newest_request(facts: &[Stored]) -> Option<PlanRequest> {
    facts.iter().rev().find_map(|stored| match &stored.fact {
        Fact::Asked {
            words, reference, ..
        } => Some(PlanRequest {
            id: stored.id.clone(),
            words: words.clone(),
            reference: reference.clone(),
            asked_at: stored.created_at.clone(),
        }),
        _ => None,
    })
}

fn is_open(status: Status) -> bool {
    status.is_local_progress()
}

/// The Plan's tickets, with each stay at a step.
fn members(connection: &Connection, plan: &str) -> Result<Vec<(Ticket, SeenTicket)>, Error> {
    let references = connection
        .prepare_cached(
            "SELECT reference FROM tickets WHERE plan_id = ?1 AND trashed = 0 ORDER BY number",
        )?
        .query_map([plan], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    references
        .into_iter()
        .map(|reference| {
            let ticket = crate::hydrate::one(connection, &reference)?;
            let closed_by = connection
                .prepare_cached(
                    "SELECT editing_agent FROM ticket_history
                      WHERE ticket_id = ?1 AND kind = 'status' ORDER BY number DESC LIMIT 1",
                )?
                .query_row([&ticket.id], |row| row.get::<_, Option<String>>(0))
                .optional()?
                .flatten();
            let seen = SeenTicket {
                id: ticket.id.clone(),
                reference,
                visit: outcomes::visit(connection, &ticket)?.id,
                closed_by,
            };
            Ok((ticket, seen))
        })
        .collect()
}

/// Whether a report that saw `tickets` saw the Plan as it is: the same tickets, each
/// at the same stay, and none open.
fn saw(tickets: &[SeenTicket], members: &[(Ticket, SeenTicket)]) -> bool {
    let seen: BTreeMap<&str, &str> = tickets
        .iter()
        .map(|ticket| (ticket.id.as_str(), ticket.visit.as_str()))
        .collect();
    seen.len() == members.len()
        && members.iter().all(|(ticket, now)| {
            !is_open(ticket.status) && seen.get(now.id.as_str()) == Some(&now.visit.as_str())
        })
}

/// What is linked on the Plan's tickets, as a check weighs it.
fn version(
    connection: &Connection,
    members: &[(Ticket, SeenTicket)],
) -> Result<Vec<String>, Error> {
    let mut version = BTreeSet::new();
    for (ticket, _) in members {
        version.extend(linked_items(connection, &ticket.id)?);
    }
    Ok(version.into_iter().collect())
}

/// The ways out of a step that go on: not back, and not waiting for an answer.
fn forward(ways: &[outcomes::WorkflowWay]) -> impl Iterator<Item = &outcomes::WorkflowWay> {
    ways.iter()
        .filter(|way| matches!(way.way, OutcomeWay::On | OutcomeWay::End))
}

/// An Agent's step with one outcome on, to a review or the end, and one back.
fn check_way(step: &crate::WorkflowStep, ways: &[outcomes::WorkflowWay]) -> Option<StatusChoice> {
    if !matches!(step.who, Some(StepWho::Agent { .. }))
        || !ways.iter().any(|way| way.way == OutcomeWay::Back)
    {
        return None;
    }
    let mut on = forward(ways);
    let first = on.next()?;
    on.next().is_none().then(|| first.to.clone())
}

fn once_for(connection: &Connection, ticket: &Ticket) -> Result<OnceFor, Error> {
    let (owner, steps) = crate::workflows::ticket_steps(connection, ticket)?;
    let shown = ticket.project_status.as_ref().map(|status| &status.id);
    if steps
        .iter()
        .any(|step| Some(&step.id) == shown && step.person_reviews() && !step.outcomes.is_empty())
    {
        return Ok(OnceFor::Waits);
    }
    let mut closes = false;
    for step in &steps {
        let ways = outcomes::ways(connection, owner.as_deref(), &steps, step)?;
        let Some(to) = check_way(step, &ways) else {
            continue;
        };
        match steps.iter().find(|next| next.id == to.id) {
            Some(next) if next.person_reviews() && next.always_asks => {
                return Ok(OnceFor::AlwaysAsks);
            }
            Some(next) if next.person_reviews() => closes = true,
            _ => closes |= to.kind == Status::Done,
        }
    }
    Ok(if closes {
        OnceFor::Closes
    } else {
        OnceFor::Unchecked
    })
}

/// In a Plan that is reviewed once, an Agent's passed check takes the ticket past
/// your review, to where accepting leads.
pub(crate) fn past_review(
    connection: &Connection,
    ticket: &Ticket,
    agent: Option<&str>,
    check_counts: Option<bool>,
    destination: &mut StatusChoice,
) -> Result<(), Error> {
    let (Some(plan), Some(place)) = (&ticket.plan_id, &ticket.place) else {
        return Ok(());
    };
    if !reviewed_once(connection, plan)?
        || outcomes::person_decides(connection, agent)?
        || check_way(&place.step, &place.ways).is_none_or(|to| to.id != destination.id)
    {
        return Ok(());
    }
    let (owner, steps) = crate::workflows::ticket_steps(connection, ticket)?;
    let Some(review) = steps.iter().find(|step| {
        step.id == destination.id
            && step.person_reviews()
            && !step.outcomes.is_empty()
            && !step.always_asks
    }) else {
        return Ok(());
    };
    let ways = outcomes::ways(connection, owner.as_deref(), &steps, review)?;
    let since = place
        .visit
        .as_ref()
        .map_or("", |visit| visit.since.as_str());
    // The check's own record knows what it saw; without one, the visit's start does.
    let counts = match check_counts {
        Some(counts) => counts,
        None => passed_check_counts(connection, &ticket.id, since)?,
    };
    if let Some(accept) = forward(&ways).next()
        && counts
    {
        *destination = accept.to.clone();
    }
    Ok(())
}

pub(crate) fn reviewed_once(connection: &Connection, plan: &str) -> Result<bool, Error> {
    Ok(choice(&facts(connection, plan)?).is_some_and(|(once, _)| once))
}

/// Only a person puts a ticket into a Plan that is reviewed once: it could pass a
/// review there.
pub(crate) fn guard_join(
    connection: &Connection,
    plan: &str,
    agent: Option<&str>,
) -> Result<(), Error> {
    if reviewed_once(connection, plan)? && !outcomes::person_decides(connection, agent)? {
        let name = plans::get(connection, plan)?.name;
        return Err(Error::ProjectStatus(format!(
            "'{name}' is reviewed once. A person puts a ticket there."
        )));
    }
    Ok(())
}

/// The review as the Plan's page first draws it, for a Plan whose card shows: one
/// reviewed once, or accepted. Any other Plan reads its choices and nothing more.
pub(crate) fn for_page(connection: &Connection, plan: &str) -> Result<Option<PlanReview>, Error> {
    let facts = facts(connection, plan)?;
    let shows = choice(&facts).is_some_and(|(once, _)| once)
        || facts
            .iter()
            .any(|stored| matches!(stored.fact, Fact::Accepted { .. }));
    shows.then(|| view(connection, plan)).transpose()
}

fn view(connection: &Connection, plan: &str) -> Result<PlanReview, Error> {
    plans::get(connection, plan)?;
    let facts = facts(connection, plan)?;
    let (once, agent) = choice(&facts).unwrap_or_default();
    let members = members(connection, plan)?;
    let mut open = Vec::new();
    let mut done = 0;
    for (ticket, _) in &members {
        done += u32::from(ticket.status == Status::Done);
        if is_open(ticket.status) {
            open.push(OpenPlanTicket {
                reference: ticket.reference.clone(),
                title: ticket.title.clone(),
                once: once_for(connection, ticket)?,
            });
        }
    }
    let mut report = None;
    let mut accepted = None;
    let mut changed = None;
    let mut request = newest_request(&facts);
    if let Some(found) = newest_report(&facts) {
        let linked_now = version(connection, &members)?;
        let before = &facts[..found.at];
        let since = before
            .iter()
            .rposition(|fact| matches!(fact.fact, Fact::Report { .. }))
            .map_or(0, |at| at + 1);
        request = newest_request(&facts[found.at..]);
        report = connection
            .prepare_cached(
                "SELECT brief, editing_agent FROM plan_updates WHERE id = ?1 AND plan_id = ?2",
            )?
            .query_row(params![found.update, plan], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
            })
            .optional()?
            .map(|(brief, by)| PlanReport {
                id: found.stored.id.clone(),
                update_id: found.update.to_owned(),
                brief,
                written_at: found.stored.created_at.clone(),
                agent: by,
                tickets: found.tickets.to_vec(),
                version: found.version.to_vec(),
                current: saw(found.tickets, &members),
                newer_work: linked_now.iter().any(|item| is_newer(found.version, item)),
                points: found.points.to_vec(),
                not_tried: found.not_tried.to_vec(),
                asked: newest_request(&before[since..]),
            });
    }
    // The newest acceptance stays, also when a newer report asks again.
    let acceptance = facts.iter().rev().find_map(|stored| match &stored.fact {
        Fact::Accepted { report } => Some((stored, report)),
        _ => None,
    });
    if let Some((stored, answered)) = acceptance
        && let Some((tickets, seen_version)) = facts.iter().find_map(|fact| match &fact.fact {
            Fact::Report {
                tickets, version, ..
            } if fact.id == *answered => Some((tickets, version)),
            _ => None,
        })
    {
        let newer_work = self::version(connection, &members)?
            .iter()
            .any(|item| is_newer(seen_version, item));
        if newer_work || !saw(tickets, &members) {
            changed = Some(PlanChangedSince {
                opened: open.iter().map(|ticket| ticket.reference.clone()).collect(),
                newer_work,
            });
        }
        // A newer report waits for its own answer.
        if report.as_ref().is_none_or(|report| report.id == *answered) {
            accepted = Some(PlanAcceptance {
                id: stored.id.clone(),
                report: answered.clone(),
                accepted_at: stored.created_at.clone(),
                version: seen_version.clone(),
            });
        }
    }
    Ok(PlanReview {
        plan_id: plan.to_owned(),
        once,
        agent,
        can_choose: REPORTS_CAN_START,
        open,
        done,
        report,
        accepted,
        changed,
        request,
        writing: crate::workflow_runs::report_writing(connection, plan)?,
        starts_here: crate::workflow_runs::report_starts_here(connection, plan)?,
    })
}
