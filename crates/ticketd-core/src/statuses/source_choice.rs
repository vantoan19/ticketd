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
    #[serde(default)]
    previous_typed: bool,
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

#[derive(Clone, Serialize)]
struct TransitionTicket {
    id: String,
    reference: String,
    kind: Status,
    trashed: bool,
    stored: Option<String>,
    type_id: Option<String>,
    shown: Option<String>,
    name: String,
}

struct Transition {
    preview: ProjectStatusSourcePreview,
    previous_mode: Option<String>,
    previous_typed: bool,
    typed: bool,
    copy: Option<Vec<Row>>,
    target_rows: Vec<Row>,
    tickets: Vec<(TransitionTicket, Option<String>, Option<String>)>,
}

struct RowIndex<'a> {
    by_id: HashMap<&'a str, &'a Row>,
    by_kind_name: HashMap<(u8, String), &'a Row>,
    defaults: [Option<&'a Row>; 6],
}

impl<'a> RowIndex<'a> {
    fn new(rows: &'a [Row]) -> Self {
        let mut by_id = HashMap::with_capacity(rows.len());
        let mut by_kind_name = HashMap::with_capacity(rows.len());
        let mut defaults: [Option<&'a Row>; 6] = [None; 6];
        for row in rows {
            by_id.entry(row.id.as_str()).or_insert(row);
            by_kind_name
                .entry((row.kind.workflow_rank(), row.name.to_lowercase()))
                .or_insert(row);
            let slot = &mut defaults[row.kind.workflow_rank() as usize];
            if slot.is_none() || (row.default && slot.is_some_and(|existing| !existing.default)) {
                *slot = Some(row);
            }
        }
        Self {
            by_id,
            by_kind_name,
            defaults,
        }
    }

    fn default_for(&self, kind: Status) -> Option<&'a Row> {
        self.defaults[kind.workflow_rank() as usize]
    }

    fn carried(&self, from: Option<&str>, lower_name: String, kind: Status) -> Option<&'a Row> {
        from.and_then(|id| self.by_id.get(id).copied().filter(|row| row.kind == kind))
            .or_else(|| {
                self.by_kind_name
                    .get(&(kind.workflow_rank(), lower_name))
                    .copied()
            })
            .or_else(|| self.default_for(kind))
    }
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

fn tickets(
    connection: &Connection,
    project: &str,
    source_rows: &[Row],
) -> Result<Vec<TransitionTicket>, Error> {
    let source_index = RowIndex::new(source_rows);
    let mut statement = connection.prepare_cached(
        "SELECT t.id, t.reference, t.status, t.trashed, t.project_status_id, t.type_id
           FROM tickets t WHERE t.project_id = ?1 ORDER BY t.number",
    )?;
    let raw = statement
        .query_map([project], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, bool>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    drop(statement);
    raw.into_iter()
        .map(|(id, reference, kind_str, trashed, stored, type_id)| {
            let kind: Status = kind_str.parse()?;
            let (shown, name) = match &stored {
                Some(stored_id) => {
                    let name = source_index
                        .by_id
                        .get(stored_id.as_str())
                        .map(|row| row.name.clone())
                        .or_else(|| name_of(connection, stored_id))
                        .unwrap_or(kind_str);
                    (Some(stored_id.clone()), name)
                }
                None if type_id.is_some() => {
                    let owner = owner_for_type(connection, Some(project), type_id.as_deref())?;
                    let displayed = connection
                        .prepare_cached(&format!("SELECT {}", default_sql("?1", "?2")))?
                        .query_row(params![owner, &kind_str], |row| {
                            row.get::<_, Option<String>>(0)
                        })?;
                    let name = displayed
                        .as_deref()
                        .and_then(|id| name_of(connection, id))
                        .unwrap_or(kind_str);
                    (displayed, name)
                }
                None => match source_index.default_for(kind) {
                    Some(row) => (Some(row.id.clone()), row.name.clone()),
                    None => (None, kind_str),
                },
            };
            Ok(TransitionTicket {
                id,
                reference,
                kind,
                trashed,
                stored,
                type_id,
                shown,
                name,
            })
        })
        .collect()
}

fn destination(
    ticket: &TransitionTicket,
    targets: &RowIndex<'_>,
    id: Option<&str>,
) -> (Option<String>, Option<String>) {
    let row = targets.carried(id, ticket.name.to_lowercase(), ticket.kind);
    let shown = row.map(|row| row.id.clone());
    let implicit = ticket.stored.is_none()
        && row.map(|row| row.id.as_str())
            == targets.default_for(ticket.kind).map(|row| row.id.as_str());
    let stored = if implicit { None } else { shown.clone() };
    (stored, shown)
}

fn fingerprint(value: impl Serialize) -> Result<String, Error> {
    // An equality token for a preview, including changes that leave the counts the same.
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(&value)?)))
}

fn mode(
    connection: &Connection,
    project: &str,
) -> Result<(Option<String>, Option<String>, bool), Error> {
    Ok(connection.query_row(
        "SELECT status_source, status_source_change, typed_tickets IS NOT NULL FROM projects WHERE id = ?1",
        [project],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?)
}

fn type_targets(
    connection: &Connection,
    project: &str,
    planned: Option<(ProjectStatusSource, bool)>,
    private_rows: &[Row],
    tickets: &[TransitionTicket],
) -> Result<HashMap<String, Vec<Row>>, Error> {
    let mut targets = HashMap::new();
    let expression = owner_sql_with_project_policy("?1", "?2", "?3", "?4");
    for type_id in tickets
        .iter()
        .filter_map(|ticket| ticket.type_id.as_deref())
    {
        if targets.contains_key(type_id) {
            continue;
        }
        let owner = match planned {
            Some((source, typed)) => {
                let legacy = match source {
                    ProjectStatusSource::Workspace => None,
                    ProjectStatusSource::Private => Some(project),
                    ProjectStatusSource::BuiltIn => Some("\0"),
                };
                connection
                    .prepare_cached(&format!("SELECT {expression}"))?
                    .query_row(
                        params![project, type_id, legacy, typed.then_some("types")],
                        |row| row.get::<_, Option<String>>(0),
                    )?
            }
            None => owner_for_type(connection, Some(project), Some(type_id))?,
        };
        let steps = if owner.as_deref() == Some(project) {
            private_rows.to_vec()
        } else {
            rows(connection, owner.as_deref())?
        };
        targets.insert(type_id.to_owned(), steps);
    }
    Ok(targets)
}

fn transition(
    connection: &Connection,
    project: &str,
    to: ProjectStatusSource,
) -> Result<Transition, Error> {
    projects::ensure_active(connection, project)?;
    let from = project_source(connection, project)?;
    let (previous_mode, change_id, previous_typed) = mode(connection, project)?;
    let has_types: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM ticket_types WHERE trashed = 0)",
        [],
        |row| row.get(0),
    )?;
    let typed = if from == to {
        previous_typed
    } else {
        to != ProjectStatusSource::Workspace && has_types
    };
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
        automations::load_definitions(connection, true, None)?
            .into_iter()
            .filter(|(_, definition)| {
                definition
                    .conditions
                    .iter()
                    .all(|condition| match condition {
                        Condition::Project { any_of } => any_of.iter().any(|id| id == project),
                        _ => true,
                    })
                    && definition.trigger.as_ref().is_some_and(|trigger| {
                        source_rows.iter().any(|row| trigger.names_status(&row.id))
                    })
            })
            .map(|(id, definition)| (id, definition.name))
            .collect()
    };
    let target_index = RowIndex::new(&target_rows);
    let mut affected_tickets = 0;
    let mut affected_trashed_tickets = 0;
    let mut remapped_tickets = 0;
    let mut samples = Vec::new();
    let current = tickets(connection, project, &source_rows)?;
    let typed_rows = type_targets(
        connection,
        project,
        Some((to, typed)),
        &target_rows,
        &current,
    )?;
    let typed_indexes: HashMap<_, _> = typed_rows
        .iter()
        .map(|(id, rows)| (id, RowIndex::new(rows)))
        .collect();
    let tickets = current
        .into_iter()
        .map(|ticket| {
            if from == to {
                let (stored, shown) = (ticket.stored.clone(), ticket.shown.clone());
                return (ticket, stored, shown);
            }
            let copied = (from == ProjectStatusSource::Workspace && copy.is_some())
                .then(|| ticket.shown.as_deref().map(|id| copy_id(project, id)))
                .flatten();
            let index = ticket
                .type_id
                .as_ref()
                .and_then(|id| typed_indexes.get(id))
                .unwrap_or(&target_index);
            let carried = copied
                .as_deref()
                .filter(|id| index.by_id.contains_key(id))
                .or(ticket.shown.as_deref());
            let (stored, shown) = destination(&ticket, index, carried);
            let name = shown
                .as_deref()
                .and_then(|id| index.by_id.get(id))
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
    drop(target_index);
    let fingerprint = fingerprint((
        project,
        from,
        to,
        &previous_mode,
        change_id,
        previous_typed,
        typed,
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
        previous_typed,
        typed,
        copy,
        target_rows,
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
    targets: &RowIndex<'_>,
    before_loop_max: i64,
    record_inbox: bool,
) -> Result<Option<i64>, Error> {
    if ticket.stored.as_deref() == stored {
        let same_implicit_name = stored.is_none()
            && ticket.name
                == shown
                    .and_then(|id| {
                        targets
                            .by_id
                            .get(id)
                            .map(|row| row.name.clone())
                            .or_else(|| name_of(connection, id))
                    })
                    .unwrap_or_else(|| ticket.kind.to_string());
        if ticket.shown.as_deref() == shown || same_implicit_name {
            return Ok(None);
        }
    }
    let original = ticket.shown.as_deref();
    // The trigger may see the new default already. Keep the Version's prior displayed value.
    write(connection, &ticket.id, ticket.kind, stored, None, None)?;
    if original != shown {
        let changed = connection
            .prepare_cached(
                "UPDATE record_versions SET project_status_id = ?1
                  WHERE kind = 'ticket' AND record_id = ?2 AND id > ?3",
            )?
            .execute(params![original, ticket.id, before_loop_max])?;
        if changed == 0 {
            connection
                .prepare_cached(
                    "INSERT INTO record_versions (kind, record_id, changed, title, body, status, project_status_id, trashed, device)
                       SELECT 'ticket', id, 'status', title, body, status, ?1, trashed, (SELECT origin FROM sync_capture)
                         FROM tickets WHERE id = ?2",
                )?
                .execute(params![original, ticket.id])?;
        }
    }
    let kind = ticket.kind.to_string();
    let history_number = history::record_status_with_context(
        connection,
        &ticket.id,
        (&kind, &kind),
        (None, None),
        (original, shown),
        false,
        record_inbox,
    )?;
    Ok(Some(history_number))
}

fn latest_status_history_batch(
    connection: &Connection,
    ticket_ids: &[&str],
) -> Result<HashMap<String, i64>, Error> {
    if ticket_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let ids_json = serde_json::to_string(ticket_ids)?;
    let mut statement = connection.prepare_cached(
        "SELECT ticket_id, number FROM (
             SELECT h.ticket_id, h.number,
                    ROW_NUMBER() OVER (PARTITION BY h.ticket_id ORDER BY h.timestamp DESC, h.number DESC) AS rn
               FROM json_each(?1) j
               JOIN visible_ticket_history h ON h.ticket_id = j.value AND h.kind = 'status'
         ) WHERE rn = 1",
    )?;
    let mut map = HashMap::with_capacity(ticket_ids.len());
    let mut rows = statement.query([ids_json])?;
    while let Some(row) = rows.next()? {
        map.insert(row.get(0)?, row.get(1)?);
    }
    Ok(map)
}

fn set_mode(
    connection: &Connection,
    project: &str,
    source: Option<&str>,
    change_id: Option<&str>,
    typed: bool,
) -> Result<(), Error> {
    connection.execute(
        "UPDATE projects SET status_source = ?1, status_source_change = ?2, typed_tickets = ?4 WHERE id = ?3",
        params![source, change_id, project, typed.then_some("types")],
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
        transition.typed,
    )?;
    let previous_actor = events::actor(connection)?;
    events::set_actor(connection, Some(Acting::StatusSetup))?;
    let mut moved = BTreeMap::new();
    {
        let before_loop_max: i64 = connection
            .prepare_cached("SELECT COALESCE(MAX(id), 0) FROM record_versions")?
            .query_row([], |row| row.get(0))?;
        let has_follows = has_ticket_follows(connection)?;
        let _origin_cache = crate::provenance::OriginContextGuard::enter(connection);
        let target_index = RowIndex::new(&transition.target_rows);
        let current = transition
            .tickets
            .iter()
            .map(|(ticket, _, _)| ticket.clone())
            .collect::<Vec<_>>();
        let type_targets =
            type_targets(connection, project, None, &transition.target_rows, &current)?;
        let type_indexes = type_targets
            .iter()
            .map(|(id, rows)| (id, RowIndex::new(rows)))
            .collect::<HashMap<_, _>>();
        for (ticket, stored, shown) in &transition.tickets {
            if let Some(history) = record_move(
                connection,
                ticket,
                stored.as_deref(),
                shown.as_deref(),
                ticket
                    .type_id
                    .as_ref()
                    .and_then(|id| type_indexes.get(id))
                    .unwrap_or(&target_index),
                before_loop_max,
                has_follows,
            )? && keep_receipt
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
    }
    events::set_actor(connection, previous_actor)?;
    let receipt = if keep_receipt {
        serde_json::to_string(&Receipt {
            change_id,
            previous_mode: transition.previous_mode,
            previous_typed: transition.previous_typed,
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

/// Only a person changes a Project's choice away from statuses that hold a review,
/// its own or those of the types it uses.
fn guard_reviews(connection: &Connection, project: &str, agent: Option<&str>) -> Result<(), Error> {
    if crate::workflows::outcomes::person_decides(connection, agent)? {
        return Ok(());
    }
    let mut steps = scope_rows(connection, project, project_source(connection, project)?)?;
    let types = connection
        .prepare("SELECT id FROM ticket_types WHERE trashed = 0")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for type_id in types {
        let owner = owner_for_type(connection, Some(project), Some(&type_id))?;
        steps.extend(rows(connection, owner.as_deref())?);
    }
    let ids: Vec<_> = steps.iter().map(|row| row.id.as_str()).collect();
    crate::workflows::outcomes::guard_review_steps(connection, agent, &ids)
}

pub(super) fn copy_for_edit(
    connection: &Connection,
    project: &str,
    agent: Option<&str>,
) -> Result<(), Error> {
    guard_reviews(connection, project, agent)?;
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
            if transition.preview.from != transition.preview.to {
                guard_reviews(scope, project, None)?;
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
            let (current, change_id, _) = mode(scope, project)?;
            if current.as_deref() != Some(change.preview.to.as_str())
                || change_id.as_deref() != Some(&fingerprint(&change.receipt)?)
                || configuration(scope, project)? != receipt.configuration
            {
                return Err(Error::ProjectStatus(
                    "the workflow changed after this choice; review its current statuses instead"
                        .into(),
                ));
            }
            guard_reviews(scope, project, None)?;
            let current_rows = scope_rows(scope, project, change.preview.to)?;
            let tickets = tickets(scope, project, &current_rows)?;
            if let Some(before_copy) = &receipt.before_copy {
                replace_definitions(
                    scope,
                    project,
                    before_copy.iter().map(|(row, trashed)| (row, *trashed)),
                )?;
            }
            set_mode(
                scope,
                project,
                receipt.previous_mode.as_deref(),
                None,
                receipt.previous_typed,
            )?;
            let restored_mode = project_source(scope, project)?;
            let restored = scope_rows(scope, project, restored_mode)?;
            let restored_index = RowIndex::new(&restored);
            let typed_rows = type_targets(scope, project, None, &restored, &tickets)?;
            let typed_indexes: HashMap<_, _> = typed_rows
                .iter()
                .map(|(id, rows)| (id, RowIndex::new(rows)))
                .collect();
            let candidate_ids: Vec<&str> = tickets
                .iter()
                .filter(|ticket| {
                    receipt.tickets.get(&ticket.id).is_some_and(|moved| {
                        moved.written_stored == ticket.stored && moved.written_shown == ticket.shown
                    })
                })
                .map(|ticket| ticket.id.as_str())
                .collect();
            let latest_history = latest_status_history_batch(scope, &candidate_ids)?;
            let previous_actor = events::actor(scope)?;
            events::set_actor(scope, Some(Acting::StatusSetup))?;
            {
                let before_loop_max: i64 = scope
                    .prepare_cached("SELECT COALESCE(MAX(id), 0) FROM record_versions")?
                    .query_row([], |row| row.get(0))?;
                let has_follows = has_ticket_follows(scope)?;
                let _origin_cache = crate::provenance::OriginContextGuard::enter(scope);
                for ticket in tickets {
                    let index = ticket
                        .type_id
                        .as_ref()
                        .and_then(|id| typed_indexes.get(id))
                        .unwrap_or(&restored_index);
                    let (stored, shown) = match receipt.tickets.get(&ticket.id) {
                        Some(moved)
                            if moved.written_stored == ticket.stored
                                && moved.written_shown == ticket.shown
                                && Some(moved.history)
                                    == latest_history.get(&ticket.id).copied() =>
                        {
                            let prior = moved.previous_stored.as_deref().and_then(|id| {
                                index
                                    .by_id
                                    .get(id)
                                    .copied()
                                    .filter(|row| row.kind == ticket.kind)
                            });
                            let shown = prior
                                .or_else(|| index.default_for(ticket.kind))
                                .map(|row| row.id.clone());
                            (prior.map(|row| row.id.clone()), shown)
                        }
                        _ => destination(&ticket, index, ticket.shown.as_deref()),
                    };
                    record_move(
                        scope,
                        &ticket,
                        stored.as_deref(),
                        shown.as_deref(),
                        index,
                        before_loop_max,
                        has_follows,
                    )?;
                }
            }
            events::set_actor(scope, previous_actor)
        })
    }
}
