use super::*;
use crate::automations::Condition;
use sha2::{Digest, Sha256};

const PROJECTS: Table = Table::exported_with_omissions(
    "projects",
    "id, name, path, remote, archived, workflow_guide_mode, workflow_guide_id, trashed_workflow_guide_id, status_source",
    &[
        ("archive_change", "an identifier for the desktop's short-lived archive Undo"),
        ("status_source_change", "identifies a local Project status source Undo"),
    ],
    Moves,
)
.legacy_export_order(19);

pub(super) const MIGRATION: Migration = Migration {
    id: "statuses.project-status-source",
    requires: &["statuses.share-workspace-statuses"],
    apply: |connection| {
        crate::format::add_column_if_missing(
            connection,
            "projects",
            "status_source",
            "TEXT CHECK (status_source IN ('workspace', 'private', 'built_in'))",
        )?;
        crate::format::add_column_if_missing(
            connection,
            "projects",
            "status_source_change",
            "TEXT",
        )?;
        migrate_ticket_rules(connection, TicketStatusRules::Chosen)
    },
    tables: &[PROJECTS],
};

impl ProjectStatusSource {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Workspace => "workspace",
            Self::Private => "private",
            Self::BuiltIn => "built_in",
        }
    }
}

pub(crate) fn source_mode(
    mode: Option<&str>,
    has_private_rows: bool,
) -> Result<ProjectStatusSource, Error> {
    match mode {
        Some("workspace") => Ok(ProjectStatusSource::Workspace),
        Some("private") => Ok(ProjectStatusSource::Private),
        Some("built_in") => Ok(ProjectStatusSource::BuiltIn),
        None if has_private_rows => Ok(ProjectStatusSource::Private),
        None => Ok(ProjectStatusSource::Workspace),
        Some(mode) => Err(Error::ProjectStatus(format!(
            "unknown Project status source: {mode}"
        ))),
    }
}

pub(crate) fn project_source(
    connection: &Connection,
    project: &str,
) -> Result<ProjectStatusSource, Error> {
    let record = connection
        .prepare_cached(
            "SELECT status_source, EXISTS (SELECT 1 FROM project_statuses
                WHERE project_id = projects.id AND trashed = 0) FROM projects WHERE id = ?1",
        )?
        .query_row([project], |row| {
            Ok((row.get::<_, Option<String>>(0)?, row.get(1)?))
        })
        .optional()?;
    let (mode, has_private_rows) =
        record.ok_or_else(|| Error::ProjectNotFound(project.to_owned()))?;
    source_mode(mode.as_deref(), has_private_rows)
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectStatusSourceSample {
    pub reference: String,
    pub from: String,
    pub to: String,
}

/// The status source choice and its reviewed impact, including tickets in Trash.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectStatusSourcePreview {
    pub project_id: String,
    pub from: ProjectStatusSource,
    pub to: ProjectStatusSource,
    pub affected_tickets: u64,
    pub affected_trashed_tickets: u64,
    pub remapped_tickets: u64,
    pub automations: u64,
    pub automation_names: Vec<String>,
    pub samples: Vec<ProjectStatusSourceSample>,
    pub fingerprint: String,
}

/// A source choice and the information needed to undo it.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectStatusSourceChange {
    pub preview: ProjectStatusSourcePreview,
    receipt: String,
}

/// The preview is rechecked under the same write lock that applies it.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", content = "value", rename_all = "snake_case")]
pub enum ProjectStatusSourceOutcome {
    Applied(ProjectStatusSourceChange),
    Changed(ProjectStatusSourcePreview),
}

#[derive(Serialize, Deserialize)]
struct Receipt {
    change_id: String,
    previous_mode: Option<String>,
    before_copy: Option<Vec<(Row, bool)>>,
    configuration: String,
    tickets: BTreeMap<String, UndoTicket>,
}

#[derive(Serialize, Deserialize)]
struct UndoTicket {
    history: i64,
    previous_stored: Option<String>,
    written_stored: Option<String>,
    written_shown: Option<String>,
}

#[derive(Serialize)]
struct TransitionTicket {
    id: String,
    reference: String,
    kind: Status,
    trashed: bool,
    stored: Option<String>,
    shown: Option<String>,
    name: String,
}

struct Transition {
    preview: ProjectStatusSourcePreview,
    previous_mode: Option<String>,
    copy: Option<Vec<Row>>,
    tickets: Vec<(TransitionTicket, Option<String>, Option<String>)>,
}

fn copy_id(project: &str, source: &str) -> String {
    Uuid::new_v5(
        &Uuid::NAMESPACE_OID,
        format!("project_status_copy:{project}:{source}").as_bytes(),
    )
    .to_string()
}

fn copy_rows(project: &str, workspace: &[Row]) -> Vec<Row> {
    if workspace.is_empty() {
        return first_rows(Some(project));
    }
    workspace
        .iter()
        .map(|row| Row {
            id: copy_id(project, &row.id),
            ..row.clone()
        })
        .collect()
}

pub(super) fn required_after_copy<'a>(
    all: &'a [Row],
    text: &str,
    project: Option<&str>,
) -> Result<&'a Row, Error> {
    if let Some(project) = project
        && Uuid::parse_str(text.trim()).is_ok()
        && let Some(row) = all
            .iter()
            .find(|row| row.id == copy_id(project, text.trim()))
    {
        return Ok(row);
    }
    required(all, text, project)
}

fn default_row(rows: &[Row], kind: Status) -> Option<&Row> {
    rows.iter()
        .filter(|row| row.kind == kind)
        .min_by_key(|row| !row.default)
}

pub(super) fn carried_row<'a>(
    rows: &'a [Row],
    from: Option<&str>,
    name: &str,
    kind: Status,
) -> Option<&'a Row> {
    let rows_of_kind = || rows.iter().filter(|row| row.kind == kind);
    rows_of_kind()
        .find(|row| Some(row.id.as_str()) == from)
        .or_else(|| rows_of_kind().find(|row| row.name.to_lowercase() == name))
        .or_else(|| default_row(rows, kind))
}

fn scope_rows(
    connection: &Connection,
    project: &str,
    source: ProjectStatusSource,
) -> Result<Vec<Row>, Error> {
    match source {
        ProjectStatusSource::Workspace => rows(connection, None),
        ProjectStatusSource::Private => rows(connection, Some(project)),
        ProjectStatusSource::BuiltIn => Ok(Vec::new()),
    }
}

fn tickets(connection: &Connection, project: &str) -> Result<Vec<TransitionTicket>, Error> {
    let sql = shown_sql("t");
    connection
        .prepare(&format!(
            "SELECT t.id, t.reference, t.status, t.trashed, t.project_status_id, {sql},
                 COALESCE((SELECT name FROM project_statuses WHERE id = {sql}), t.status)
               FROM tickets t WHERE t.project_id = ?1 ORDER BY t.number"
        ))?
        .query_map([project], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get::<_, String>(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
            ))
        })?
        .map(|result| {
            let (id, reference, kind, trashed, stored, shown, name) = result?;
            Ok(TransitionTicket {
                id,
                reference,
                kind: kind.parse()?,
                trashed,
                stored,
                shown,
                name,
            })
        })
        .collect()
}

fn destination(
    ticket: &TransitionTicket,
    rows: &[Row],
    id: Option<&str>,
) -> (Option<String>, Option<String>) {
    let row = carried_row(rows, id, &ticket.name.to_lowercase(), ticket.kind);
    let shown = row.map(|row| row.id.clone());
    let implicit = ticket.stored.is_none()
        && row.map(|row| &row.id) == default_row(rows, ticket.kind).map(|row| &row.id);
    let stored = if implicit { None } else { shown.clone() };
    (stored, shown)
}

fn fingerprint(value: impl Serialize) -> Result<String, Error> {
    // An equality token for a preview, including changes that leave the counts the same.
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(&value)?)))
}

fn mode(connection: &Connection, project: &str) -> Result<(Option<String>, Option<String>), Error> {
    Ok(connection.query_row(
        "SELECT status_source, status_source_change FROM projects WHERE id = ?1",
        [project],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}

fn transition(
    connection: &Connection,
    project: &str,
    to: ProjectStatusSource,
) -> Result<Transition, Error> {
    projects::ensure_active(connection, project)?;
    let from = project_source(connection, project)?;
    let source_rows = scope_rows(connection, project, from)?;
    let copy = (from != to && to == ProjectStatusSource::Private)
        .then(|| copy_rows(project, &source_rows));
    let target_rows = match &copy {
        Some(copy) => copy.clone(),
        None => scope_rows(connection, project, to)?,
    };
    let automations: Vec<_> = if from == to {
        Vec::new()
    } else {
        automations::load(connection, None)?
            .into_iter()
            .filter(|automation| {
                automation.enabled
                    && automation
                        .definition
                        .conditions
                        .iter()
                        .all(|condition| match condition {
                            Condition::Project { any_of } => any_of.iter().any(|id| id == project),
                            _ => true,
                        })
                    && automation
                        .definition
                        .trigger
                        .as_ref()
                        .is_some_and(|trigger| {
                            source_rows.iter().any(|row| trigger.names_status(&row.id))
                        })
            })
            .map(|automation| (automation.id, automation.definition.name))
            .collect()
    };
    let mut affected_tickets = 0;
    let mut affected_trashed_tickets = 0;
    let mut remapped_tickets = 0;
    let mut samples = Vec::new();
    let tickets = tickets(connection, project)?
        .into_iter()
        .map(|ticket| {
            if from == to {
                let (stored, shown) = (ticket.stored.clone(), ticket.shown.clone());
                return (ticket, stored, shown);
            }
            let copied = (from == ProjectStatusSource::Workspace && copy.is_some())
                .then(|| ticket.shown.as_deref().map(|id| copy_id(project, id)))
                .flatten();
            let (stored, shown) = destination(&ticket, &target_rows, copied.as_deref());
            let name = shown
                .as_deref()
                .and_then(|id| target_rows.iter().find(|row| row.id == id))
                .map_or_else(|| ticket.kind.to_string(), |row| row.name.clone());
            if ticket.name != name {
                affected_tickets += 1;
                affected_trashed_tickets += u64::from(ticket.trashed);
                if samples.len() < 5 {
                    samples.push(ProjectStatusSourceSample {
                        reference: ticket.reference.clone(),
                        from: ticket.name.clone(),
                        to: name,
                    });
                }
            }
            remapped_tickets += u64::from(stored != ticket.stored);
            (ticket, stored, shown)
        })
        .collect::<Vec<_>>();
    let (previous_mode, change_id) = mode(connection, project)?;
    let fingerprint = fingerprint((
        project,
        from,
        to,
        &previous_mode,
        change_id,
        &source_rows,
        &target_rows,
        &tickets,
        &automations,
    ))?;
    Ok(Transition {
        preview: ProjectStatusSourcePreview {
            project_id: project.to_owned(),
            from,
            to,
            affected_tickets,
            affected_trashed_tickets,
            remapped_tickets,
            automations: automations.len() as u64,
            automation_names: automations.into_iter().map(|(_, name)| name).collect(),
            samples,
            fingerprint,
        },
        previous_mode,
        copy,
        tickets,
    })
}

fn private_definitions(connection: &Connection, project: &str) -> Result<Vec<(Row, bool)>, Error> {
    let mut read = connection.prepare(
        "SELECT id, name, kind, color, position, is_default, trashed
           FROM project_statuses WHERE project_id = ?1 ORDER BY id",
    )?;
    read.query_map([project], |r| {
        Ok((
            r.get(0)?,
            r.get(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get(4)?,
            r.get(5)?,
            r.get(6)?,
        ))
    })?
    .map(|result| {
        let (id, name, kind, color, position, default, trashed) = result?;
        Ok((
            Row {
                id,
                name,
                kind: kind.parse()?,
                color: serde_json::from_value(color.into())?,
                position,
                default,
            },
            trashed,
        ))
    })
    .collect()
}

fn replace_definitions<'a>(
    connection: &Connection,
    project: &str,
    rows: impl IntoIterator<Item = (&'a Row, bool)>,
) -> Result<(), Error> {
    connection.execute(
        "UPDATE project_statuses SET trashed = 1 WHERE project_id = ?1 AND trashed = 0",
        [project],
    )?;
    for (row, trashed) in rows {
        insert(
            connection, Some(project), row,
            "ON CONFLICT(id) DO UPDATE SET name = excluded.name, kind = excluded.kind,
                 color = excluded.color, position = excluded.position, is_default = excluded.is_default,
                 trashed = 0 WHERE project_statuses.project_id = excluded.project_id",
        )?;
        if trashed {
            connection.execute(
                "UPDATE project_statuses SET trashed = 1 WHERE id = ?1 AND project_id = ?2",
                params![row.id, project],
            )?;
        }
    }
    Ok(())
}

fn record_move(
    connection: &Connection,
    ticket: &TransitionTicket,
    stored: Option<&str>,
    shown: Option<&str>,
) -> Result<Option<i64>, Error> {
    if ticket.stored.as_deref() == stored {
        let same_implicit_name = stored.is_none()
            && ticket.name
                == shown
                    .and_then(|id| name_of(connection, id))
                    .unwrap_or_else(|| ticket.kind.to_string());
        if ticket.shown.as_deref() == shown || same_implicit_name {
            return Ok(None);
        }
    }
    let original = ticket.shown.as_deref();
    // The trigger may see the new default already. Keep the Version's prior displayed value.
    let version: i64 = connection.query_row(
        "SELECT COALESCE(MAX(id), 0) FROM record_versions WHERE kind = 'ticket' AND record_id = ?1",
        [&ticket.id],
        |row| row.get(0),
    )?;
    write(connection, &ticket.id, ticket.kind, stored, None, None)?;
    if original != shown {
        let changed = connection.execute(
            "UPDATE record_versions SET project_status_id = ?1
              WHERE kind = 'ticket' AND record_id = ?2 AND id > ?3",
            params![original, ticket.id, version],
        )?;
        if changed == 0 {
            connection.execute(
                "INSERT INTO record_versions (kind, record_id, changed, title, body, status, project_status_id, trashed, device)
                   SELECT 'ticket', id, 'status', title, body, status, ?1, trashed, (SELECT origin FROM sync_capture)
                     FROM tickets WHERE id = ?2",
                params![original, ticket.id],
            )?;
        }
    }
    let kind = ticket.kind.to_string();
    history::record(connection, &ticket.id, "status", &kind, &kind, None)?;
    history::set_status_ids(connection, &ticket.id, original, shown)?;
    Ok(Some(last_status_change(connection, &ticket.id)?))
}

fn latest_status_history(connection: &Connection, ticket: &str) -> Result<Option<i64>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT number FROM visible_ticket_history WHERE ticket_id = ?1 AND kind = 'status'
            ORDER BY timestamp DESC, number DESC LIMIT 1",
        )?
        .query_row([ticket], |row| row.get(0))
        .optional()?)
}

fn set_mode(
    connection: &Connection,
    project: &str,
    source: Option<&str>,
    change_id: Option<&str>,
) -> Result<(), Error> {
    connection.execute(
        "UPDATE projects SET status_source = ?1, status_source_change = ?2 WHERE id = ?3",
        params![source, change_id, project],
    )?;
    Ok(())
}

fn configuration(connection: &Connection, project: &str) -> Result<String, Error> {
    fingerprint((
        private_definitions(connection, project)?,
        rows(connection, None)?,
    ))
}

fn apply(
    connection: &Connection,
    transition: Transition,
    keep_receipt: bool,
) -> Result<ProjectStatusSourceChange, Error> {
    let project = &transition.preview.project_id;
    let change_id = Uuid::new_v4().to_string();
    let before_copy = if let Some(copy) = &transition.copy {
        let before = keep_receipt
            .then(|| private_definitions(connection, project))
            .transpose()?;
        replace_definitions(connection, project, copy.iter().map(|row| (row, false)))?;
        before
    } else {
        None
    };
    set_mode(
        connection,
        project,
        Some(transition.preview.to.as_str()),
        None,
    )?;
    let previous_actor = events::actor(connection)?;
    events::set_actor(connection, Some(Acting::StatusSetup))?;
    let mut moved = BTreeMap::new();
    for (ticket, stored, shown) in &transition.tickets {
        if let Some(history) = record_move(connection, ticket, stored.as_deref(), shown.as_deref())?
            && keep_receipt
        {
            moved.insert(
                ticket.id.clone(),
                UndoTicket {
                    history,
                    previous_stored: ticket.stored.clone(),
                    written_stored: stored.clone(),
                    written_shown: shown.clone(),
                },
            );
        }
    }
    events::set_actor(connection, previous_actor)?;
    let receipt = if keep_receipt {
        serde_json::to_string(&Receipt {
            change_id,
            previous_mode: transition.previous_mode,
            before_copy,
            configuration: configuration(connection, project)?,
            tickets: moved,
        })?
    } else {
        String::new()
    };
    if keep_receipt {
        connection.execute(
            "UPDATE projects SET status_source_change = ?1 WHERE id = ?2",
            params![fingerprint(&receipt)?, project],
        )?;
    }
    Ok(ProjectStatusSourceChange {
        preview: transition.preview,
        receipt,
    })
}

/// Preview the same private copy that deleting a shared status will make.
pub(super) fn preview_copy_removal(
    connection: &Connection,
    project: &str,
    status: &str,
) -> Result<StatusChangePreview, Error> {
    let change = transition(connection, project, ProjectStatusSource::Private)?;
    let rows = change.copy.ok_or_else(|| {
        Error::ProjectStatus(
            "This Project already uses private statuses. Refresh the preview.".into(),
        )
    })?;
    let row = required_after_copy(&rows, status, Some(project))?;
    keep_one(connection, Some(project), &rows, row)?;
    let affected = change
        .tickets
        .iter()
        .filter(|(_, _, shown)| shown.as_ref() == Some(&row.id));
    Ok(StatusChangePreview {
        tickets: affected.clone().count() as u64,
        trashed_tickets: affected.filter(|(ticket, _, _)| ticket.trashed).count() as u64,
        automations: automations::enabled_using_status(connection, &row.id)?.len() as u64,
        target: suggested(&rows, row),
        projects: Vec::new(),
    })
}

pub(super) fn copy_for_edit(connection: &Connection, project: &str) -> Result<(), Error> {
    let transition = transition(connection, project, ProjectStatusSource::Private)?;
    apply(connection, transition, false)?;
    Ok(())
}

impl Workspace {
    /// Preview choosing the Workspace, a private copy, or the built-in statuses.
    pub fn preview_project_status_source(
        &self,
        project: &str,
        source: ProjectStatusSource,
    ) -> Result<ProjectStatusSourcePreview, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            Ok(transition(connection, project, source)?.preview)
        })
    }

    /// Apply a reviewed choice, or return the current impact for fresh confirmation.
    pub fn change_project_status_source(
        &mut self,
        project: &str,
        source: ProjectStatusSource,
        expected: &ProjectStatusSourcePreview,
    ) -> Result<ProjectStatusSourceOutcome, Error> {
        write_scope::run(&self.connection, |scope| {
            let transition = transition(scope, project, source)?;
            if &transition.preview != expected {
                return Ok(ProjectStatusSourceOutcome::Changed(transition.preview));
            }
            Ok(ProjectStatusSourceOutcome::Applied(apply(
                scope, transition, true,
            )?))
        })
    }

    /// Restore the earlier workflow, carrying newer ticket choices into it.
    pub fn undo_project_status_source(
        &mut self,
        change: &ProjectStatusSourceChange,
    ) -> Result<(), Error> {
        let receipt: Receipt = serde_json::from_str(&change.receipt)?;
        let project = &change.preview.project_id;
        write_scope::run(&self.connection, |scope| {
            projects::ensure_active(scope, project)?;
            let (current, change_id) = mode(scope, project)?;
            if current.as_deref() != Some(change.preview.to.as_str())
                || change_id.as_deref() != Some(&fingerprint(&change.receipt)?)
                || configuration(scope, project)? != receipt.configuration
            {
                return Err(Error::ProjectStatus(
                    "the workflow changed after this choice; review its current statuses instead"
                        .into(),
                ));
            }
            let tickets = tickets(scope, project)?;
            if let Some(before_copy) = &receipt.before_copy {
                replace_definitions(
                    scope,
                    project,
                    before_copy.iter().map(|(row, trashed)| (row, *trashed)),
                )?;
            }
            set_mode(scope, project, receipt.previous_mode.as_deref(), None)?;
            let restored = scope_rows(scope, project, project_source(scope, project)?)?;
            let previous_actor = events::actor(scope)?;
            events::set_actor(scope, Some(Acting::StatusSetup))?;
            for ticket in tickets {
                let (stored, shown) = match receipt.tickets.get(&ticket.id) {
                    Some(moved)
                        if moved.written_stored == ticket.stored
                            && moved.written_shown == ticket.shown
                            && Some(moved.history) == latest_status_history(scope, &ticket.id)? =>
                    {
                        let prior = moved.previous_stored.as_deref().and_then(|id| {
                            restored
                                .iter()
                                .find(|row| row.id == id && row.kind == ticket.kind)
                        });
                        let shown = prior
                            .or_else(|| default_row(&restored, ticket.kind))
                            .map(|row| row.id.clone());
                        (prior.map(|row| row.id.clone()), shown)
                    }
                    _ => destination(&ticket, &restored, ticket.shown.as_deref()),
                };
                record_move(scope, &ticket, stored.as_deref(), shown.as_deref())?;
            }
            events::set_actor(scope, previous_actor)
        })
    }
}
