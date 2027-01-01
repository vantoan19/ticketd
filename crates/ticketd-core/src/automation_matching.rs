//! Whether a Workspace event starts an Automation. No SQL: the caller reads the
//! ticket's facts and hands them in.

use serde_json::Value;

use crate::Status;
use crate::automations::{Condition, Trigger};
use crate::events::{WorkspaceActor, WorkspaceEvent, WorkspaceEventType};

/// The `source` of a ticket that no external tracker owns.
pub(crate) const LOCAL_SOURCE: &str = "local";

/// What the conditions test, read from the ticket as it is when the event is matched.
pub(crate) struct TicketFacts {
    pub project_id: Option<String>,
    pub ticket_type: Option<String>,
    /// The provider that owns the ticket ("github"), or `LOCAL_SOURCE`.
    pub source: String,
    pub tags: Vec<String>,
}

pub(crate) fn event_kind(trigger: Option<&Trigger>) -> Option<WorkspaceEventType> {
    match trigger? {
        Trigger::TicketCreated => Some(WorkspaceEventType::TicketCreated),
        Trigger::TicketUpdated | Trigger::TicketTypeChanged { .. } => {
            Some(WorkspaceEventType::TicketUpdated)
        }
        Trigger::StatusChanged { .. } => Some(WorkspaceEventType::TicketStatusChanged),
        Trigger::TagAdded { .. } => Some(WorkspaceEventType::TicketTagAdded),
        Trigger::TagRemoved { .. } => Some(WorkspaceEventType::TicketTagRemoved),
        Trigger::ActivityCreated => Some(WorkspaceEventType::ActivityCreated),
        Trigger::AgentAssigned => Some(WorkspaceEventType::TicketAssigned),
        Trigger::Schedule { .. } | Trigger::ByHand => None,
    }
}

fn status_str(status: Status) -> &'static str {
    match status {
        Status::Todo => "Todo",
        Status::InProgress => "In progress",
        Status::InReview => "In review",
        Status::Done => "Done",
        Status::Canceled => "Canceled",
        Status::Duplicate => "Duplicate",
    }
}

/// An Automation's own changes never start an Automation, which is what keeps
/// Automations from looping. Neither does a change Workspace sync applied from
/// another desktop: the actor is not synchronized, so it could be an Automation's
/// there, and the other desktop has already reacted to it. A change a ticket
/// source brought in counts like one made here.
pub(crate) fn matches_trigger(
    trigger: Option<&Trigger>,
    event: &WorkspaceEvent,
    alias: Option<&str>,
) -> bool {
    match event.actor {
        WorkspaceActor::Automation
        | WorkspaceActor::WorkspaceSync
        | WorkspaceActor::StatusSetup => return false,
        WorkspaceActor::Person | WorkspaceActor::Sync => {}
    }
    let was = |field: &str| changed(&event.previous, field);
    let now = |field: &str| changed(&event.current, field);
    if let Some(alias) = alias
        && event.kind == WorkspaceEventType::TicketUpdated
        && was("ticket_type") != now("ticket_type")
    {
        return match trigger {
            Some(Trigger::TagAdded { .. }) => {
                now("ticket_type").and_then(Value::as_str) == Some(alias)
            }
            Some(Trigger::TagRemoved { .. }) => {
                was("ticket_type").and_then(Value::as_str) == Some(alias)
            }
            _ => false,
        };
    }
    if event_kind(trigger) != Some(event.kind) {
        return false;
    }
    match trigger {
        Some(Trigger::TicketCreated | Trigger::TicketUpdated | Trigger::ActivityCreated) => true,
        Some(Trigger::StatusChanged {
            to,
            from,
            to_project_status,
            from_project_status,
        }) => {
            let reached = match to_project_status {
                // A change of the status's own kind leaves the ticket in it.
                Some(id) => {
                    was("project_status") != now("project_status")
                        && now("project_status").and_then(Value::as_str) == Some(id.as_str())
                }
                // A move within a kind does not start what waits for the kind.
                None => {
                    was("status") != now("status")
                        && to.is_some_and(|to| {
                            now("status").and_then(Value::as_str) == Some(status_str(to))
                        })
                }
            };
            reached
                && match from_project_status {
                    Some(id) => was("project_status").and_then(Value::as_str) == Some(id.as_str()),
                    None => from.is_none_or(|from| {
                        was("status").and_then(Value::as_str) == Some(status_str(from))
                    }),
                }
        }
        Some(Trigger::TicketTypeChanged { to }) => {
            was("ticket_type") != now("ticket_type")
                && to
                    .as_deref()
                    .is_some_and(|id| now("ticket_type").and_then(Value::as_str) == Some(id))
        }
        // Clearing the Agent assigns none.
        Some(Trigger::AgentAssigned) => now("assigned_agent").is_some_and(|agent| !agent.is_null()),
        Some(Trigger::TagAdded { tag }) => now("tag").and_then(Value::as_str) == Some(tag.as_str()),
        Some(Trigger::TagRemoved { tag }) => {
            was("tag").and_then(Value::as_str) == Some(tag.as_str())
        }
        Some(Trigger::Schedule { .. } | Trigger::ByHand) | None => false,
    }
}

impl TicketFacts {
    pub(crate) fn satisfies(&self, conditions: &[Condition]) -> bool {
        conditions.iter().all(|condition| match condition {
            Condition::Project { any_of } => self
                .project_id
                .as_ref()
                .is_some_and(|project| any_of.contains(project)),
            Condition::TicketType { any_of } => self
                .ticket_type
                .as_ref()
                .is_some_and(|id| any_of.contains(id)),
            Condition::Source { any_of } => any_of.contains(&self.source),
            Condition::Tag { tag, has } => self.tags.contains(tag) == *has,
        })
    }
}

/// One field of an event's previous or current values.
fn changed<'a>(values: &'a Option<Value>, field: &str) -> Option<&'a Value> {
    values.as_ref().and_then(|values| values.get(field))
}
