//! A person's words about a Plan's result become work: a new ticket in the Plan, or a
//! Done one opened again. The ticket's move is the ordinary one, so an Agent starts
//! from it as from any other, and nothing here starts one (ADR 0102).

use rusqlite::params;
use serde::{Deserialize, Serialize};

use super::{Fact, members, refused};
use crate::ticket_change::{Mode, edit, last_status_change};
use crate::workflows::outcomes;
use crate::write_scope::{self, WriteScope};
use crate::{
    Error, Status, StepStarts, StepWho, Ticket, TicketPatch, Workspace, plans, read_ticket,
};

/// The longest title made of the person's words.
const TITLE: usize = 80;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PlanChangeTarget {
    /// A new ticket in the Plan, of this type or of none.
    New {
        #[serde(default)]
        ticket_type: Option<String>,
    },
    /// A Done ticket of the Plan, opened again.
    Reopen { reference: String },
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Where a request goes, read before it is sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlanChangeRoute {
    /// The step the ticket lands on.
    pub step: Option<String>,
    /// The Agent of that step.
    pub agent: Option<String>,
    pub starts_by_itself: bool,
}

/// How a reopened ticket stood, to put it back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Back {
    status: Status,
    step: Option<String>,
    visit: String,
    since: String,
    /// The update that holds the person's words.
    update: String,
}

fn title(words: &str) -> String {
    let line = words.lines().next().unwrap_or_default().trim();
    if line.chars().count() <= TITLE {
        return line.to_owned();
    }
    let cut: String = line.chars().take(TITLE - 1).collect();
    format!("{}…", cut.trim_end())
}

impl Workspace {
    /// Where a request with this target would go. Changes nothing.
    pub fn plan_change_route(
        &mut self,
        plan: &str,
        target: &PlanChangeTarget,
    ) -> Result<PlanChangeRoute, Error> {
        // Made and taken back, so the answer is the one the request itself gets.
        self.connection
            .execute_batch("SAVEPOINT plan_change_route")?;
        let route = self.route_inside(plan, target);
        self.connection
            .execute_batch("ROLLBACK TO plan_change_route; RELEASE plan_change_route")?;
        route
    }

    fn route_inside(
        &mut self,
        plan: &str,
        target: &PlanChangeTarget,
    ) -> Result<PlanChangeRoute, Error> {
        let (ticket, _) = self.move_for_change(plan, "Where does this go?", target)?;
        let Some(place) = ticket.place else {
            return Ok(PlanChangeRoute {
                step: ticket.project_status.map(|status| status.name),
                agent: None,
                starts_by_itself: false,
            });
        };
        let (agent, starts_by_itself) = match &place.step.who {
            Some(StepWho::Agent { agent, starts, .. }) => (
                crate::automation_agents::read_one(&self.connection, agent)
                    .ok()
                    .map(|agent| agent.settings.name),
                *starts == StepStarts::ByItself,
            ),
            _ => (None, false),
        };
        Ok(PlanChangeRoute {
            step: Some(place.step.name),
            agent,
            starts_by_itself,
        })
    }

    /// Makes or reopens the ticket, and says how it stood before.
    fn move_for_change(
        &mut self,
        plan: &str,
        words: &str,
        target: &PlanChangeTarget,
    ) -> Result<(Ticket, Option<Back>), Error> {
        let members = members(&self.connection, plan)?;
        match target {
            PlanChangeTarget::New { ticket_type } => {
                // The Project all its tickets share, if they share one.
                let mut projects = members.iter().map(|(ticket, _)| ticket.project_id.clone());
                let first = projects.next().flatten();
                let project =
                    first.filter(|first| projects.all(|project| project.as_ref() == Some(first)));
                let patch = TicketPatch {
                    ticket_type: ticket_type.clone().map(Some),
                    body: Some(words.to_owned()),
                    ..Default::default()
                };
                let ticket = self.create_ticket_with_patch(
                    &title(words),
                    project.as_deref(),
                    Some(plan),
                    patch,
                )?;
                Ok((ticket, None))
            }
            PlanChangeTarget::Reopen { reference } => {
                let Some((ticket, _)) = members
                    .into_iter()
                    .find(|(ticket, _)| &ticket.reference == reference)
                else {
                    return Err(refused(&format!("{reference} is not in this Plan")));
                };
                if ticket.status != Status::Done {
                    return Err(refused(&format!("{reference} is not Done")));
                }
                let visit = outcomes::visit(&self.connection, &ticket)?;
                let step = ticket
                    .project_status
                    .as_ref()
                    .map(|status| status.id.clone());
                let reopened = self.change_ticket(
                    reference,
                    TicketPatch {
                        status: Some(Status::InProgress),
                        ..Default::default()
                    },
                )?;
                let update = self.add_activity(reference, words, None)?;
                Ok((
                    reopened,
                    Some(Back {
                        status: ticket.status,
                        step,
                        visit: visit.id,
                        since: visit.since,
                        update: update.id,
                    }),
                ))
            }
        }
    }

    pub(super) fn ask_for_change(
        &mut self,
        plan: &str,
        report: String,
        words: &str,
        target: PlanChangeTarget,
    ) -> Result<Fact, Error> {
        let words = words.trim();
        if words.is_empty() {
            return Err(refused("say what should change"));
        }
        plans::ensure_active(&self.connection, plan)?;
        let (ticket, back) = self.move_for_change(plan, words, &target)?;
        Ok(Fact::Asked {
            report,
            words: words.to_owned(),
            ticket: ticket.id,
            reference: ticket.reference,
            back,
        })
    }

    /// One Undo of a request: the new ticket goes to the Trash, a reopened one back to
    /// the visit it was in. Neither starts an Agent; leaving the step stops one.
    pub(super) fn take_back_change(
        &mut self,
        reference: &str,
        back: Option<&Back>,
    ) -> Result<(), Error> {
        let ticket = read_ticket(&self.connection, reference)?;
        let Some(back) = back else {
            self.set_trashed(reference, true, None)?;
            return Ok(());
        };
        if ticket.status == back.status {
            return Err(Error::TicketChanged(reference.to_owned()));
        }
        write_scope::run(&self.connection, |scope| {
            let scope: &WriteScope<'_> = scope;
            edit(
                scope,
                reference,
                &TicketPatch {
                    status: Some(back.status),
                    project_status: back.step.clone(),
                    ..Default::default()
                },
                Mode::UndoDecision,
            )?;
            if let Some(number) = last_status_change(scope, &ticket.id)? {
                scope.execute(
                    "INSERT INTO workflow_visit_details(number, visit_id, since) VALUES (?1, ?2, ?3)",
                    params![number, back.visit, back.since],
                )?;
            }
            crate::activities::delete(scope, &ticket.id, &back.update)?;
            crate::inbox::remove_activity_entries(scope, &ticket.id, &back.update)?;
            Ok(())
        })
    }
}
