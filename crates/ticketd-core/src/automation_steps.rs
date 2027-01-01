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
fn status_word(status: Status, project_status: Option<&crate::ProjectStatusRef>) -> String {
    project_status.map_or_else(|| status.to_string(), |own| own.name.clone())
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
    fn ticket_text_fields(&self, reference: &str) -> Result<(String, String, String), Error> {
        let row: Option<(String, String, String, Option<crate::ProjectStatusRef>)> = self
            .connection
            .prepare_cached(&format!(
                "SELECT t.reference, t.title, t.status, {} FROM tickets t WHERE t.reference = ?1",
                statuses::ref_sql("t")
            ))?
            .query_row([reference], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .optional()?;
        let (reference, title, status, project_status) =
            row.ok_or_else(|| Error::NotFound(reference.to_owned()))?;
        Ok((
            reference,
            title,
            status_word(status.parse()?, project_status.as_ref()),
        ))
    }

    fn run_fields(&self, run: &AutomationRun) -> Result<Fields, Error> {
        let Some(ticket) = &run.ticket else {
            return Ok(Fields::default());
        };
        let (reference, title, status) = self.ticket_text_fields(&ticket.reference)?;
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
            status,
            reference,
            title,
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
            StepChange::SetTicketType { ticket_type } => self
                .change_ticket(
                    reference,
                    TicketPatch {
                        ticket_type: Some(Some(ticket_type.clone())),
                        editing_agent: Some(name.to_owned()),
                        ..TicketPatch::default()
                    },
                )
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
                let project: Option<String> = self
                    .connection
                    .prepare_cached("SELECT project_id FROM tickets WHERE reference = ?1")?
                    .query_row([reference], |row| row.get(0))
                    .optional()?
                    .ok_or_else(|| Error::NotFound(reference.to_owned()))?;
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
        let row = self
            .connection
            .prepare_cached(&format!(
                "SELECT t.id, t.status, t.project_id, {}, t.type_id FROM tickets t WHERE t.reference = ?1",
                statuses::ref_sql("t")
            ))?
            .query_row([&ticket.reference], |row| {
                let id: String = row.get(0)?;
                let status: String = row.get(1)?;
                let project: Option<String> = row.get(2)?;
                let project_status: Option<crate::ProjectStatusRef> = row.get(3)?;
                let ticket_type: Option<String> = row.get(4)?;
                Ok((id, status, project, project_status, ticket_type))
            })
            .optional()?;
        let (ticket_id, status_text, project_id, project_status, ticket_type) =
            row.ok_or_else(|| Error::NotFound(ticket.reference.clone()))?;
        let ticket_status: Status = status_text.parse()?;
        let tags: Option<std::collections::HashSet<String>> = if checks
            .iter()
            .any(|check| matches!(check, Check::Tag { .. }))
        {
            let mut stmt = self
                .connection
                .prepare_cached("SELECT tag_name FROM ticket_tags WHERE ticket_id = ?1")?;
            let mut found = stmt
                .query_map([&ticket_id], |row| row.get(0))?
                .collect::<Result<std::collections::HashSet<String>, _>>()?;
            if let Some(id) = ticket_type.as_ref() {
                found.extend(
                    crate::workflows::tag_conversion::aliases(&self.connection)?
                        .into_iter()
                        .filter_map(|(name, target)| (&target == id).then_some(name)),
                );
            }
            Some(found)
        } else {
            None
        };
        Ok(checks.iter().all(|check| match check {
            Check::Tag { tag, has } => tags.as_ref().is_some_and(|tags| tags.contains(tag)) == *has,
            // A check with nothing chosen passes nothing; such an If cannot be
            // switched on, so this is only what a definition from elsewhere gets.
            Check::Status {
                status,
                project_status: wanted_status,
                is,
            } => match wanted_status {
                Some(id) => (project_status.as_ref().map(|shown| &shown.id) == Some(id)) == *is,
                None => status.is_some_and(|status| (ticket_status == status) == *is),
            },
            Check::TicketType {
                ticket_type: wanted,
                is,
            } => wanted
                .as_ref()
                .is_some_and(|id| (ticket_type.as_ref() == Some(id)) == *is),
            Check::Project {
                project_id: wanted_project,
                is,
            } => wanted_project
                .as_ref()
                .is_some_and(|project| (project_id == *project) == *is),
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
        let recent: Option<(String, String, String, Option<crate::ProjectStatusRef>)> = self
            .connection
            .prepare_cached(&format!(
                "SELECT t.reference, t.title, t.status, {} FROM tickets t
                  WHERE t.trashed = 0 ORDER BY t.updated_at DESC, t.rowid DESC LIMIT 1",
                statuses::ref_sql("t")
            ))?
            .query_row([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .optional()?;
        let Some((reference, title, status, project_status)) = recent else {
            return Ok(None);
        };
        Ok(Some(resolve(
            text,
            &Fields {
                status: status_word(status.parse()?, project_status.as_ref()),
                reference,
                title,
                tag: tag.unwrap_or_default().to_owned(),
            },
        )))
    }
}
