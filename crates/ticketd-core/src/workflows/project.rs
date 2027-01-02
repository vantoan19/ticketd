//! Project policies and copy identity for the Workflow setup planner.

use super::*;
use crate::{ProjectStatusSource, statuses};

pub(super) const MIGRATION: Migration = Migration {
    id: "workflows.project-overrides",
    requires: &["ticket-types.tag-conversion"],
    apply: migrate,
    tables: &[
        Table::exported(
            "ticket_types",
            "id, key, name, about, icon, color, position, description, agent_id, instructions, trashed, workflow_id, took_tags, projects",
            Moves,
        ),
        Table::exported_with_omissions(
            "projects",
            "id, name, path, remote, archived, workflow_guide_mode, workflow_guide_id, trashed_workflow_guide_id, status_source, typed_tickets",
            &[
                ("archive_change", "an identifier for the desktop's short-lived archive Undo"),
                ("status_source_change", "identifies a local Project status source Undo"),
            ],
            Moves,
        ).legacy_export_order(19),
        Table::omitted("project_workflow_copy_bases", "common ancestors for offline copies", Unchanged),
    ],
};

pub(super) const INSTRUCTIONS_MIGRATION: Migration = Migration {
    id: "ticket-types.project-instructions",
    requires: &["workflows.project-overrides"],
    apply: migrate_instructions,
    tables: &[Table::exported(
        "ticket_types",
        "id, key, name, about, icon, color, position, description, agent_id, instructions, trashed, workflow_id, took_tags, projects, project_instructions",
        Moves,
    )],
};

fn migrate_instructions(connection: &Transaction<'_>) -> Result<(), Error> {
    connection.execute_batch(
        "ALTER TABLE ticket_types ADD COLUMN project_instructions TEXT NOT NULL DEFAULT '{}'
             CHECK (json_valid(project_instructions) AND json_type(project_instructions) = 'object');",
    )?;
    Ok(())
}

fn migrate(connection: &Transaction<'_>) -> Result<(), Error> {
    connection.execute_batch(
        "ALTER TABLE projects ADD COLUMN typed_tickets TEXT CHECK (typed_tickets = 'types');
         ALTER TABLE ticket_types ADD COLUMN projects TEXT NOT NULL DEFAULT '{}'
             CHECK (json_valid(projects) AND json_type(projects) = 'object');
         CREATE TABLE project_workflow_copy_bases (
             id TEXT NOT NULL PRIMARY KEY, record TEXT NOT NULL
         );",
    )?;
    statuses::migrate_project_workflow_ticket_rules(connection)?;
    if !crate::format::defer_fresh_triggers_active_on(connection)? {
        adopt_project_choices(connection)?;
        super::tag_conversion::adopt_waiting_aliases(connection)?;
    }
    Ok(())
}

/// The format-25 reader kept these choices beside the build's local projection.
fn adopt_project_choices(connection: &Connection) -> Result<(), Error> {
    use crate::sync_files::{SyncKind, SyncRecord, SyncValue};
    let applying: bool =
        connection.query_row("SELECT applying FROM sync_capture", [], |row| row.get(0))?;
    connection.execute("UPDATE sync_capture SET applying = 1", [])?;
    let mut files = connection.prepare(
        "SELECT COALESCE(wanted, content) FROM sync_files
         WHERE (kind = 'project' AND instr(COALESCE(wanted, content), char(10) || 'typed_tickets:') > 0)
            OR (kind = 'ticket_type' AND instr(COALESCE(wanted, content), char(10) || 'in_') > 0)",
    )?;
    let mut rows = files.query([])?;
    while let Some(row) = rows.next()? {
        let file: String = row.get(0)?;
        let Ok(record) = SyncRecord::parse(&file) else {
            continue;
        };
        match record.kind {
            SyncKind::Project => {
                if let Some(SyncValue::Text(value)) = record.fields.get("typed_tickets") {
                    connection.execute(
                        "UPDATE projects SET typed_tickets = ?2 WHERE id = ?1",
                        params![record.id, value],
                    )?;
                }
            }
            SyncKind::TicketType => {
                let projects = record
                    .fields
                    .iter()
                    .filter_map(|(field, value)| match value {
                        SyncValue::Text(target) => field.strip_prefix("in_").map(|id| (id, target)),
                        _ => None,
                    })
                    .collect::<BTreeMap<_, _>>();
                connection.execute(
                    "UPDATE ticket_types SET projects = ?2 WHERE id = ?1",
                    params![record.id, serde_json::to_string(&projects)?],
                )?;
            }
            _ => {}
        }
    }
    connection.execute("UPDATE sync_capture SET applying = ?1", [applying])?;
    Ok(())
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProjectTypeChoice {
    Own,
    Workflow { id: String },
}

impl ProjectTypeChoice {
    pub(super) fn from_stored(target: &str) -> Self {
        if target == "own" {
            Self::Own
        } else {
            Self::Workflow { id: target.into() }
        }
    }

    pub(super) fn as_stored(&self) -> &str {
        match self {
            Self::Own => "own",
            Self::Workflow { id } => id,
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowFollow {
    pub project_id: Option<String>,
    pub ticket_type_id: Option<String>,
    pub workflow_id: String,
    pub choice: Option<ProjectTypeChoice>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProjectWorkflowEdit {
    Rename {
        name: String,
    },
    SaveStep {
        id: Option<String>,
        entries: StepEntries,
    },
    DeleteStep {
        id: String,
    },
    OrderSteps {
        steps: Vec<String>,
    },
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Policy {
    pub(super) source: Option<String>,
    pub(super) change: Option<String>,
    pub(super) typed: bool,
    pub(super) legacy_private: bool,
    pub(super) archived: bool,
}

impl Policy {
    pub(super) fn source(&self) -> ProjectStatusSource {
        match self.source.as_deref() {
            Some("private") => ProjectStatusSource::Private,
            Some("built_in") => ProjectStatusSource::BuiltIn,
            _ if self.source.is_none() && self.legacy_private => ProjectStatusSource::Private,
            _ => ProjectStatusSource::Workspace,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Write {
    pub(super) id: String,
    pub(super) before: Policy,
    pub(super) after: Policy,
}

pub(super) fn policies(connection: &Connection) -> Result<BTreeMap<String, Policy>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT p.id, p.status_source, p.status_source_change, p.typed_tickets IS NOT NULL,
                    EXISTS(SELECT 1 FROM project_statuses s WHERE s.project_id = p.id
                           AND s.trashed = 0), p.archived
             FROM projects p",
        )?
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                Policy {
                    source: row.get(1)?,
                    change: row.get(2)?,
                    typed: row.get(3)?,
                    legacy_private: row.get(4)?,
                    archived: row.get(5)?,
                },
            ))
        })?
        .collect::<Result<_, _>>()?)
}

pub(super) fn store_policy(
    connection: &Connection,
    id: &str,
    policy: &Policy,
) -> Result<(), Error> {
    connection.execute(
        "UPDATE projects SET status_source = ?2, status_source_change = ?3, typed_tickets = ?4
         WHERE id = ?1",
        params![
            id,
            policy.source,
            policy.change,
            policy.typed.then_some("types")
        ],
    )?;
    Ok(())
}

pub(super) fn active<'a>(
    policies: &'a mut BTreeMap<String, Policy>,
    id: &str,
) -> Result<&'a mut Policy, Error> {
    policies
        .get_mut(id)
        .filter(|policy| !policy.archived)
        .ok_or_else(|| validation("that Project is no longer active"))
}

pub(super) fn copy_id(project: &str, workflow: &str) -> String {
    Uuid::new_v5(
        &Uuid::NAMESPACE_OID,
        format!("project-workflow:{project}:{workflow}").as_bytes(),
    )
    .to_string()
}

/// Resolve against proposed definitions before writing, with the stored resolver's precedence.
pub(super) fn owner<'a>(
    owners: &'a BTreeMap<String, definitions::StoredWorkflow>,
    project: Option<&'a str>,
    policy: Option<&Policy>,
    ticket_type: Option<&StoredType>,
) -> Option<&'a str> {
    let ticket_type = ticket_type.filter(|stored| !stored.trashed);
    let choice = ticket_type
        .and_then(|stored| stored.projects.get(project?))
        .map(String::as_str);
    let available = |id: &str| {
        owners
            .get_key_value(id)
            .filter(|(_, stored)| !stored.trashed && !stored.workflow.steps.is_empty())
            .map(|(id, _)| id.as_str())
    };
    if let Some(choice) = choice {
        if choice == EVERYDAY {
            return None;
        }
        if let Some(workflow) = available(choice) {
            return Some(workflow);
        }
    }
    if let Some(policy) = policy
        && (!policy.typed || ticket_type.is_none() || choice == Some("own"))
    {
        match policy.source() {
            ProjectStatusSource::Private => return project,
            ProjectStatusSource::BuiltIn => return Some("\0"),
            ProjectStatusSource::Workspace => {}
        }
    }
    let workflow = ticket_type
        .and_then(|stored| stored.ticket_type.workflow_id.as_deref())
        .and_then(available)?;
    let copy = project.and_then(|project| {
        owners.values().find(|stored| {
            stored.workflow.project_id.as_deref() == Some(project)
                && stored.workflow.copy_of.as_deref() == Some(workflow)
                && !stored.trashed
                && !stored.workflow.steps.is_empty()
        })
    });
    Some(copy.map_or(workflow, |stored| stored.workflow.id.as_str()))
}

pub(super) fn follows(
    connection: &Connection,
    types: &[StoredType],
) -> Result<Vec<WorkflowFollow>, Error> {
    let projects = policies(connection)?;
    let mut values = Vec::new();
    for project in std::iter::once(None).chain(projects.keys().map(|id| Some(id.as_str()))) {
        for ticket_type in std::iter::once(None).chain(types.iter().map(Some)) {
            let type_id = ticket_type.map(|stored| stored.ticket_type.id.as_str());
            let owner = statuses::owner_for_type(connection, project, type_id)?;
            let workflow_id = match owner.as_deref() {
                None => EVERYDAY,
                Some("\0") => "built_in",
                Some(id) => id,
            };
            let choice = project
                .and_then(|id| ticket_type?.projects.get(id))
                .map(|target| ProjectTypeChoice::from_stored(target));
            values.push(WorkflowFollow {
                project_id: project.map(str::to_owned),
                ticket_type_id: type_id.map(str::to_owned),
                workflow_id: workflow_id.into(),
                choice,
            });
        }
    }
    Ok(values)
}

pub(super) fn remember_copy_base(
    connection: &Connection,
    workflow: &Workflow,
) -> Result<(), Error> {
    use crate::sync_files::{SyncKind, find_record};
    let records = std::iter::once((SyncKind::Workflow, workflow.id.as_str())).chain(
        workflow
            .steps
            .iter()
            .map(|step| (SyncKind::ProjectStatus, step.id.as_str())),
    );
    let mut insert = connection.prepare_cached(
        "INSERT INTO project_workflow_copy_bases (id, record) VALUES (?1, ?2)
         ON CONFLICT(id) DO UPDATE SET record = excluded.record",
    )?;
    for (kind, id) in records {
        let record = find_record(connection, kind, id)?
            .ok_or_else(|| validation("the Workflow copy could not be read"))?;
        insert.execute(params![id, serde_json::to_string(&record)?])?;
    }
    Ok(())
}

/// Keep later status choices when the Project definition reverting under them
/// makes the stored ID unusable. Carry its meaning without undoing their change.
pub(super) fn carry_later_tickets(
    connection: &Connection,
    projects: &std::collections::BTreeSet<String>,
) -> Result<(), Error> {
    if projects.is_empty() {
        return Ok(());
    }
    let owner = statuses::owner_sql_for_type("t.project_id", "t.type_id");
    let mut statement = connection.prepare_cached(&format!(
        "SELECT {ASSIGNMENT_COLUMNS}
         FROM tickets t
         JOIN project_statuses s ON s.id = t.project_status_id
         WHERE t.project_id IN (SELECT value FROM json_each(?1))
           AND s.project_id IS NOT char(1)
           AND (s.project_id IS NOT {owner} OR s.kind <> t.status OR s.trashed = 1)",
    ))?;
    let tickets = statement
        .query_map([serde_json::to_string(projects)?], assignment)?
        .collect::<Result<Vec<_>, _>>()?;
    for ticket in tickets {
        let Some(mut destination) = ticket.position.clone() else {
            continue;
        };
        let old = destination.step.take();
        destination.step = statuses::carried_for_type(
            connection,
            old.as_deref(),
            destination.project.as_deref(),
            destination.type_id.as_deref(),
            destination.kind,
        )?;
        placement::write(
            connection,
            &ticket,
            ticket.chosen.as_deref(),
            ticket.type_tag.as_deref(),
            &destination,
            old.as_deref(),
            None,
        )?;
    }
    Ok(())
}

pub(crate) fn first_copy_record(
    connection: &Connection,
    id: &str,
) -> Result<Option<crate::sync_files::SyncRecord>, Error> {
    connection
        .prepare_cached("SELECT record FROM project_workflow_copy_bases WHERE id = ?1")?
        .query_row([id], |row| row.get::<_, String>(0))
        .optional()?
        .map(|record| serde_json::from_str(&record).map_err(Error::from))
        .transpose()
}
