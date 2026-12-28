//! What a run's Change ticket, Notify me and If steps do, for `automation_advance`,
//! which runs them as the run reaches them. A Change ticket step writes
//! as the Automation, so its change starts no Automation; text is stored with field
//! references and they are resolved here, when the step runs; an If reads the ticket
//! when it runs.

use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};

use crate::automation_runs::AutomationRun;
use crate::automations::{Check, NotifyTarget, Step, StepAction, StepChange};
use crate::events::{Acting, WorkspaceEventType};
use crate::{Error, Status, TicketPatch, Workspace, statuses};

/// What the field references in a step's text stand for when it runs.
#[derive(Default)]
struct Fields {
    reference: String,
    title: String,
    status: String,
    /// The tag of the event that started the run; empty when it was not about a tag.
    tag: String,
}

/// The ticket's status as a person reads it: its Project's name for it, else the kind.
fn status_word(ticket: &crate::Ticket) -> String {
    ticket
        .project_status
        .as_ref()
        .map_or_else(|| ticket.status.to_string(), |own| own.name.clone())
}

/// `text` with each field reference replaced by its value. Anything else in double
/// braces is not a reference and stays as written.
fn resolve(text: &str, fields: &Fields) -> String {
    [
        ("{{ticket.reference}}", &fields.reference),
        ("{{ticket.title}}", &fields.title),
        ("{{ticket.status}}", &fields.status),
        ("{{event.tag}}", &fields.tag),
    ]
    .iter()
    // Every reference at once: a title that holds "{{ticket.status}}" is not read again.
    .fold(vec![(text.to_owned(), false)], |parts, (name, value)| {
        parts
            .into_iter()
            .flat_map(|(part, resolved)| {
                if resolved {
                    return vec![(part, true)];
                }
                let mut pieces = Vec::new();
                for (index, piece) in part.split(name).enumerate() {
                    if index > 0 {
                        pieces.push(((*value).clone(), true));
                    }
                    pieces.push((piece.to_owned(), false));
                }
                pieces
            })
            .collect()
    })
    .into_iter()
    .map(|(part, _)| part)
    .collect()
}

/// A desktop notification a Notify me step asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationNotification {
    /// The Automation's name.
    pub title: String,
    /// The step's text with its fields filled in.
    pub body: String,
    /// What a click opens. A run without a ticket opens the run.
    pub opens: NotifyTarget,
    pub ticket_reference: Option<String>,
    pub automation_id: String,
    pub run_id: String,
}

impl Workspace {
    fn run_fields(&self, run: &AutomationRun) -> Result<Fields, Error> {
        let Some(ticket) = &run.ticket else {
            return Ok(Fields::default());
        };
        let ticket = self.show_ticket(&ticket.reference)?;
        let values = run.event.as_ref().and_then(|event| match event.kind {
            WorkspaceEventType::TicketTagAdded => event.current.as_ref(),
            WorkspaceEventType::TicketTagRemoved => event.previous.as_ref(),
            WorkspaceEventType::TicketCreated
            | WorkspaceEventType::TicketUpdated
            | WorkspaceEventType::TicketStatusChanged
            | WorkspaceEventType::ActivityCreated
            | WorkspaceEventType::TicketAssigned => None,
        });
        Ok(Fields {
            status: status_word(&ticket),
            reference: ticket.reference,
            title: ticket.title,
            tag: values
                .and_then(|values| values["tag"].as_str())
                .unwrap_or_default()
                .to_owned(),
        })
    }

    /// Makes the change of the Change ticket `step` of `run` to the run's ticket. The
    /// write is logged with actor `automation`, and one that carries attribution (a
    /// status, a posted update) is signed with the Automation's name. A change the
    /// Workspace refuses is the error.
    pub(crate) fn apply_change(&mut self, run: &AutomationRun, step: &Step) -> Result<(), Error> {
        let StepAction::ChangeTicket {
            change: Some(change),
            ..
        } = &step.action
        else {
            return Err(Error::AutomationRun(
                "the step has no change to make".into(),
            ));
        };
        let Some(ticket) = &run.ticket else {
            return Err(Error::AutomationRun("the run has no ticket".into()));
        };
        let (reference, name) = (ticket.reference.as_str(), run.definition.name.as_str());
        let own_actor = crate::events::actor(&self.connection)?;
        crate::events::set_actor(&self.connection, Some(Acting::Automation))?;
        let changed = match change {
            StepChange::AddTag { tag } => self.add_tag(reference, tag).map(drop),
            StepChange::RemoveTag { tag } => self.remove_tag(reference, tag).map(drop),
            StepChange::SetStatus {
                status,
                project_status,
            } => self
                .status_patch(reference, *status, project_status.as_deref())
                .and_then(|patch| {
                    self.change_ticket(
                        reference,
                        TicketPatch {
                            editing_agent: Some(name.to_owned()),
                            ..patch
                        },
                    )
                })
                .map(drop),
            StepChange::PostUpdate { text } => self
                .run_fields(run)
                .and_then(|fields| {
                    self.add_activity(reference, &resolve(text, &fields), Some(name))
                })
                .map(drop),
        };
        crate::events::set_actor(&self.connection, own_actor)?;
        changed
    }

    /// The change that gives a ticket a kind, or a Project's status. A status of
    /// another Project is followed as a move between Projects follows it.
    fn status_patch(
        &self,
        reference: &str,
        kind: Status,
        status: Option<&str>,
    ) -> Result<TicketPatch, Error> {
        let (kind, id) = match status {
            Some(id) => {
                let kind = statuses::kind_of(&self.connection, id)?.unwrap_or(kind);
                let project = self.show_ticket(reference)?.project_id;
                let carried =
                    statuses::carried(&self.connection, Some(id), project.as_deref(), kind)?;
                (kind, carried)
            }
            None => (kind, None),
        };
        Ok(match id {
            Some(id) => TicketPatch {
                project_status: Some(id),
                ..TicketPatch::default()
            },
            None => TicketPatch {
                status: Some(kind),
                ..TicketPatch::default()
            },
        })
    }

    /// Whether the run's ticket, as it is now, passes every check of the If `step`:
    /// Yes when it does, No otherwise.
    pub(crate) fn if_passes(&self, run: &AutomationRun, step: &Step) -> Result<bool, Error> {
        let StepAction::If { checks, .. } = &step.action else {
            return Err(Error::AutomationRun("the step is not an If".into()));
        };
        let Some(ticket) = &run.ticket else {
            return Err(Error::AutomationRun("the run has no ticket".into()));
        };
        let ticket = self.show_ticket(&ticket.reference)?;
        Ok(checks.iter().all(|check| match check {
            Check::Tag { tag, has } => ticket.tags.contains(tag) == *has,
            // A check with nothing chosen passes nothing; such an If cannot be
            // switched on, so this is only what a definition from elsewhere gets.
            Check::Status {
                status,
                project_status,
                is,
            } => match project_status {
                Some(id) => {
                    (ticket.project_status.as_ref().map(|shown| &shown.id) == Some(id)) == *is
                }
                None => status.is_some_and(|status| (ticket.status == status) == *is),
            },
            Check::Project { project_id, is } => project_id
                .as_ref()
                .is_some_and(|project| (ticket.project_id == *project) == *is),
        }))
    }

    /// The notification the Notify me `step` of `run` shows, with the fields in its
    /// text filled in from the ticket as it is now.
    pub(crate) fn notification(
        &self,
        run: &AutomationRun,
        step: &Step,
    ) -> Result<AutomationNotification, Error> {
        let StepAction::Notify { text, opens, .. } = &step.action else {
            return Err(Error::AutomationRun("the step notifies no one".into()));
        };
        Ok(AutomationNotification {
            title: run.definition.name.clone(),
            body: resolve(text, &self.run_fields(run)?),
            opens: if run.ticket.is_some() {
                *opens
            } else {
                NotifyTarget::Run
            },
            ticket_reference: run.ticket.as_ref().map(|ticket| ticket.reference.clone()),
            automation_id: run.automation_id.clone(),
            run_id: run.id.clone(),
        })
    }

    /// A step's text as it would read for the ticket changed most recently, with
    /// `tag` standing for the tag from the event. `None` while there is no ticket.
    /// For an Automation whose runs have no ticket (`has_ticket` false) it reads as
    /// such a run fills it in: every field empty.
    pub fn preview_automation_text(
        &self,
        text: &str,
        tag: Option<&str>,
        has_ticket: bool,
    ) -> Result<Option<String>, Error> {
        if !has_ticket {
            return Ok(Some(resolve(text, &Fields::default())));
        }
        let recent: Option<String> = self
            .connection
            .query_row(
                "SELECT reference FROM tickets WHERE trashed = 0 ORDER BY updated_at DESC, rowid DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        let Some(reference) = recent else {
            return Ok(None);
        };
        let ticket = self.show_ticket(&reference)?;
        Ok(Some(resolve(
            text,
            &Fields {
                status: status_word(&ticket),
                reference: ticket.reference,
                title: ticket.title,
                tag: tag.unwrap_or_default().to_owned(),
            },
        )))
    }
}
