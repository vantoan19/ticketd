//! Workflow lane definitions, counts, and ticket filters shared by Boards and lists.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension, params_from_iter, types::Value};
use serde::{Deserialize, Serialize};

use crate::statuses::{
    NEEDS_INFO_STATUS_ID, default_sql, owner_for_type, owner_of, owner_sql, owner_sql_for_type,
    project_source, source_mode,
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
    Workflow,
    Kinds,
}

/// The effective status definitions of a Board or grouped list.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BoardStatusLayout {
    pub scope: BoardStatusScope,
    pub columns: Vec<ProjectStatusColumn>,
    /// Names that can be filtered on a mixed Board.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter_statuses: Option<Vec<ProjectStatusColumn>>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waiting: Option<ProjectStatusColumn>,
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

fn legacy_board_scope(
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

type PlacePair = (Option<String>, Option<String>);
type PairOwners = BTreeMap<PlacePair, Option<String>>;

fn has_types(connection: &Connection) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM ticket_types WHERE trashed = 0)")?
        .query_row([], |row| row.get(0))?)
}

fn selected_types(
    connection: &Connection,
    filter: &TicketFilter,
) -> Result<(Vec<String>, bool), Error> {
    match &filter.ticket_types {
        Some(types) => Ok((
            crate::search::active_type_ids(connection, types)?,
            types.include_empty,
        )),
        None => Ok((Vec::new(), false)),
    }
}

/// Resolve the Project/type pairs of the view before applying its row filters.
fn pair_owners(
    workspace: &Workspace,
    connection: &Connection,
    filter: &TicketFilter,
    types: &[String],
    include_empty: bool,
) -> Result<PairOwners, Error> {
    let mut conditions = String::new();
    let mut values = Vec::new();
    if let Some(project) = &filter.project {
        crate::projects::exists(connection, project)?;
        conditions.push_str(" AND t.project_id = ?");
        values.push(project.clone().into());
    }
    if filter.unlinked {
        conditions.push_str(" AND t.project_id IS NULL");
    }
    if let Some(plan) = &filter.plan {
        crate::plans::get(connection, plan)?;
        conditions.push_str(" AND t.plan_id = ?");
        values.push(plan.clone().into());
    }
    crate::search::push_type_condition(&mut conditions, &mut values, types, include_empty)?;
    if let Some(alias_filter) = converted_type_tag_filter(connection, filter)? {
        let (sql, typed_tags) = workspace.filter_conditions(&alias_filter)?;
        conditions.push_str(&sql);
        values.extend(typed_tags);
    }
    let owner = owner_sql_for_type("pairs.project_id", "pairs.type_id");
    let mut statement = connection.prepare_cached(&format!(
        "WITH pairs AS MATERIALIZED (
             SELECT DISTINCT t.project_id, t.type_id FROM tickets t
              WHERE t.trashed = 0{conditions}
         )
         SELECT pairs.project_id, pairs.type_id, {owner} FROM pairs"
    ))?;
    Ok(statement
        .query_map(params_from_iter(values), |row| {
            Ok(((row.get(0)?, row.get(1)?), row.get(2)?))
        })?
        .collect::<Result<_, _>>()?)
}

/// Only saved tags that now represent a type participate in defining columns.
fn converted_type_tag_filter(
    connection: &Connection,
    filter: &TicketFilter,
) -> Result<Option<TicketFilter>, Error> {
    if filter.tags.is_empty() && filter.tag_ids.is_empty() && filter.tag_groups.is_empty() {
        return Ok(None);
    }
    let aliases = crate::workflows::tag_conversion::aliases(connection)?;
    if aliases.is_empty() {
        return Ok(None);
    }

    let mut tags: BTreeSet<_> = filter
        .tags
        .iter()
        .map(|name| name.trim().to_lowercase())
        .filter(|name| aliases.contains_key(name))
        .collect();
    if !filter.tag_ids.is_empty() {
        let mut query = connection.prepare_cached(
            "SELECT tag_name FROM ticket_tag_definitions
              WHERE id IN (SELECT value FROM json_each(?1))",
        )?;
        let rows = query.query_map([serde_json::to_string(&filter.tag_ids)?], |row| {
            row.get::<_, String>(0)
        })?;
        for row in rows {
            let name = row?;
            if aliases.contains_key(&name) {
                tags.insert(name);
            }
        }
    }
    let mut tag_groups = Vec::new();
    if !filter.tag_groups.is_empty() {
        let mut query = connection
            .prepare_cached("SELECT tag_name FROM ticket_tag_definitions WHERE group_id = ?1")?;
        for group in &filter.tag_groups {
            let names = query
                .query_map([&group.group_id], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            if names.iter().any(|name| aliases.contains_key(name)) {
                tag_groups.push(group.clone());
            }
        }
    }
    Ok(
        (!tags.is_empty() || !tag_groups.is_empty()).then(|| TicketFilter {
            tags: tags.into_iter().collect(),
            tag_groups,
            ..Default::default()
        }),
    )
}

fn typed_board_scope(
    connection: &Connection,
    filter: &TicketFilter,
    pairs: &PairOwners,
    types: &[String],
    include_empty: bool,
) -> Result<(BoardStatusScope, Option<String>), Error> {
    let mut owners: BTreeSet<_> = pairs.values().cloned().collect();
    if owners.is_empty() {
        if types.is_empty() {
            let scope = board_scope(connection, filter)?;
            return Ok((
                scope,
                filter
                    .project
                    .clone()
                    .filter(|_| scope == BoardStatusScope::Project),
            ));
        }
        for type_id in types {
            owners.insert(owner_for_type(
                connection,
                filter.project.as_deref(),
                Some(type_id),
            )?);
        }
        if include_empty {
            owners.insert(owner_of(connection, filter.project.as_deref())?);
        }
    }
    if owners.len() != 1 {
        return Ok((BoardStatusScope::Kinds, None));
    }
    let owner = owners.pop_first().flatten();
    Ok(match owner.as_deref() {
        None => (BoardStatusScope::Workspace, None),
        Some("\0") => (BoardStatusScope::Kinds, None),
        Some(id) => {
            let named: bool = connection
                .prepare_cached(
                    "SELECT EXISTS(SELECT 1 FROM workflows WHERE id = ?1 AND trashed = 0)",
                )?
                .query_row([id], |row| row.get(0))?;
            let scope = if named {
                BoardStatusScope::Workflow
            } else {
                BoardStatusScope::Project
            };
            (scope, owner)
        }
    })
}

struct BoardView {
    layout: BoardStatusLayout,
    pairs: Option<PairOwners>,
    definitions: BTreeMap<Option<String>, Vec<ProjectStatusColumn>>,
    owner: Option<String>,
}

impl BoardView {
    fn read(
        workspace: &Workspace,
        connection: &Connection,
        filter: &TicketFilter,
        typed: bool,
    ) -> Result<Self, Error> {
        let (scope, owner, pairs) = if typed && !filter.workspace_status_scope {
            let (types, include_empty) = selected_types(connection, filter)?;
            let pairs = pair_owners(workspace, connection, filter, &types, include_empty)?;
            let (scope, owner) =
                typed_board_scope(connection, filter, &pairs, &types, include_empty)?;
            (scope, owner, Some(pairs))
        } else {
            let (scope, owner) = legacy_board_scope(workspace, connection, filter)?;
            (scope, owner, None)
        };
        let mixed = scope == BoardStatusScope::Kinds;
        let mut definitions = columns(
            connection,
            if mixed {
                ColumnScope::All
            } else {
                ColumnScope::BoardOwner(owner.as_deref())
            },
        )?;
        let waiting = definitions
            .remove(&Some("\u{1}".to_owned()))
            .into_iter()
            .flatten()
            .find(|column| column.id == NEEDS_INFO_STATUS_ID);
        let columns = if mixed {
            Vec::new()
        } else {
            definitions.get(&owner).cloned().unwrap_or_default()
        };
        let filter_statuses = (mixed && typed)
            .then(|| {
                definitions
                    .iter()
                    .filter(|(owner, _)| {
                        pairs
                            .as_ref()
                            .is_none_or(|pairs| pairs.values().any(|candidate| candidate == *owner))
                    })
                    .flat_map(|(_, statuses)| statuses.iter().cloned())
                    .collect::<Vec<_>>()
            })
            .filter(|statuses| !statuses.is_empty());
        let layout = BoardStatusLayout {
            scope,
            columns,
            filter_statuses,
            waiting,
        };
        Ok(Self {
            layout,
            pairs,
            definitions,
            owner,
        })
    }
}

pub(crate) fn board_layout(
    workspace: &Workspace,
    connection: &Connection,
    filter: &TicketFilter,
    typed: bool,
) -> Result<BoardStatusLayout, Error> {
    Ok(BoardView::read(workspace, connection, filter, typed)?.layout)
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
            let is_workflow: bool = connection
                .prepare_cached(
                    "SELECT EXISTS(SELECT 1 FROM workflows WHERE id = ?1 AND trashed = 0)",
                )?
                .query_row([pid], |row| row.get(0))?;
            if is_workflow {
                let project = workspace_project_filter(connection, alias, values)?;
                values.push(pid.to_owned().into());
                Ok(format!(
                    "({project} AND {alias}.type_id IN (
                        SELECT id FROM ticket_types WHERE workflow_id = ? AND trashed = 0
                    ))"
                ))
            } else if owner_of(connection, Some(pid))?.as_deref() == Some(pid) {
                values.push(pid.to_owned().into());
                Ok(format!("{alias}.project_id = ?"))
            } else {
                Ok("0".into())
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

const PAIR_ROWS_SQL: &str = "SELECT placed.rowid FROM json_each(?) pair CROSS JOIN tickets placed
    WHERE placed.trashed = 0
      AND placed.project_id IS json_extract(pair.value, '$[0]')
      AND placed.type_id IS json_extract(pair.value, '$[1]')";

pub(crate) fn workspace_scope_condition(
    workspace: &Workspace,
    connection: &Connection,
    filter: &TicketFilter,
    values: &mut Vec<Value>,
) -> Result<String, Error> {
    if has_types(connection)? {
        let (types, include_empty) = selected_types(connection, filter)?;
        let pairs = pair_owners(workspace, connection, filter, &types, include_empty)?;
        let everyday: Vec<_> = pairs
            .iter()
            .filter(|(_, owner)| owner.is_none())
            .map(|(pair, _)| pair)
            .collect();
        values.push(serde_json::to_string(&everyday)?.into());
        return Ok(format!(" AND t.rowid IN ({PAIR_ROWS_SQL})"));
    }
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
    let view = BoardView::read(workspace, connection, filter, has_types(connection)?)?;
    let applies = match view.layout.scope {
        BoardStatusScope::Workspace => outside_workspace_sql(),
        BoardStatusScope::Project | BoardStatusScope::Workflow => "0".to_owned(),
        BoardStatusScope::Kinds => return Ok(String::new()),
    };
    let named: bool = connection
        .prepare_cached(&format!("SELECT {} IS NOT NULL", default_sql("?1", "?2")))?
        .query_row((view.owner, kind.to_string()), |row| row.get(0))?;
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
    let rank = format!(
        "(CASE WHEN t.project_status_id IS NOT NULL THEN (CASE t.project_status_id{explicit_arms} END){eligible} ELSE ({default_case}) END) NULLS LAST"
    );
    let kind_order = Status::workflow_order_sql("t.status");
    let groups = if layout.scope == BoardStatusScope::Workflow {
        format!("{rank}, {kind_order}")
    } else {
        format!("{kind_order}, {rank}")
    };
    Ok(format!(" ORDER BY {groups}, {inside_kind}"))
}

pub(crate) fn board_kind_condition() -> String {
    format!(" AND t.status = ? AND t.project_status_id IS NOT '{NEEDS_INFO_STATUS_ID}'")
}

/// The condition "has this kind, or shows one of these statuses", over tickets t.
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
    if filter.project_statuses.is_empty() {
        return Ok((format!(" AND {}", any.join(" OR ")), values));
    }
    let mut read = connection.prepare_cached(&format!(
        "SELECT s.project_id, s.kind, s.id IS {}, s.trashed FROM project_statuses s
          WHERE s.id = ?1",
        default_sql("s.project_id", "s.kind")
    ))?;
    let mut defaults = BTreeMap::<_, BTreeSet<_>>::new();
    let mut deleted = 0;
    for id in &filter.project_statuses {
        let found = read
            .query_row([id], |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, bool>(2)?,
                    row.get::<_, bool>(3)?,
                ))
            })
            .optional()?;
        let Some((owner, kind, default, trashed)) = found else {
            continue;
        };
        if trashed {
            deleted += 1;
            continue;
        }
        any.push("(t.status = ? AND t.project_status_id = ?)".to_owned());
        values.push(kind.clone().into());
        values.push(id.clone().into());
        if default && id != NEEDS_INFO_STATUS_ID {
            defaults.entry(kind).or_default().insert(owner);
        }
    }
    if !defaults.is_empty() {
        if has_types(connection)? {
            let (types, include_empty) = selected_types(connection, filter)?;
            let pairs = pair_owners(workspace, connection, filter, &types, include_empty)?;
            for (kind, owners) in defaults {
                let matching: Vec<_> = pairs
                    .iter()
                    .filter(|(_, owner)| owners.contains(*owner))
                    .map(|(pair, _)| pair)
                    .collect();
                if matching.is_empty() {
                    continue;
                }
                // The inner join is driven by the bounded pair relation. Each pair
                // seeks only its implicit rows of this kind through tickets_place.
                any.push(format!(
                    "t.rowid IN ({PAIR_ROWS_SQL} AND placed.status = ? AND placed.project_status_id IS NULL)"
                ));
                values.push(serde_json::to_string(&matching)?.into());
                values.push(kind.into());
            }
        } else {
            for (kind, owners) in defaults {
                for owner in owners {
                    values.push(kind.clone().into());
                    let scope = owner_filter_sql(connection, owner.as_deref(), "t", &mut values)?;
                    any.push(format!(
                        "(t.status = ? AND t.project_status_id IS NULL AND {scope})"
                    ));
                }
            }
        }
    }
    if any.is_empty() {
        // Saved, deleted steps pause. An unknown ID can still be an exact lookup.
        let condition = if deleted == filter.project_statuses.len() {
            ""
        } else {
            " AND 0"
        };
        return Ok((condition.into(), values));
    }
    Ok((format!(" AND ({})", any.join(" OR ")), values))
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
    BoardOwner(Option<&'a str>),
}

/// Named status columns in order, by owner. A NULL owner is the Workspace.
fn columns(
    connection: &Connection,
    scope: ColumnScope<'_>,
) -> Result<BTreeMap<Option<String>, Vec<ProjectStatusColumn>>, Error> {
    let (scope, owner) = match scope {
        ColumnScope::All => (String::new(), None),
        ColumnScope::Projects => (
            " AND s.project_id IS NOT NULL AND s.project_id <> char(1)".into(),
            None,
        ),
        ColumnScope::Owner(owner) => (" AND s.project_id IS ?1".to_owned(), Some(owner)),
        ColumnScope::BoardOwner(owner) => (
            format!(" AND (s.project_id IS ?1 OR s.id = '{NEEDS_INFO_STATUS_ID}')"),
            Some(owner),
        ),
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
    for (owner, statuses) in &mut projects {
        if owner.as_deref() != Some("\u{1}") {
            mark_defaults(statuses);
        }
    }
    Ok(projects)
}

fn count_kinds_and_waiting(
    workspace: &Workspace,
    filter: &TicketFilter,
) -> Result<(StatusCounts, u64), Error> {
    let (conditions, values) = workspace.filter_conditions(filter)?;
    // Group by kind on the covering index and count Needs info through its
    // sparse index. Both reads use the same filter and SQLite snapshot.
    let mut statement = workspace.connection.prepare_cached(&format!(
        "SELECT t.status, COUNT(*),
                CASE WHEN t.status = 'Todo' THEN (
                    SELECT COUNT(*) FROM tickets t INDEXED BY tickets_waiting_for_answer
                    WHERE t.trashed = 0 AND t.status = 'Todo'
                      AND t.project_status_id = '{NEEDS_INFO_STATUS_ID}'{conditions}
                ) ELSE 0 END
           FROM tickets t WHERE t.trashed = 0{conditions}
           GROUP BY t.status"
    ))?;
    let rows = statement.query_map(params_from_iter(values.iter().chain(&values)), |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, u64>(1)?,
            row.get::<_, u64>(2)?,
        ))
    })?;
    let mut counts = StatusCounts::default();
    let mut waiting_count = 0;
    for row in rows {
        let (kind, count, waiting) = row?;
        counts.add(kind.parse()?, count);
        waiting_count += waiting;
    }
    Ok((counts, waiting_count))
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
            board_layout(self, connection, filter, has_types(connection)?)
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
            let connection = &workspace.connection;
            let view = BoardView::read(workspace, connection, filter, has_types(connection)?)?;
            let layout = view.layout;
            let mut project_statuses = BTreeMap::new();
            if layout.columns.is_empty() && layout.filter_statuses.is_none() {
                let (counts, waiting_count) = if layout.waiting.is_some() {
                    count_kinds_and_waiting(workspace, filter)?
                } else {
                    (workspace.count_tickets(filter)?, 0)
                };
                let mut unmapped_statuses = counts;
                unmapped_statuses.todo -= waiting_count;
                if waiting_count > 0 {
                    project_statuses.insert(NEEDS_INFO_STATUS_ID.to_owned(), waiting_count);
                }
                return Ok(BoardStatusSummary {
                    counts,
                    project_statuses,
                    unmapped_statuses,
                    layout,
                });
            }
            let mut counts = StatusCounts::default();
            let mut unmapped_statuses = StatusCounts::default();
            let (conditions, mut values) = workspace.filter_conditions(filter)?;
            let outside = if view.pairs.is_none()
                && layout.scope == BoardStatusScope::Workspace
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
            let (group_by, pair_values) = if view.pairs.is_some() {
                (format!("t.project_id, t.type_id, {group_by}"), "t.project_id, t.type_id")
            } else {
                (group_by.to_owned(), "NULL, NULL")
            };
            // Group stored pairs before turning implicit statuses into their defaults.
            let mut statement = workspace.connection.prepare_cached(&format!(
                "SELECT t.project_status_id, t.status, COUNT(*), ({no_default}) AS no_default, {pair_values}
                   FROM tickets t WHERE t.trashed = 0{conditions}
                   GROUP BY {group_by}"
            ))?;
            let rows = statement.query_map(params_from_iter(values), |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, u64>(2)?,
                    row.get::<_, bool>(3)?,
                    (row.get::<_, Option<String>>(4)?, row.get::<_, Option<String>>(5)?),
                ))
            })?;
            let by_id: BTreeMap<_, _> = layout
                .columns
                .iter()
                .chain(layout.filter_statuses.iter().flatten())
                .chain(layout.waiting.iter())
                .map(|column| (column.id.as_str(), column.kind))
                .collect();
            for row in rows {
                let (id, kind, count, no_default, pair) = row?;
                let kind: Status = kind.parse()?;
                counts.add(kind, count);
                let status = match id.as_deref() {
                    Some(id) => (by_id.get(id) == Some(&kind)).then_some(id),
                    None if !no_default => {
                        let definitions = if let Some(pairs) = &view.pairs {
                            pairs.get(&pair).and_then(|owner| view.definitions.get(owner)).map(Vec::as_slice).unwrap_or_default()
                        } else {
                            layout.columns.as_slice()
                        };
                        definitions.iter().find(|status| status.default && status.kind == kind)
                            .map(|status| status.id.as_str())
                    }
                    None => None,
                };
                if let Some(id) = status {
                    *project_statuses.entry(id.to_owned()).or_default() += count;
                }
                if status.is_none() || (layout.scope == BoardStatusScope::Kinds && status != Some(NEEDS_INFO_STATUS_ID)) {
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
        let scope =
            if (filter.project.is_some() || filter.unlinked) && !has_types(&self.connection)? {
                owner = owner_of(&self.connection, filter.project.as_deref())?;
                ColumnScope::Owner(owner.as_deref())
            } else {
                ColumnScope::All
            };
        let own = columns(&self.connection, scope)?;
        let in_reach = || own.values().flatten();
        let lower = text.trim().to_lowercase();
        let ids: Vec<String> = in_reach()
            .filter(|status| {
                status.id == text.trim()
                    || (status.id != NEEDS_INFO_STATUS_ID && status.name.to_lowercase() == lower)
            })
            .map(|status| status.id.clone())
            .collect();
        if ids.is_empty() {
            let mut choices: Vec<String> = Vec::new();
            let names = in_reach()
                .filter(|status| status.id != NEEDS_INFO_STATUS_ID)
                .map(|status| status.name.clone());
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
