//! What a Board, a list and a search read of Project statuses (ADR 0069): each Project's
//! columns, their counts, and the tickets that show one of them.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, params_from_iter, types::Value};
use serde::{Deserialize, Serialize};

use crate::statuses::{
    default_sql, owner_of, owner_sql, owner_sql_for_type, project_source, source_mode,
};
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

/// Which status set a Project uses.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectStatusSource {
    Workspace,
    Private,
    BuiltIn,
}

/// Private Board columns and the status source of every Project.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectStatusCatalog {
    pub project_sources: BTreeMap<String, ProjectStatusSource>,
    pub project_statuses: BTreeMap<String, Vec<ProjectStatusColumn>>,
    /// Inactive private definitions can still be named by existing Automations.
    pub retained_status_names: BTreeMap<String, BTreeMap<String, String>>,
}

/// Which workflow provides the groups and columns for a ticket view.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BoardStatusScope {
    Workspace,
    Project,
    Kinds,
}

/// The effective status definitions of a Board or grouped list.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BoardStatusLayout {
    pub scope: BoardStatusScope,
    pub columns: Vec<ProjectStatusColumn>,
}

/// Counts and the layout they describe, read in a single snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BoardStatusSummary {
    pub counts: StatusCounts,
    pub project_statuses: BTreeMap<String, u64>,
    pub unmapped_statuses: StatusCounts,
    pub layout: BoardStatusLayout,
}

fn board_scope(connection: &Connection, filter: &TicketFilter) -> Result<BoardStatusScope, Error> {
    if filter.unlinked || filter.workspace_status_scope {
        return Ok(BoardStatusScope::Workspace);
    }
    if let Some(project) = &filter.project {
        return Ok(match project_source(connection, project)? {
            ProjectStatusSource::Workspace => BoardStatusScope::Workspace,
            ProjectStatusSource::Private => BoardStatusScope::Project,
            ProjectStatusSource::BuiltIn => BoardStatusScope::Kinds,
        });
    }
    let mixed: bool = if let Some(plan) = &filter.plan {
        crate::plans::get(connection, plan)?;
        connection
            .prepare_cached(&format!(
                "SELECT EXISTS ({})",
                plan_outside_workspace_projects_sql()
            ))?
            .query_row([plan], |row| row.get(0))?
    } else {
        has_outside_workspace_projects(connection, false)?
    };
    Ok(if mixed {
        BoardStatusScope::Kinds
    } else {
        BoardStatusScope::Workspace
    })
}

fn effective_board_scope(
    workspace: &Workspace,
    connection: &Connection,
    filter: &TicketFilter,
) -> Result<(BoardStatusScope, Option<String>), Error> {
    let scope = board_scope(connection, filter)?;
    let tags_selected =
        !filter.tags.is_empty() || !filter.tag_ids.is_empty() || !filter.tag_groups.is_empty();
    if filter.project.is_some()
        || filter.unlinked
        || filter.workspace_status_scope
        || !tags_selected
    {
        let project = (scope == BoardStatusScope::Project)
            .then(|| filter.project.clone())
            .flatten();
        return Ok((scope, project));
    }

    // Column ownership follows the Plan and tags, independently of page and status.
    let tagged = TicketFilter {
        plan: filter.plan.clone(),
        tags: filter.tags.clone(),
        tag_ids: filter.tag_ids.clone(),
        tag_groups: filter.tag_groups.clone(),
        ..Default::default()
    };
    let (conditions, values) = workspace.filter_conditions(&tagged)?;
    let owners = connection
        .prepare_cached(&format!(
            "SELECT DISTINCT {} FROM tickets t WHERE t.trashed = 0{conditions} LIMIT 2",
            owner_sql("t.project_id")
        ))?
        .query_map(params_from_iter(values), |row| {
            row.get::<_, Option<String>>(0)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(match owners.as_slice() {
        [] | [None] => (BoardStatusScope::Workspace, None),
        [Some(owner)] if owner != "\0" => (BoardStatusScope::Project, Some(owner.clone())),
        _ => (BoardStatusScope::Kinds, None),
    })
}

pub(crate) fn board_layout(
    workspace: &Workspace,
    connection: &Connection,
    filter: &TicketFilter,
) -> Result<BoardStatusLayout, Error> {
    let (scope, owner) = effective_board_scope(workspace, connection, filter)?;
    if scope == BoardStatusScope::Kinds {
        return Ok(BoardStatusLayout {
            scope,
            columns: Vec::new(),
        });
    }
    let owner = owner.as_deref();
    let columns = columns(connection, ColumnScope::Owner(owner))?
        .remove(&owner.map(str::to_owned))
        .unwrap_or_default();
    Ok(BoardStatusLayout { scope, columns })
}

fn outside_workspace_projects_sql() -> &'static str {
    "SELECT p.id FROM projects p \
      WHERE (p.status_source IN ('private', 'built_in') \
         OR (p.status_source IS NULL AND EXISTS (SELECT 1 FROM project_statuses ps_owner \
              WHERE ps_owner.project_id = p.id AND ps_owner.trashed = 0)))"
}

pub(crate) fn outside_workspace_project_ids(connection: &Connection) -> Result<Vec<String>, Error> {
    let mut statement = connection.prepare_cached(outside_workspace_projects_sql())?;
    Ok(statement
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

/// Snapshot-scoped predicate equivalent to `owner_sql("{alias}.project_id") IS {owner_project_id}`.
pub(crate) fn owner_filter_sql(
    connection: &Connection,
    owner_project_id: Option<&str>,
    alias: &str,
    values: &mut Vec<Value>,
) -> Result<String, Error> {
    if connection.is_autocommit() {
        values.push(owner_project_id.map_or(Value::Null, |id| Value::from(id.to_owned())));
        return Ok(format!(
            "{} IS ?",
            owner_sql_for_type(&format!("{alias}.project_id"), &format!("{alias}.type_id"))
        ));
    }
    match owner_project_id {
        Some(pid) => {
            if owner_of(connection, Some(pid))?.as_deref() == Some(pid) {
                values.push(pid.to_owned().into());
                Ok(format!("{alias}.project_id = ?"))
            } else {
                let is_workflow: bool = connection
                    .prepare_cached(
                        "SELECT EXISTS(SELECT 1 FROM workflows WHERE id = ?1 AND trashed = 0)",
                    )?
                    .query_row([pid], |row| row.get(0))?;
                if !is_workflow {
                    return Ok("0".into());
                }
                let project = workspace_project_filter(connection, alias, values)?;
                values.push(pid.to_owned().into());
                Ok(format!(
                    "({project} AND {alias}.type_id IN (
                        SELECT id FROM ticket_types WHERE workflow_id = ? AND trashed = 0
                    ))"
                ))
            }
        }
        None => {
            let project = workspace_project_filter(connection, alias, values)?;
            Ok(format!(
                "({project} AND ({alias}.type_id IS NULL OR {alias}.type_id NOT IN (
                     SELECT tt.id FROM ticket_types tt JOIN workflows w ON w.id = tt.workflow_id
                     WHERE tt.trashed = 0 AND w.trashed = 0 AND EXISTS (
                         SELECT 1 FROM project_statuses s WHERE s.project_id = w.id AND s.trashed = 0
                     )
                )))"
            ))
        }
    }
}

fn workspace_project_filter(
    connection: &Connection,
    alias: &str,
    values: &mut Vec<Value>,
) -> Result<String, Error> {
    let outside = outside_workspace_project_ids(connection)?;
    Ok(match outside.as_slice() {
        [] => "1".to_owned(),
        [only] => {
            values.push(only.clone().into());
            format!("({alias}.project_id IS NULL OR {alias}.project_id <> ?)")
        }
        _ => {
            values.push(serde_json::to_string(&outside)?.into());
            format!(
                "({alias}.project_id IS NULL OR {alias}.project_id NOT IN (SELECT value FROM json_each(?)))"
            )
        }
    })
}

fn plan_outside_workspace_projects_sql() -> String {
    format!(
        "SELECT 1 FROM (
            SELECT DISTINCT project_id FROM tickets
             WHERE plan_id = ? AND trashed = 0 AND project_id IS NOT NULL
         ) p WHERE {} IS NOT NULL",
        owner_sql("p.project_id")
    )
}

fn has_outside_workspace_projects(
    connection: &Connection,
    include_archived: bool,
) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(&format!(
            "SELECT EXISTS ({} AND (?1 OR p.archived = 0))",
            outside_workspace_projects_sql()
        ))?
        .query_row([include_archived], |row| row.get(0))?)
}

// Evaluate non-Workspace owners once per query. All tickets can still show
// archived Project tickets outside the workflow given to the view's active Projects.
fn outside_workspace_sql() -> String {
    format!(
        "COALESCE(t.project_id IN ({}), 0)",
        outside_workspace_projects_sql()
    )
}

pub(crate) fn workspace_scope_condition(connection: &Connection) -> Result<String, Error> {
    // With no Project to exclude, counts can stay on the covering status index.
    // Only omit the predicate when the check and the result query share a snapshot.
    if !connection.is_autocommit() && !has_outside_workspace_projects(connection, true)? {
        return Ok(String::new());
    }
    Ok(format!(" AND NOT {}", outside_workspace_sql()))
}

fn unmapped_condition(
    workspace: &Workspace,
    connection: &Connection,
    filter: &TicketFilter,
    kind: Status,
) -> Result<String, Error> {
    let (scope, owner) = effective_board_scope(workspace, connection, filter)?;
    let applies = match scope {
        BoardStatusScope::Workspace => outside_workspace_sql(),
        BoardStatusScope::Project => "0".to_owned(),
        BoardStatusScope::Kinds => return Ok(String::new()),
    };
    let named: bool = connection
        .prepare_cached(&format!("SELECT {} IS NOT NULL", default_sql("?1", "?2")))?
        .query_row((owner, kind.to_string()), |row| row.get(0))?;
    Ok(if named {
        format!(" AND {applies}")
    } else {
        String::new()
    })
}

/// Rank tickets by their view's pre-resolved workflow columns using an inline `CASE`.
pub(crate) fn workflow_order_sql(
    connection: &Connection,
    filter: &TicketFilter,
    layout: &BoardStatusLayout,
    inside_kind: &str,
    values: &mut Vec<Value>,
) -> Result<String, Error> {
    let kind_order = Status::workflow_order_sql("t.status");
    let mut explicit_arms = String::new();
    let mut default_arms = String::new();
    for (index, column) in layout.columns.iter().enumerate() {
        let rank = index + 1;
        explicit_arms.push_str(&format!(" WHEN ? THEN {rank}"));
        values.push(column.id.clone().into());
        if column.default {
            default_arms.push_str(&format!(" WHEN '{}' THEN {rank}", column.kind));
        }
    }
    let eligible = if layout.scope == BoardStatusScope::Workspace
        && filter.project.is_none()
        && !filter.unlinked
        && filter.plan.is_none()
        && !filter.workspace_status_scope
    {
        let outside = outside_workspace_project_ids(connection)?;
        match outside.as_slice() {
            [] => String::new(),
            [only] => {
                values.push(only.clone().into());
                " WHEN t.project_id = ? THEN NULL".to_owned()
            }
            _ => {
                values.push(serde_json::to_string(&outside)?.into());
                " WHEN t.project_id IN (SELECT value FROM json_each(?)) THEN NULL".to_owned()
            }
        }
    } else {
        String::new()
    };
    let default_case = if default_arms.is_empty() {
        "NULL".to_owned()
    } else {
        format!("CASE t.status{default_arms} END")
    };
    Ok(format!(
        " ORDER BY {kind_order}, (CASE WHEN t.project_status_id IS NOT NULL THEN (CASE t.project_status_id{explicit_arms} END){eligible} ELSE ({default_case}) END) NULLS LAST, {inside_kind}"
    ))
}

/// The condition "has this kind, or shows one of these statuses", over `tickets t`. Each
/// status is read once here, so no ticket is looked up to find what it shows.
pub(crate) fn condition(
    workspace: &Workspace,
    connection: &Connection,
    filter: &TicketFilter,
) -> Result<(String, Vec<Value>), Error> {
    let mut any = Vec::new();
    let mut values: Vec<Value> = Vec::new();
    if let Some(status) = filter.status {
        let unmapped = if filter.board_unmapped_status {
            unmapped_condition(workspace, connection, filter, status)?
        } else {
            String::new()
        };
        any.push(format!("(t.status = ?{unmapped})"));
        values.push(status.to_string().into());
    }
    let mut read = connection.prepare_cached(&format!(
        "SELECT s.project_id, s.kind, s.id IS {} FROM project_statuses s
          WHERE s.id = ?1 AND s.trashed = 0",
        default_sql("s.project_id", "s.kind")
    ))?;
    for id in &filter.project_statuses {
        let found = read
            .query_row([id], |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, bool>(2)?,
                ))
            })
            .optional()?;
        let Some((project, kind, default)) = found else {
            continue;
        };
        // A ticket that names only its kind shows the kind's default.
        values.push(kind.into());
        let scope = owner_filter_sql(connection, project.as_deref(), "t", &mut values)?;
        values.push(id.clone().into());
        let stored = if default {
            "(t.project_status_id = ? OR t.project_status_id IS NULL)"
        } else {
            "t.project_status_id = ?"
        };
        any.push(format!("(t.status = ? AND {scope} AND {stored})"));
    }
    Ok(match any.as_slice() {
        [] => (" AND 0".into(), values),
        [one] => (format!(" AND {one}"), values),
        _ => (format!(" AND ({})", any.join(" OR ")), values),
    })
}

/// Mark the default status of each kind in an owner's ordered list (`ORDER BY position, id`).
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

enum ColumnScope<'a> {
    All,
    Projects,
    Owner(Option<&'a str>),
}

/// Named status columns in order, by owner. A NULL owner is the Workspace.
fn columns(
    connection: &Connection,
    scope: ColumnScope<'_>,
) -> Result<BTreeMap<Option<String>, Vec<ProjectStatusColumn>>, Error> {
    let (scope, owner) = match scope {
        ColumnScope::All => ("", None),
        ColumnScope::Projects => (" AND s.project_id IS NOT NULL", None),
        ColumnScope::Owner(owner) => (" AND s.project_id IS ?1", Some(owner)),
    };
    let mut statement = connection.prepare_cached(&format!(
        "SELECT s.project_id, s.id, s.name, s.kind, s.color, s.is_default
           FROM project_statuses s WHERE s.trashed = 0{scope} ORDER BY s.project_id, s.position, s.id"
    ))?;
    let rows = statement
        .query_map(params_from_iter(owner), |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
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

impl Workspace {
    /// Read private definitions once and report the source of every Project, including archived ones.
    pub fn project_status_catalog(&self) -> Result<ProjectStatusCatalog, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let mut definitions = columns(connection, ColumnScope::Projects)?;
            let mut project_sources = BTreeMap::new();
            let mut project_statuses = BTreeMap::new();
            let mut retained_status_names = BTreeMap::new();
            let mut statement =
                connection.prepare_cached("SELECT id, status_source FROM projects")?;
            for project in statement.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
            })? {
                let (id, mode) = project?;
                let statuses = definitions.remove(&Some(id.clone())).unwrap_or_default();
                let source = source_mode(mode.as_deref(), !statuses.is_empty())?;
                if source == ProjectStatusSource::Private && !statuses.is_empty() {
                    project_statuses.insert(id.clone(), statuses);
                } else if !statuses.is_empty() {
                    retained_status_names.insert(
                        id.clone(),
                        statuses.into_iter().map(|s| (s.id, s.name)).collect(),
                    );
                }
                project_sources.insert(id, source);
            }
            Ok(ProjectStatusCatalog {
                project_sources,
                project_statuses,
                retained_status_names,
            })
        })
    }

    /// The status source for a single Project.
    pub fn project_status_source(&self, project: &str) -> Result<ProjectStatusSource, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            project_source(connection, project)
        })
    }

    /// The statuses of every Project that has its own.
    pub fn project_status_columns(
        &self,
    ) -> Result<BTreeMap<String, Vec<ProjectStatusColumn>>, Error> {
        Ok(self.project_status_catalog()?.project_statuses)
    }

    /// The Workspace's named statuses, in Board column order.
    pub fn workspace_status_columns(&self) -> Result<Vec<ProjectStatusColumn>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            Ok(columns(connection, ColumnScope::Owner(None))?
                .remove(&None)
                .unwrap_or_default())
        })
    }

    /// Status groups for the Project, Plan and tag scope, independent of its page.
    pub fn board_status_layout(&self, filter: &TicketFilter) -> Result<BoardStatusLayout, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            board_layout(self, connection, filter)
        })
    }

    /// The kind counts and exact named counts for the entire filtered result.
    pub fn count_board(
        &self,
        filter: &TicketFilter,
    ) -> Result<(StatusCounts, BTreeMap<String, u64>), Error> {
        let summary = self.count_board_with_layout(filter)?;
        Ok((summary.counts, summary.project_statuses))
    }

    /// Read the counts and their effective status layout together.
    pub fn count_board_with_layout(
        &self,
        filter: &TicketFilter,
    ) -> Result<BoardStatusSummary, Error> {
        self.read(|workspace| {
            let layout = board_layout(workspace, &workspace.connection, filter)?;
            let mut project_statuses = BTreeMap::new();
            if layout.columns.is_empty() {
                let counts = workspace.count_tickets(filter)?;
                return Ok(BoardStatusSummary {
                    counts,
                    project_statuses,
                    unmapped_statuses: counts,
                    layout,
                });
            }
            let mut counts = StatusCounts::default();
            let mut unmapped_statuses = StatusCounts::default();
            let (conditions, mut values) = workspace.filter_conditions(filter)?;
            let outside = if layout.scope == BoardStatusScope::Workspace
                && filter.project.is_none()
                && !filter.unlinked
                && filter.plan.is_none()
                && !filter.workspace_status_scope
            {
                outside_workspace_project_ids(&workspace.connection)?
            } else {
                Vec::new()
            };
            let (no_default, group_by) = match outside.as_slice() {
                [] => ("0".to_owned(), "t.status, t.project_status_id"),
                [only] => {
                    values.insert(0, only.clone().into());
                    (
                        "t.project_status_id IS NULL AND COALESCE(t.project_id = ?, 0)".to_owned(),
                        "t.status, t.project_status_id, no_default",
                    )
                }
                _ => {
                    values.insert(0, serde_json::to_string(&outside)?.into());
                    (
                        "t.project_status_id IS NULL AND COALESCE(t.project_id IN (SELECT value FROM json_each(?)), 0)".to_owned(),
                        "t.status, t.project_status_id, no_default",
                    )
                }
            };
            // Group stored pairs before turning implicit statuses into their defaults.
            let mut statement = workspace.connection.prepare_cached(&format!(
                "SELECT t.project_status_id, t.status, COUNT(*), ({no_default}) AS no_default
                   FROM tickets t WHERE t.trashed = 0{conditions}
                   GROUP BY {group_by}"
            ))?;
            let rows = statement.query_map(params_from_iter(values), |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, u64>(2)?,
                    row.get::<_, bool>(3)?,
                ))
            })?;
            let by_id: BTreeMap<_, _> = layout
                .columns
                .iter()
                .map(|column| (column.id.as_str(), column.kind))
                .collect();
            for row in rows {
                let (id, kind, count, no_default) = row?;
                let kind: Status = kind.parse()?;
                counts.add(kind, count);
                let status = match id.as_deref() {
                    Some(id) => (by_id.get(id) == Some(&kind)).then_some(id),
                    None if !no_default => layout
                        .columns
                        .iter()
                        .find(|status| status.default && status.kind == kind)
                        .map(|status| status.id.as_str()),
                    None => None,
                };
                if let Some(id) = status {
                    *project_statuses.entry(id.to_owned()).or_default() += count;
                } else {
                    unmapped_statuses.add(kind, count);
                }
            }
            Ok(BoardStatusSummary {
                counts,
                project_statuses,
                unmapped_statuses,
                layout,
            })
        })
    }

    /// Narrow a filter to what `text` names: a kind covers all its statuses; any other
    /// name finds the statuses called that, in the filter's Project or in all of them.
    pub fn filter_status(&self, filter: &mut TicketFilter, text: &str) -> Result<(), Error> {
        if let Some(kind) = Status::parse_loose(text) {
            filter.status = Some(kind);
            return Ok(());
        }
        let owner;
        let scope = if filter.project.is_some() || filter.unlinked {
            owner = owner_of(&self.connection, filter.project.as_deref())?;
            ColumnScope::Owner(owner.as_deref())
        } else {
            ColumnScope::All
        };
        let own = columns(&self.connection, scope)?;
        let in_reach = || own.values().flatten();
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
