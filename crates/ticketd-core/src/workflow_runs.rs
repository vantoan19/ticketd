//! Person-driven workflow work stays bound to the visit that its Chat started on.

mod check;
mod computers;
mod folder;
mod report;
mod start;
mod step;
mod waiting;

use rusqlite::{Connection, OptionalExtension, Transaction, params};

pub use check::{CheckRecord, PlaceCheck};
pub(crate) use check::{
    is_newer, items as linked_items, of_visit as check_of_visit, stands as check_stands,
    weigh as weigh_check,
};
pub(crate) use computers::{first_move_wins, move_into};
pub(crate) use report::ReportRun;
pub(crate) use report::trashed as ticket_trashed;
pub(crate) use report::{
    MIGRATION as REPORT_RUNS, SAW as REPORT_SAW, follow_review_choice, needs_driving,
    retain as retain_reports, starts_here as report_starts_here, writing as report_writing,
};
pub use report::{ReportSwitch, ReportWriting};
pub(crate) use start::{
    STEP_STARTS, blocked_sql, follow_choice, lowers_while_off, note_born, note_stopped,
    on_here as step_starts_here, retain, switch_off,
};
pub use start::{StepAutomation, StepOtherAutomation};
pub(crate) use step::is_step_run;
pub use step::{
    Behind, DrivenStep, OpenedTicket, Reason, Standing, StartStep, StepStarted, StepState,
};
pub(crate) use waiting::{follow_blockers, guard_waiting};

use crate::format::{ChangeToken::Moves, Table, named::Migration};
use crate::{Error, Ticket};

/// The runs that still ask for the person. With the index of the queued and running
/// ones, the runner finds every open run without reading the ended ones.
pub(crate) const ASKING_RUNS: Migration = Migration {
    id: "workflows.asking-runs",
    requires: &["workflows.agent-steps"],
    apply: |transaction| {
        Ok(transaction.execute_batch(
            "CREATE INDEX automation_runs_asking ON automation_runs(step_id)
               WHERE step_id IS NOT NULL AND status = 'needs_attention' AND attention_cleared = 0;",
        )?)
    },
    tables: &[],
};

pub(crate) const MIGRATION: Migration = Migration {
    id: "workflows.chat-work",
    requires: &["workflows.outcomes", "participation.ticket_starts"],
    apply: migrate,
    tables: &[
        Table::exported("workflow_steps", "status_id, start, who, says", Moves),
        Table::exported(
            "record_origins",
            "id, kind, record_id, ticket_id, created_at, actor, device_label, checkout_label, channel, source_label, from_status, to_status, work_action, from_status_id, to_status_id, today_day, today_order, today_wall_day, today_predecessor, workflow_outcome, agent_id",
            Moves,
        ).legacy_export_order(33),
        Table::omitted(
            "workflow_chat_work",
            "the visit and result of person-driven work in a local Chat",
            Moves,
        ),
    ],
};

pub(crate) const CHECKS: Migration = Migration {
    id: "workflows.checks",
    requires: &["workflows.agent-steps"],
    apply: migrate_checks,
    tables: &[],
};

fn migrate_checks(transaction: &Transaction<'_>) -> Result<(), Error> {
    // What was linked on the ticket when the Agent of a check started.
    crate::format::add_column_if_missing(transaction, "workflow_chat_work", "looked_at", "TEXT")?;
    Ok(())
}

pub(crate) const DRIVEN_STEPS: Migration = Migration {
    id: "workflows.driven-steps",
    requires: &["workflows.agent-steps"],
    apply: migrate_driven_steps,
    tables: &[Table::omitted(
        "workflow_driven_steps",
        "the folder and access of a step Chat the person drives on this computer",
        Moves,
    )],
};

fn migrate_driven_steps(transaction: &Transaction<'_>) -> Result<(), Error> {
    transaction.execute_batch(
        "CREATE TABLE workflow_driven_steps (
            chat_id TEXT PRIMARY KEY REFERENCES chats(id) ON DELETE CASCADE,
            access TEXT NOT NULL,
            worktree_id TEXT,
            head TEXT,
            baseline TEXT
        );",
    )?;
    Ok(())
}

pub(crate) const AGENT_STEPS: Migration = Migration {
    id: "workflows.agent-steps",
    requires: &["workflows.chat-work", "automation-run-ownership"],
    apply: migrate_agent_steps,
    tables: &[
        Table::omitted(
            "workflow_step_runs",
            "the folder, access and blocker of a run of a step on this computer",
            Moves,
        ),
        Table::omitted(
            "workflow_step_chats",
            "the local Chat of a ticket and a step",
            Moves,
        ),
    ],
};

fn migrate_agent_steps(transaction: &Transaction<'_>) -> Result<(), Error> {
    transaction.execute_batch(
        "CREATE TABLE workflow_step_runs (
            run_id TEXT PRIMARY KEY REFERENCES automation_runs(id) ON DELETE CASCADE,
            agent_id TEXT NOT NULL,
            access TEXT NOT NULL,
            folder TEXT,
            worktree_id TEXT,
            head TEXT,
            baseline TEXT,
            reason TEXT
        );
        CREATE TABLE workflow_step_chats (
            ticket_id TEXT NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
            step_id TEXT NOT NULL,
            agent_id TEXT NOT NULL,
            chat_id TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
            PRIMARY KEY (ticket_id, step_id)
        );",
    )?;
    for column in ["run_id", "agent_id", "agent_name"] {
        crate::format::add_column_if_missing(transaction, "workflow_chat_work", column, "TEXT")?;
    }
    crate::change_token::track(transaction, "workflow_step_chats")
}

fn migrate(transaction: &Transaction<'_>) -> Result<(), Error> {
    transaction.execute_batch(
        "CREATE TABLE workflow_chat_work (
            chat_id TEXT PRIMARY KEY REFERENCES chats(id) ON DELETE CASCADE,
            ticket_id TEXT NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
            visit TEXT NOT NULL,
            result_input TEXT,
            result_receipt TEXT
        );
        CREATE INDEX workflow_chat_work_ticket ON workflow_chat_work(ticket_id, visit);",
    )?;
    crate::format::add_column_if_missing(transaction, "record_origins", "agent_id", "TEXT")?;
    crate::format::add_column_if_missing(transaction, "workflow_steps", "who", "TEXT")?;
    crate::format::add_column_if_missing(
        transaction,
        "workflow_steps",
        "says",
        "TEXT NOT NULL DEFAULT ''",
    )?;
    crate::sync::capture::migrate_workflow_chat_capture(transaction)?;
    crate::change_token::track(transaction, "workflow_chat_work")
}

fn start_place(ticket: &Ticket) -> Option<&crate::TicketPlace> {
    ticket.place.as_ref().filter(|place| {
        matches!(
            place.step.kind,
            crate::Status::Todo | crate::Status::InProgress | crate::Status::InReview
        ) && !place.ways.is_empty()
            && matches!(
                place.step.who,
                Some(crate::StepWho::Holder | crate::StepWho::Agent { .. })
            )
    })
}

/// The step instruction and the visit it describes for an Assign and start Chat.
pub fn chat_task(ticket: &Ticket) -> Option<(String, String)> {
    let place = start_place(ticket)?;
    let visit = place.visit.as_ref()?.id.clone();
    let reference = &ticket.reference;
    let mut task = format!(
        "Work on {reference}: {}\n\nYou are at {:?} in the {:?} Workflow.",
        ticket.title, place.step.name, place.workflow.name,
    );
    if !place.step.says.is_empty() {
        task.push_str("\n\n");
        task.push_str(&place.step.says);
    }
    use std::fmt::Write;
    let _ = write!(
        task,
        "\n\nWhen done, report one of the results below with `ticketd work finish {reference} --outcome \"RESULT\" --brief \"What you did and what you checked\"`."
    );
    for way in &place.ways {
        let _ = write!(task, "\n- {:?} goes to {:?}.", way.name, way.to.name);
    }
    task.push_str(
        "\n\nStart no line of the brief with `#`. For each thing you did not try, add \
         `--open-check \"…\"` to the command.\n\nDon't push, and leave other branches alone.",
    );
    Some((visit, task))
}

pub(crate) fn bind(
    connection: &Connection,
    chat: &str,
    ticket: &Ticket,
    expected_visit: &str,
) -> Result<(), Error> {
    let latest = start_place(ticket).and_then(|place| place.visit.as_ref());
    if latest.is_none_or(|visit| visit.id != expected_visit) {
        return Err(Error::TicketChanged(ticket.reference.clone()));
    }
    let mut seen = None;
    if let Some(place) = &ticket.place
        && check::is_check(connection, ticket, &place.step.id, place.step.who.as_ref())?
    {
        let agent: Option<(String, String)> = connection
            .query_row(
                "SELECT agent_id, agent_name FROM chat_ticket_starts WHERE chat_id = ?1",
                [chat],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((agent, name)) = agent
            && check::authors(connection, &ticket.id)?.contains(&agent)
        {
            return Err(check::own_work(&name, &ticket.reference));
        }
        seen = Some(serde_json::to_string(&check::items(
            connection, &ticket.id,
        )?)?);
    }
    connection.execute(
        "INSERT INTO workflow_chat_work(chat_id, ticket_id, visit, looked_at)
         VALUES (?1, ?2, ?3, ?4)",
        params![chat, ticket.id, expected_visit, seen],
    )?;
    Ok(())
}

pub(crate) struct BoundWork {
    /// The run of a step that this Chat works for.
    pub(crate) run: Option<String>,
    pub(crate) ticket: String,
    pub(crate) visit: String,
    pub(crate) agent_id: String,
    pub(crate) agent_name: String,
    pub(crate) result_input: Option<String>,
    pub(crate) result_receipt: Option<String>,
}

pub(crate) fn work(connection: &Connection, chat: &str) -> Result<Option<BoundWork>, Error> {
    Ok(connection
        .query_row(
            "SELECT w.ticket_id, w.visit, COALESCE(w.agent_id, s.agent_id),
                COALESCE(w.agent_name, s.agent_name), w.result_input, w.result_receipt, w.run_id
         FROM workflow_chat_work w LEFT JOIN chat_ticket_starts s ON s.chat_id = w.chat_id
         WHERE w.chat_id = ?1 AND COALESCE(w.agent_id, s.agent_id) IS NOT NULL",
            [chat],
            |row| {
                Ok(BoundWork {
                    ticket: row.get(0)?,
                    visit: row.get(1)?,
                    agent_id: row.get(2)?,
                    agent_name: row.get(3)?,
                    result_input: row.get(4)?,
                    result_receipt: row.get(5)?,
                    run: row.get(6)?,
                })
            },
        )
        .optional()?)
}

/// Whether the Agent of the ticket's step starts again in this Chat, and is sent the
/// person's words then.
pub(crate) fn next_start_tells(
    connection: &Connection,
    chat: &str,
    ticket: &Ticket,
) -> Result<bool, Error> {
    let Some(step) = ticket.place.as_ref().map(|place| &place.step.id) else {
        return Ok(false);
    };
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM workflow_step_chats
              WHERE chat_id = ?1 AND ticket_id = ?2 AND step_id = ?3)",
        )?
        .query_row(params![chat, ticket.id, step], |row| row.get(0))?)
}

/// A Chat that gets the person's words works on where the ticket is now, and may give
/// another result there.
pub(crate) fn go_on(connection: &Connection, chat: &str, ticket: &Ticket) -> Result<(), Error> {
    let Some(visit) = ticket.place.as_ref().and_then(|place| place.visit.as_ref()) else {
        return Ok(());
    };
    // At a check, it looks at what is linked now.
    let seen = serde_json::to_string(&check::items(connection, &ticket.id)?)?;
    connection.execute(
        "UPDATE workflow_chat_work
            SET visit = ?3, looked_at = ?4, run_id = NULL, result_input = NULL,
                result_receipt = NULL
          WHERE chat_id = ?1 AND ticket_id = ?2",
        params![chat, ticket.id, visit.id, seen],
    )?;
    Ok(())
}

pub(crate) fn guard_direct_move(scope: &Connection, ticket: &str) -> Result<(), Error> {
    if let Some(chat) = crate::chats::writer_chat(scope)?
        && work(scope, &chat)?.is_some_and(|work| work.ticket == ticket)
    {
        return Err(Error::ProjectStatus(
            "Give the step's result with ticketd work finish --outcome NAME --brief TEXT.".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod open_runs_tests;
