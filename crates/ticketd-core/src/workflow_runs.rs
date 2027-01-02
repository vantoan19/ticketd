//! Person-driven workflow work stays bound to the visit that its Chat started on.

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::format::{ChangeToken::Moves, Table, named::Migration};
use crate::{Error, Ticket};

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
    connection.execute(
        "INSERT INTO workflow_chat_work(chat_id, ticket_id, visit) VALUES (?1, ?2, ?3)",
        params![chat, ticket.id, expected_visit],
    )?;
    Ok(())
}

pub(crate) struct BoundWork {
    pub(crate) ticket: String,
    pub(crate) visit: String,
    pub(crate) agent_id: String,
    pub(crate) agent_name: String,
    pub(crate) result_input: Option<String>,
    pub(crate) result_receipt: Option<String>,
}

pub(crate) fn work(connection: &Connection, chat: &str) -> Result<Option<BoundWork>, Error> {
    Ok(connection.query_row(
        "SELECT w.ticket_id, w.visit, s.agent_id, s.agent_name, w.result_input, w.result_receipt
         FROM workflow_chat_work w JOIN chat_ticket_starts s ON s.chat_id = w.chat_id
         WHERE w.chat_id = ?1",
        [chat],
        |row| Ok(BoundWork {
            ticket: row.get(0)?,
            visit: row.get(1)?,
            agent_id: row.get(2)?,
            agent_name: row.get(3)?,
            result_input: row.get(4)?,
            result_receipt: row.get(5)?,
        }),
    ).optional()?)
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
