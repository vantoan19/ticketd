//! What a Board, a list and a search read of Project statuses (ADR 0069): each Project's
//! columns, their counts, and the tickets that show one of them.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, params_from_iter, types::Value};
use serde::Serialize;

use crate::statuses::default_sql;
use crate::{Error, Status, StatusCounts, TicketFilter, TicketTagColor, Workspace};

/// One of a Project's own statuses, as a column shows it.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectStatusColumn {
    pub id: String,
    pub name: String,
    pub kind: Status,
    pub color: TicketTagColor,
    /// Whether naming only the kind lands here.
    pub default: bool,
}

/// The condition "has this kind, or shows one of these statuses", over `tickets t`. Each
/// status is read once here, so no ticket is looked up to find what it shows.
pub(crate) fn condition(
    connection: &Connection,
    status: Option<Status>,
    project_statuses: &[String],
) -> Result<(String, Vec<Value>), Error> {
    let mut any = Vec::new();
    let mut values: Vec<Value> = Vec::new();
    if let Some(status) = status {
        any.push("t.status = ?");
        values.push(status.to_string().into());
    }
    let mut read = connection.prepare_cached(&format!(
        "SELECT s.project_id, s.kind, s.id IS {} FROM project_statuses s
          WHERE s.id = ?1 AND s.trashed = 0",
        default_sql("s.project_id", "s.kind")
    ))?;
    for id in project_statuses {
        let found = read
            .query_row([id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, bool>(2)?,
                ))
            })
            .optional()?;
        let Some((project, kind, default)) = found else {
            continue;
        };
        // A ticket that names only its kind shows the kind's default.
        any.push(if default {
            "(t.status = ? AND t.project_id = ? AND (t.project_status_id = ? OR t.project_status_id IS NULL))"
        } else {
            "(t.status = ? AND t.project_id = ? AND t.project_status_id = ?)"
        });
        values.extend([kind.into(), project.into(), id.clone().into()]);
    }
    Ok(match any.as_slice() {
        [] => (" AND 0".into(), values),
        [one] => (format!(" AND {one}"), values),
        _ => (format!(" AND ({})", any.join(" OR ")), values),
    })
}

/// Mark the default status of each kind in a project's ordered list (`ORDER BY position, id`).
fn mark_defaults(statuses: &mut [ProjectStatusColumn]) {
    for kind in Status::ALL {
        if statuses
            .iter()
            .any(|status| status.kind == kind && status.default)
        {
            let mut seen = false;
            for status in statuses.iter_mut().filter(|status| status.kind == kind) {
                let keep = status.default && !seen;
                status.default = keep;
                seen |= keep;
            }
        } else if let Some(first) = statuses.iter_mut().find(|status| status.kind == kind) {
            first.default = true;
        }
    }
}

/// Every Project's own statuses in order, by Project.
fn columns(connection: &Connection) -> Result<BTreeMap<String, Vec<ProjectStatusColumn>>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT s.project_id, s.id, s.name, s.kind, s.color, s.is_default
           FROM project_statuses s WHERE s.trashed = 0 ORDER BY s.project_id, s.position, s.id",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, bool>(5)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut projects: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (project, id, name, kind, color, default) in rows {
        projects
            .entry(project)
            .or_default()
            .push(ProjectStatusColumn {
                id,
                name,
                kind: kind.parse()?,
                color: serde_json::from_value(color.into())?,
                default,
            });
    }
    for statuses in projects.values_mut() {
        mark_defaults(statuses);
    }
    Ok(projects)
}

fn columns_for_project(
    connection: &Connection,
    project_id: &str,
) -> Result<Option<Vec<ProjectStatusColumn>>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT s.id, s.name, s.kind, s.color, s.is_default
           FROM project_statuses s
          WHERE s.project_id = ?1 AND s.trashed = 0
          ORDER BY s.position, s.id",
    )?;
    let rows = statement
        .query_map([project_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, bool>(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    if rows.is_empty() {
        return Ok(None);
    }
    let mut statuses = rows
        .into_iter()
        .map(|(id, name, kind, color, default)| {
            Ok(ProjectStatusColumn {
                id,
                name,
                kind: kind.parse()?,
                color: serde_json::from_value(color.into())?,
                default,
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;
    mark_defaults(&mut statuses);
    Ok(Some(statuses))
}

impl Workspace {
    /// The statuses of every Project that has its own.
    pub fn project_status_columns(
        &self,
    ) -> Result<BTreeMap<String, Vec<ProjectStatusColumn>>, Error> {
        crate::read_scope::run(&self.connection, columns)
    }

    /// [`Workspace::count_tickets`], and when the filter names one Project that has its
    /// own statuses, how many of those tickets show each.
    pub fn count_board(
        &self,
        filter: &TicketFilter,
    ) -> Result<(StatusCounts, BTreeMap<String, u64>), Error> {
        self.read(|workspace| {
            let mut shown = BTreeMap::new();
            let own = match &filter.project {
                Some(project) => columns_for_project(&workspace.connection, project)?,
                None => None,
            };
            let Some(own) = own else {
                return Ok((workspace.count_tickets(filter)?, shown));
            };
            // One pass gives both the kinds' counts and the statuses'.
            let mut counts = StatusCounts::default();
            let (conditions, values) = workspace.filter_conditions(filter)?;
            let mut statement = workspace.connection.prepare_cached(&format!(
                "SELECT t.project_status_id, t.status, COUNT(*) FROM tickets t
                  WHERE t.trashed = 0{conditions} GROUP BY t.status, t.project_status_id"
            ))?;
            let rows = statement
                .query_map(params_from_iter(values), |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, u64>(2)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            for (id, kind, count) in rows {
                let kind: Status = kind.parse()?;
                counts.add(kind, count);
                let id = id.or_else(|| {
                    own.iter()
                        .find(|status| status.default && status.kind == kind)
                        .map(|status| status.id.clone())
                });
                if let Some(id) = id {
                    *shown.entry(id).or_default() += count;
                }
            }
            Ok((counts, shown))
        })
    }

    /// Narrow a filter to what `text` names: a kind covers all its statuses; any other
    /// name finds the statuses called that, in the filter's Project or in all of them.
    pub fn filter_status(&self, filter: &mut TicketFilter, text: &str) -> Result<(), Error> {
        if let Some(kind) = Status::parse_loose(text) {
            filter.status = Some(kind);
            return Ok(());
        }
        let own = self.project_status_columns()?;
        let in_reach = || {
            own.iter()
                .filter(|(project, _)| {
                    filter
                        .project
                        .as_ref()
                        .is_none_or(|wanted| wanted == *project)
                })
                .flat_map(|(_, statuses)| statuses)
        };
        let lower = text.trim().to_lowercase();
        let ids: Vec<String> = in_reach()
            .filter(|status| status.id == text || status.name.to_lowercase() == lower)
            .map(|status| status.id.clone())
            .collect();
        if ids.is_empty() {
            let mut choices: Vec<String> = Vec::new();
            let names = in_reach().map(|status| status.name.clone());
            for name in names.chain(Status::ALL.map(|kind| kind.to_string())) {
                if !choices
                    .iter()
                    .any(|choice| choice.to_lowercase() == name.to_lowercase())
                {
                    choices.push(name);
                }
            }
            return Err(Error::ProjectStatus(format!(
                "'{text}' is not a status; choose one of: {}",
                choices.join(", ")
            )));
        }
        filter.project_statuses = ids;
        Ok(())
    }
}
