//! What else a reviewed move of tickets does, said before the person confirms it. Only
//! what is true whichever status they choose.

use super::placement::{Move, changes_status};
use super::*;
use crate::{Ticket, fields};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoppedAgent {
    pub agent: String,
    pub ticket: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveNotes {
    /// Agents at work on this computer that the move stops.
    pub stops: Vec<StoppedAgent>,
    /// Tickets that stay at the status they are at.
    pub keeps: u32,
    /// Fields a ticket's type asked for and no longer does. Their values stay.
    pub dropped_fields: Vec<String>,
    pub added_fields: Vec<String>,
}

pub(super) fn read(
    connection: &Connection,
    planned: &[(Ticket, Option<Move>)],
    mappings: &[MappingGroup],
) -> Result<MoveNotes, Error> {
    let mut notes = MoveNotes::default();
    // The statuses each ticket that moves may arrive at, by ticket ID.
    let mut leaving = BTreeMap::new();
    let mut catalogs = BTreeMap::new();
    for (ticket, moved) in planned {
        let Some((moved, from)) = moved
            .as_ref()
            .and_then(|moved| Some((moved, moved.before.position.as_ref()?)))
        else {
            notes.keeps += 1;
            continue;
        };
        let arrivals: Vec<_> = match moved
            .group
            .as_ref()
            .and_then(|key| mappings.iter().find(|group| &group.key == key))
        {
            Some(group) => group
                .choices
                .iter()
                .map(|choice| {
                    let step = (!choice.id.starts_with("builtin-")).then(|| choice.id.clone());
                    (choice.kind, step)
                })
                .collect(),
            None => vec![(moved.destination.kind, moved.destination.step.clone())],
        };
        let changes = arrivals
            .iter()
            .filter(|(kind, step)| {
                changes_status(from, *kind, step.as_deref(), moved.source_status.as_deref())
            })
            .count();
        if changes == 0 {
            notes.keeps += 1;
        } else if changes == arrivals.len() {
            leaving.insert(ticket.id.as_str(), (ticket, arrivals));
        }

        for project in [&from.project, &moved.destination.project] {
            if !catalogs.contains_key(project) {
                let fields = fields::asked_by_types(connection, project.as_deref())?;
                catalogs.insert(project.clone(), fields);
            }
        }
        let asked = |project: &Option<String>, type_id: &Option<String>| {
            catalogs
                .get(project)
                .into_iter()
                .flatten()
                .filter(|field| {
                    field.types.is_empty()
                        || field.types.iter().any(|name| {
                            type_id.as_ref() == Some(name) || ticket.tags.contains(name)
                        })
                })
                .map(|field| (field.id.as_str(), field.name.as_str()))
                .collect::<Vec<_>>()
        };
        let before = asked(&from.project, &from.type_id);
        let after = asked(&moved.destination.project, &moved.destination.type_id);
        for (names, these, those) in [
            (&mut notes.dropped_fields, &before, &after),
            (&mut notes.added_fields, &after, &before),
        ] {
            for (id, name) in these {
                if !those.iter().any(|(other, _)| other == id)
                    && !names.iter().any(|known| known == name)
                {
                    names.push((*name).to_owned());
                }
            }
        }
    }

    let ids = serde_json::to_string(&leaving.keys().collect::<Vec<_>>())?;
    let running = connection
        .prepare_cached(
            "SELECT r.ticket_id, r.step_id, r.owner_name FROM json_each(?1) j
               JOIN automation_runs r ON r.ticket_id = j.value
              WHERE r.status = 'running' AND r.outcome IS NULL
                AND r.step_id IS NOT NULL AND r.plan_id IS NULL
              ORDER BY r.rowid",
        )?
        .query_map([ids], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (ticket, at, agent) in running {
        let Some((ticket, arrivals)) = leaving.get(ticket.as_str()) else {
            continue;
        };
        // The work goes on at the same step, and at a step for whoever has the ticket.
        let mut goes_on = false;
        for step in arrivals.iter().filter_map(|(_, step)| step.as_deref()) {
            goes_on |= step == at || for_the_holder(connection, step)?;
        }
        if !goes_on {
            notes.stops.push(StoppedAgent {
                agent,
                ticket: ticket.reference.clone(),
            });
        }
    }
    Ok(notes)
}

fn for_the_holder(connection: &Connection, step: &str) -> Result<bool, Error> {
    let who: Option<String> = connection
        .prepare_cached("SELECT who FROM workflow_steps WHERE status_id = ?1")?
        .query_row([step], |row| row.get(0))
        .optional()?
        .flatten();
    Ok(definitions::read_who(who)? == Some(StepWho::Holder))
}
