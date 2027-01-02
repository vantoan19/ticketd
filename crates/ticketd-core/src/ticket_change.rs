//! The ticket change: the one place that decides what changing a ticket means.
//!
//! A ticket is changed through many entry points: [`Workspace::change_ticket`] for content,
//! status and placement; `add_tag`, `set_parent`, `add_dependency` and `set_plan` for one
//! thing each; the combined [`TicketChange`] of `apply_ticket_change`; a batch of them; and
//! the replayable `WriteRequest` that names each. They all do the same work in the same
//! order, and this module is where that order and the rules in it live:
//!
//! 1. the write scope resolves the Ticket reference and refuses a ticket in Trash;
//! 2. the ticket's own rules: a stale editor save, the external owner of its content, an
//!    archived Project or Plan, entering and leaving Duplicate;
//! 3. history and the inbox entry it makes;
//! 4. one read back of the changed ticket, however many steps the change had.
//!
//! The steps of a change are functions of a [`WriteScope`], so a combined change or a batch
//! makes all of its steps in one scope and reads each ticket once. The rules of the
//! relationship graphs (a dependency cycle, a valid hierarchy) stay with their graphs in
//! `relationships.rs` and `hierarchy.rs`; the entry points reach them from here.
//!
//! One thing still depends on the entry point, and is named by [`Mode`]: what leaving
//! Duplicate means.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::write_scope::{self, WriteScope};
use crate::{
    Activity, Error, Status, Ticket, TicketPatch, TicketTagGroupSelection, Workspace, activities,
    assigned_agent, device, document_links, duplicates, fields, hierarchy, history, hydrate, inbox,
    listed_ticket_from_row, plans, projects, provenance, read_ticket, readiness, relationships,
    source, statuses, tags, ticket_from_row,
};

impl WriteScope<'_> {
    /// The id of the ticket to change. The ticket must exist and not be in Trash.
    pub(crate) fn editable(&self, reference: &str) -> Result<String, Error> {
        let (id, trashed): (String, bool) = self
            .prepare_cached("SELECT id, trashed FROM tickets WHERE reference = ?1")?
            .query_row([reference], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?
            .ok_or_else(|| Error::NotFound(reference.to_owned()))?;
        if trashed {
            return Err(Error::Trashed(reference.to_owned()));
        }
        Ok(id)
    }

    /// The ticket to change, without its relationships. It must exist and not be in Trash.
    pub(crate) fn editable_ticket(&self, reference: &str) -> Result<Ticket, Error> {
        let ticket = self.ticket_even_if_trashed(reference)?;
        if ticket.trashed {
            return Err(Error::Trashed(ticket.reference));
        }
        Ok(ticket)
    }

    /// The id of a ticket that may be in Trash. Only a write that the Workspace allows on
    /// a ticket in Trash asks for this: restoring it, or detaching it from a visible
    /// ticket.
    pub(crate) fn even_if_trashed(&self, reference: &str) -> Result<String, Error> {
        relationships::id(self, reference)
    }

    /// The ticket, without its relationships, whether or not it is in Trash. For a rule that
    /// must be answered before the ticket is checked for editability.
    pub(crate) fn ticket_even_if_trashed(&self, reference: &str) -> Result<Ticket, Error> {
        self.prepare_cached(
            "SELECT id, reference, title, status, body, project_id, plan_id, trashed, number AS local_number FROM tickets WHERE reference = ?1",
        )?
        .query_row([reference], ticket_from_row)
        .optional()?
        .ok_or_else(|| Error::NotFound(reference.to_owned()))
    }

    /// Like [`Self::ticket_even_if_trashed`], selecting `project_status_id` and skipping
    /// the potentially large `body` column when the caller will neither compare nor check it.
    fn ticket_for_edit(
        &self,
        reference: &str,
        needs_body: bool,
    ) -> Result<(Ticket, Option<String>, Option<String>), Error> {
        let sql = if needs_body {
            "SELECT id, reference, title, status, body, project_id, plan_id, trashed, number AS local_number, project_status_id, type_id FROM tickets WHERE reference = ?1"
        } else {
            "SELECT id, reference, title, status, '' AS body, project_id, plan_id, trashed, number AS local_number, project_status_id, type_id FROM tickets WHERE reference = ?1"
        };
        self.prepare_cached(sql)?
            .query_row([reference], |row| {
                Ok((ticket_from_row(row)?, row.get(9)?, row.get(10)?))
            })
            .optional()?
            .ok_or_else(|| Error::NotFound(reference.to_owned()))
    }

    /// Refuse a ticket in Trash, for an id already resolved.
    pub(crate) fn ensure_editable(&self, id: &str) -> Result<(), Error> {
        ensure_editable(self, id)
    }
}

/// Refuse a ticket in Trash. Every ticket mutation checks this inside its write scope.
pub(crate) fn ensure_editable(connection: &Connection, id: &str) -> Result<(), Error> {
    let (trashed, reference): (bool, String) = connection
        .prepare_cached("SELECT trashed, reference FROM tickets WHERE id = ?1")?
        .query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))?;
    if trashed {
        return Err(Error::Trashed(reference));
    }
    Ok(())
}

/// A cohesive change applies each supplied edit in the order documented here.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TicketChange {
    #[serde(flatten)]
    pub patch: TicketPatch,
    #[serde(default)]
    pub activities: Vec<String>,
    #[serde(default)]
    pub add_tags: Vec<String>,
    #[serde(default)]
    pub remove_tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_tag_group: Option<TicketTagGroupSelection>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::deserialize_project_patch"
    )]
    pub parent: Option<Option<String>>,
    #[serde(default)]
    pub add_blockers: Vec<String>,
    #[serde(default)]
    pub remove_blockers: Vec<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Tickets moved and references that could not be restored during Undo.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanTicketMove {
    pub tickets: Vec<Ticket>,
    pub skipped: Vec<String>,
}

/// Whether a change is made on its own or as one of many in a batch.
///
/// Leaving Duplicate would drop which ticket the ticket duplicates. A change made on its
/// own is a deliberate act on one ticket, so it clears the link. A change in bulk is one
/// of a plan nobody is watching, so it is refused and the person removes the link first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// `change_ticket`, and everything built on it: clears the duplicate link.
    Single,
    /// A batch, and so the combined single-ticket change: refuses.
    Bulk,
    UndoDecision,
    /// The result of a step. `check_counts` says whether a check looked at all the
    /// linked work, where the Chat that gave it recorded what it saw.
    FinishWorkflowWork {
        check_counts: Option<bool>,
    },
    /// A person sends the ticket back to its check, whatever the step's outcomes are.
    CheckAgain,
}

/// How long a batch may take. It is one of the bounds on a request that came with batches
/// (CLI batch limits: size, operations, individual edits and time), so that a plan nobody is
/// watching cannot run without end; a batch that runs past it rolls back instead of
/// committing part of a plan. It is checked between operations, so one slow operation can
/// still overrun it. It is not derived from the connection's busy timeout, which also
/// happens to be 10 seconds: a batch holds the Workspace's write lock until it ends, so a
/// long one makes other writers wait, but this limit does not promise they stay under it.
const BATCH_TIME_LIMIT: Duration = Duration::from_secs(10);

/// The time a batch may take.
pub(crate) struct Deadline(Instant);

impl Deadline {
    pub(crate) fn from_now() -> Self {
        Self(Instant::now())
    }

    pub(crate) fn check(&self) -> Result<(), Error> {
        if self.0.elapsed() > BATCH_TIME_LIMIT {
            return Err(Error::InvalidBatch("time limit exceeded".into()));
        }
        Ok(())
    }
}

/// The tickets a batch has created so far, by the local name that later operations use
/// as `$name`.
pub(crate) type Names = HashMap<String, String>;

/// A reference as written in a batch: `$name` is a ticket created earlier in it.
pub(crate) fn resolve(names: &Names, reference: &str) -> Result<String, Error> {
    match reference.strip_prefix('$') {
        Some(name) => names
            .get(name)
            .cloned()
            .ok_or_else(|| Error::InvalidBatch(format!("unknown local name '{name}'"))),
        None => Ok(reference.into()),
    }
}

/// Make a change in one write scope and read `reference` back once at the end.
pub(crate) fn commit(
    connection: &Connection,
    reference: &str,
    change: impl FnOnce(&WriteScope<'_>) -> Result<(), Error>,
) -> Result<Ticket, Error> {
    write_scope::run(connection, |scope| {
        change(scope)?;
        read_ticket(scope, reference)
    })
}

/// The longest title a new or changed ticket may have. Titles already stored stay valid.
pub(crate) const MAX_TITLE: usize = 1000;

/// The trimmed title. A write checks this before it enters the write scope, so a bad
/// title is refused at once instead of after waiting for another writer's lock. A title
/// is one non-empty line of at most [`MAX_TITLE`] characters.
fn non_empty_title(title: &str) -> Result<&str, Error> {
    let title = title.trim();
    if title.is_empty() {
        return Err(Error::EmptyTitle);
    }
    if title.contains(['\n', '\r']) {
        return Err(Error::TitleNotOneLine);
    }
    if title.chars().count() > MAX_TITLE {
        return Err(Error::TitleTooLong(MAX_TITLE));
    }
    Ok(title)
}

/// A title taken from another system, made to fit the rules above instead of refused:
/// line breaks (and the space around them) become one space, and a title over
/// [`MAX_TITLE`] characters is cut there. An import must not fail over how the provider
/// wrote a title; the full title stays at the provider. Blank stays blank, so the caller
/// can fall back to something else.
pub(crate) fn imported_title(title: &str) -> String {
    let mut one_line = String::with_capacity(title.len());
    for (index, line) in title
        .split(['\n', '\r'])
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .enumerate()
    {
        if index > 0 {
            one_line.push(' ');
        }
        one_line.push_str(line);
    }
    one_line
        .chars()
        .take(MAX_TITLE)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

/// A new ticket, in a project and a Plan if given, constructed directly from its known
/// initial row state without running full relationship hydration.
pub(crate) fn create(
    scope: &WriteScope<'_>,
    title: &str,
    project_id: Option<&str>,
    plan_id: Option<&str>,
) -> Result<Ticket, Error> {
    let title = non_empty_title(title)?;
    if let Some(id) = project_id {
        projects::ensure_active_id(scope, id)?;
    }
    if let Some(id) = plan_id {
        plans::ensure_active(scope, id)?;
    }
    let id = Uuid::new_v4().to_string();
    let reference = device::issue_reference(scope)?;
    let project_status = statuses::default_ref_of(scope, project_id, Status::Todo)?;
    let status_id = project_status.as_ref().map(|status| status.id.as_str());
    scope
        .prepare_cached(
            "INSERT INTO tickets (id, reference, title, status, project_id, plan_id, project_status_id) VALUES (?1, ?2, ?3, 'Todo', ?4, ?5, ?6)",
        )?
        .execute(params![id, reference, title, project_id, plan_id, status_id])?;
    if let Some(project_id) = project_id {
        history::record(scope, &id, "project", "", project_id, None)?;
    }
    if let Some(plan_id) = plan_id {
        history::record(scope, &id, "plan", "", plan_id, None)?;
    }
    let (local_number, updated_at): (i64, Option<String>) = scope
        .prepare_cached("SELECT number, updated_at FROM tickets WHERE id = ?1")?
        .query_row([&id], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(Ticket {
        id,
        local_number: Some(local_number),
        trashed: false,
        reference,
        title: title.to_owned(),
        status: Status::Todo,
        project_status,
        assigned_agent: None,
        ticket_type: None,
        type_instructions: None,
        place: None,
        fields: Vec::new(),
        status_history_number: None,
        body: String::new(),
        updated_at,
        latest_update: None,
        tags: Vec::new(),
        plan_id: plan_id.map(str::to_owned),
        project_id: project_id.map(str::to_owned),
        availability: readiness::judge(Status::Todo, false, false, std::iter::empty()).indicator(),
        prerequisites: Vec::new(),
        duplicate_of: None,
        duplicates: Vec::new(),
        duplicate_redirect: None,
        source: None,
        publication: None,
        parent: None,
        children: Vec::new(),
    })
}

/// Per-batch memoization for facts that stay constant while one batch transaction runs:
/// verified active projects and plans, effective status rows and field definitions by
/// project, tickets created in this batch with no field values yet, whether any externally
/// owned tickets exist, whether this connection is a command-line connection, whether all
/// body-link derived tables are empty, ensured tag-name group memberships, and whether
/// any `ticket_follows` rows exist.
#[derive(Default)]
pub(crate) struct BatchContext {
    active_projects: HashSet<String>,
    active_plans: HashSet<String>,
    status_rows: HashMap<Option<String>, Vec<statuses::Row>>,
    field_defs: HashMap<Option<String>, Vec<fields::Def>>,
    known_empty_fields: HashSet<String>,
    new_tickets_with_type: HashSet<String>,
    has_external_tickets: Option<bool>,
    from_command_line: Option<bool>,
    body_links_empty: Option<bool>,
    tag_groups: HashMap<String, Option<String>>,
    has_ticket_follows: Option<bool>,
}

fn body_has_link_triggers(body: &str) -> bool {
    body.contains("T-") || body.contains("ticketd://") || body.contains('&') || body.contains('\\')
}

impl BatchContext {
    fn ensure_active_project(
        &mut self,
        scope: &WriteScope<'_>,
        project_id: &str,
    ) -> Result<(), Error> {
        if !self.active_projects.contains(project_id) {
            projects::ensure_active_id(scope, project_id)?;
            self.active_projects.insert(project_id.to_owned());
        }
        Ok(())
    }

    fn status_rows(
        &mut self,
        scope: &WriteScope<'_>,
        project_id: Option<&str>,
    ) -> Result<&[statuses::Row], Error> {
        let key = project_id.map(str::to_owned);
        let rows = match self.status_rows.entry(key) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(statuses::rows_for_project(scope, project_id)?),
        };
        Ok(rows.as_slice())
    }

    fn field_defs(
        &mut self,
        scope: &WriteScope<'_>,
        project_id: Option<&str>,
    ) -> Result<&[fields::Def], Error> {
        let key = project_id.map(str::to_owned);
        let defs = match self.field_defs.entry(key) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(fields::available_defs(scope, project_id)?),
        };
        Ok(defs.as_slice())
    }

    fn project_todo_status(
        &mut self,
        scope: &WriteScope<'_>,
        project_id: Option<&str>,
    ) -> Result<Option<crate::ProjectStatusRef>, Error> {
        if let Some(id) = project_id {
            self.ensure_active_project(scope, id)?;
        }
        Ok(statuses::default_ref_in(
            self.status_rows(scope, project_id)?,
            Status::Todo,
        ))
    }

    fn has_external_tickets(&mut self, scope: &WriteScope<'_>) -> Result<bool, Error> {
        if let Some(has) = self.has_external_tickets {
            return Ok(has);
        }
        let has: bool = scope
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM external_ownership WHERE authority = 'external')",
            )?
            .query_row([], |row| row.get(0))?;
        self.has_external_tickets = Some(has);
        Ok(has)
    }

    fn is_from_command_line(&mut self, scope: &WriteScope<'_>) -> Result<bool, Error> {
        if let Some(cli) = self.from_command_line {
            return Ok(cli);
        }
        let cli = provenance::from_command_line(scope)?;
        self.from_command_line = Some(cli);
        Ok(cli)
    }

    fn body_links_empty(&mut self, scope: &WriteScope<'_>) -> Result<bool, Error> {
        if let Some(empty) = self.body_links_empty {
            return Ok(empty);
        }
        let empty: bool = scope
            .prepare_cached(
                "SELECT NOT EXISTS(SELECT 1 FROM embedded_attachments)
                    AND NOT EXISTS(SELECT 1 FROM artifact_references WHERE via = 'text')
                    AND NOT EXISTS(SELECT 1 FROM numeric_mentions)
                    AND NOT EXISTS(SELECT 1 FROM backlink_passages)
                    AND NOT EXISTS(SELECT 1 FROM context_mentions)",
            )?
            .query_row([], |row| row.get(0))?;
        self.body_links_empty = Some(empty);
        Ok(empty)
    }

    fn has_ticket_follows(&mut self, scope: &WriteScope<'_>) -> Result<bool, Error> {
        if let Some(has) = self.has_ticket_follows {
            return Ok(has);
        }
        let has: bool = scope
            .prepare_cached("SELECT EXISTS(SELECT 1 FROM ticket_follows)")?
            .query_row([], |row| row.get(0))?;
        self.has_ticket_follows = Some(has);
        Ok(has)
    }
}

/// Like [`create`], reusing a pre-reserved reference and per-batch project/status cache,
/// and optionally deferring the post-insert `number`/`updated_at` read for batch hydration.
pub(crate) fn create_in_batch(
    scope: &WriteScope<'_>,
    title: &str,
    project_id: Option<&str>,
    reference: String,
    defer_meta: bool,
    ctx: &mut BatchContext,
) -> Result<Ticket, Error> {
    let title = non_empty_title(title)?;
    let project_status = ctx.project_todo_status(scope, project_id)?;
    let id = Uuid::new_v4().to_string();
    let status_id = project_status.as_ref().map(|status| status.id.as_str());
    scope
        .prepare_cached(
            "INSERT INTO tickets (id, reference, title, status, project_id, plan_id, project_status_id) VALUES (?1, ?2, ?3, 'Todo', ?4, NULL, ?5)",
        )?
        .execute(params![id, reference, title, project_id, status_id])?;
    ctx.known_empty_fields.insert(id.clone());
    if let Some(project_id) = project_id {
        history::record(scope, &id, "project", "", project_id, None)?;
    }
    let (local_number, updated_at) = if defer_meta {
        (None, None)
    } else {
        let (number, updated_at): (i64, Option<String>) = scope
            .prepare_cached("SELECT number, updated_at FROM tickets WHERE id = ?1")?
            .query_row([&id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        (Some(number), updated_at)
    };
    Ok(Ticket {
        id,
        local_number,
        trashed: false,
        reference,
        title: title.to_owned(),
        status: Status::Todo,
        project_status,
        assigned_agent: None,
        ticket_type: None,
        type_instructions: None,
        place: None,
        fields: Vec::new(),
        status_history_number: None,
        body: String::new(),
        updated_at,
        latest_update: None,
        tags: Vec::new(),
        plan_id: None,
        project_id: project_id.map(str::to_owned),
        availability: readiness::judge(Status::Todo, false, false, std::iter::empty()).indicator(),
        prerequisites: Vec::new(),
        duplicate_of: None,
        duplicates: Vec::new(),
        duplicate_redirect: None,
        source: None,
        publication: None,
        parent: None,
        children: Vec::new(),
    })
}

/// Effective field changes observed by [`edit`] for autonomous Chat linking.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct PatchAutoLinkDelta {
    pub(crate) status_changed: bool,
    pub(crate) other_ticket_field_changed: bool,
    pub(crate) added_to_plan: Option<String>,
    pub(crate) decision_activity: Option<Activity>,
}

/// Change a ticket's content, status, project or Plan.
pub(crate) fn edit(
    scope: &WriteScope<'_>,
    reference: &str,
    patch: &TicketPatch,
    mode: Mode,
) -> Result<PatchAutoLinkDelta, Error> {
    edit_returning_id(scope, reference, patch, mode, None).map(|(_, delta)| delta)
}

fn edit_returning_id(
    scope: &WriteScope<'_>,
    reference: &str,
    patch: &TicketPatch,
    mode: Mode,
    mut ctx: Option<&mut BatchContext>,
) -> Result<(String, PatchAutoLinkDelta), Error> {
    let title = patch.title.as_deref().map(non_empty_title).transpose()?;
    let needs_body = patch.body.is_some() || patch.expected_body.is_some();
    let (found, stored_status_id, stored_type_id) = scope.ticket_for_edit(reference, needs_body)?;
    if !matches!(mode, Mode::FinishWorkflowWork { .. })
        && (patch.outcome.is_some()
            || patch.status.is_some()
            || patch.project_status.is_some()
            || patch.ticket_type.is_some()
            || patch.project_id.is_some()
            || patch.plan_id.is_some())
    {
        crate::workflow_runs::guard_direct_move(scope, &found.id)?;
    }
    let type_id = crate::workflows::target_type(scope, stored_type_id.as_deref(), patch)?;
    let decision = if let Some(choice) = &patch.outcome {
        if patch.status.is_some()
            || patch.project_status.is_some()
            || patch.project_id.is_some()
            || patch.ticket_type.is_some()
            || patch.plan_id.is_some()
        {
            return Err(Error::ProjectStatus(
                "Choose one outcome or status change.".into(),
            ));
        }
        let latest = read_ticket(scope, reference)?;
        if latest.status == Status::InReview {
            crate::workflows::outcomes::guard_review(
                scope,
                &latest.id,
                reference,
                patch.editing_agent.as_deref(),
            )?;
        }
        if latest
            .project_status
            .as_ref()
            .is_some_and(|status| status.id == statuses::NEEDS_INFO_STATUS_ID)
            && !crate::workflows::outcomes::person_decides(scope, patch.editing_agent.as_deref())?
        {
            return Err(Error::ProjectStatus(format!(
                "{reference} waits for a person's answer"
            )));
        }
        let mut selected = crate::workflows::outcomes::choose(scope, &latest, choice)?;
        crate::plan_reviews::past_review(
            scope,
            &latest,
            patch.editing_agent.as_deref(),
            match mode {
                Mode::FinishWorkflowWork { check_counts } => check_counts,
                _ => None,
            },
            &mut selected.destination,
        )?;
        Some(selected)
    } else {
        None
    };
    let asked = if let Some(decision) = &decision {
        Some(Asked {
            kind: decision.destination.kind,
            id: (!decision.destination.id.starts_with("builtin-"))
                .then(|| decision.destination.id.clone()),
        })
    } else if mode == Mode::UndoDecision
        && patch.project_status.as_deref() == Some(statuses::NEEDS_INFO_STATUS_ID)
    {
        Some(Asked {
            kind: Status::Todo,
            id: patch.project_status.clone(),
        })
    } else {
        asked_status(scope, &found, patch, type_id.as_deref(), ctx.as_deref_mut())?
    };
    // An Agent stops at Needs info with its question, or not at all.
    if mode != Mode::UndoDecision
        && asked.as_ref().and_then(|asked| asked.id.as_deref())
            == Some(statuses::NEEDS_INFO_STATUS_ID)
        && stored_status_id.as_deref() != Some(statuses::NEEDS_INFO_STATUS_ID)
        && patch
            .outcome
            .as_ref()
            .and_then(|outcome| outcome.words.as_deref())
            .is_none_or(|words| words.trim().is_empty())
        && !crate::workflows::outcomes::person_decides(scope, patch.editing_agent.as_deref())?
    {
        return Err(Error::ProjectStatus(format!(
            "{reference} needs a question to wait at Needs info. Give it with your step's result: \
             ticketd work finish {reference} --outcome \"NAME\" --brief \"Your question\""
        )));
    }
    if mode == Mode::Bulk {
        refuse_leaving_duplicate(scope, &found, asked.as_ref().map(|asked| asked.kind))?;
    }
    if found.trashed {
        return Err(Error::Trashed(found.reference));
    }
    let ticket = found;
    let original_status_id = stored_status_id.clone();
    // A refusal below rolls this back with the rest of the write.
    let reassigned = assigned_agent::change(scope, &ticket.id, reference, patch)?;
    let type_changed = type_id != stored_type_id;
    let initial_status = if asked.is_some()
        && (patch.project_id.is_none() || patch.expected_project_status.is_some())
    {
        let shown = match &stored_status_id {
            Some(id) => Some(id.clone()),
            None => match ctx.as_deref_mut() {
                Some(ctx) if stored_type_id.is_none() => statuses::default_id_in(
                    ctx.status_rows(scope, ticket.project_id.as_deref())?,
                    ticket.status,
                ),
                _ => statuses::default_status_for_type(
                    scope,
                    ticket.project_id.as_deref(),
                    stored_type_id.as_deref(),
                    ticket.status,
                )?,
            },
        };
        Some((stored_status_id, shown))
    } else {
        None
    };
    let shown = initial_status
        .as_ref()
        .and_then(|(_, shown)| shown.as_ref());
    let stale = |new: &Option<String>, expected: &Option<String>, stored: &str| {
        new.is_some()
            && expected
                .as_deref()
                .is_some_and(|expected| expected != stored)
    };
    // An editor that sends the values it loaded is refused when someone else has since
    // changed them (ADR 0015). A caller that omits them overwrites.
    if stale(&patch.title, &patch.expected_title, &ticket.title)
        || (asked.is_some()
            && (patch
                .expected_status
                .is_some_and(|expected| expected != ticket.status)
                || patch
                    .expected_project_status
                    .as_ref()
                    .is_some_and(|expected| Some(expected) != shown)))
        || stale(&patch.body, &patch.expected_body, &ticket.body)
    {
        return Err(Error::TicketChanged(reference.to_owned()));
    }
    if let Some(expected) = patch.expected_status_history_number
        && asked.is_some()
        && last_status_change(scope, &ticket.id)?.unwrap_or(0) != expected
    {
        return Err(Error::TicketChanged(reference.to_owned()));
    }
    let changing_home = type_changed
        || patch
            .project_id
            .as_ref()
            .is_some_and(|id| id != &ticket.project_id);
    if (ticket.status == Status::InReview
        && asked.as_ref().is_some_and(|asked| {
            asked.kind != ticket.status || asked.id.as_ref().is_some_and(|id| Some(id) != shown)
        }))
        || changing_home
        || patch
            .plan_id
            .as_ref()
            .is_some_and(|plan| plan != &ticket.plan_id)
    {
        crate::workflows::outcomes::guard_review(
            scope,
            &ticket.id,
            reference,
            patch.editing_agent.as_deref(),
        )?;
    }
    let check_source = match ctx.as_deref_mut() {
        Some(ctx) => ctx.has_external_tickets(scope)?,
        None => true,
    };
    if check_source {
        source::guard_change(
            scope,
            &ticket,
            title,
            patch.body.as_deref(),
            asked.as_ref().map_or(ticket.status, |asked| asked.kind),
        )?;
    }
    if let Some(Some(plan)) = &patch.plan_id
        && ticket.plan_id.as_deref() != Some(plan)
    {
        crate::plan_reviews::guard_join(scope, plan, patch.editing_agent.as_deref())?;
    }
    if let Some(ref plan_id) = patch.plan_id {
        set_plan(
            scope,
            &ticket,
            plan_id.as_deref(),
            patch.editing_agent.as_deref(),
            ctx.as_deref_mut(),
        )?;
    }
    if let Some(Some(project)) = &patch.project_id
        && ticket.project_id.as_deref() != Some(project)
    {
        match ctx.as_deref_mut() {
            Some(ctx) => ctx.ensure_active_project(scope, project)?,
            None => projects::ensure_active_id(scope, project)?,
        }
    }
    if changing_home
        && let Some(target) = &asked
        && target.kind != ticket.status
    {
        if target.kind == Status::Duplicate {
            return Err(Error::DuplicateNeedsCanonical);
        }
        if ticket.status == Status::Duplicate {
            duplicates::clear(scope, &ticket.id, patch.editing_agent.as_deref())?;
        }
    }
    if mode != Mode::UndoDecision
        && mode != Mode::CheckAgain
        && let Some(next) = &asked
        && decision.is_none()
        && crate::workflows::outcomes::status_is_configured(
            scope,
            &ticket,
            original_status_id.as_deref(),
            stored_type_id.as_deref(),
        )?
    {
        let ticket = read_ticket(scope, reference)?;
        if let Some(place) = &ticket.place {
            let next_id = if let Some(id) = &next.id {
                id.clone()
            } else if next.kind == ticket.status {
                place.step.id.clone()
            } else {
                let project = patch.project_id.as_ref().unwrap_or(&ticket.project_id);
                statuses::default_status_for_type(
                    scope,
                    project.as_deref(),
                    type_id.as_deref(),
                    next.kind,
                )?
                .unwrap_or_else(|| crate::workflows::builtin_status_id(next.kind))
            };
            let next_kind = statuses::kind_of(scope, &next_id)?.unwrap_or(next.kind);
            let leaving = next_kind != ticket.status || next_id != place.step.id;
            let waiting = place.step.id == statuses::NEEDS_INFO_STATUS_ID;
            let allowed = next.kind == Status::Canceled
                || (!waiting && place.ways.iter().any(|way| way.to.id == next_id));
            if leaving && (waiting || place.step.only_outcomes) && !allowed {
                if waiting {
                    return Err(Error::ProjectStatus(format!(
                        "{} is waiting for an answer",
                        ticket.reference
                    )));
                }
                return Err(crate::workflows::outcomes::refused(&ticket, &place.ways));
            }
        }
    }
    let home_move = if patch.project_id.is_some() || patch.ticket_type.is_some() {
        crate::workflows::change_home(
            scope,
            &ticket,
            patch,
            type_id.clone(),
            asked
                .as_ref()
                .map(|asked| (asked.kind, asked.id.as_deref())),
        )?
    } else {
        None
    };
    let home_moved = home_move.unwrap_or_default();
    // Re-read only after a Project move, which can give the ticket a status of its own.
    struct StatusWrite {
        stored: Option<String>,
        before: Option<String>,
        after: Option<String>,
    }
    let project = patch.project_id.as_ref().unwrap_or(&ticket.project_id);
    let mut status = ticket.status;
    let mut status_write: Option<StatusWrite> = None;
    let moved = if let Some(asked) = asked.filter(|_| home_move.is_none()) {
        let (mut stored, before) = if patch.project_id.is_some() {
            statuses::of_ticket(scope, &ticket.id)?
        } else {
            match initial_status {
                Some(pair) => pair,
                None => statuses::of_ticket(scope, &ticket.id)?,
            }
        };
        let mut after = before.clone();
        if asked.id.is_some() || asked.kind != ticket.status {
            stored = match asked.id {
                Some(id) => Some(id),
                None => match ctx.as_deref_mut() {
                    Some(ctx) if type_id.is_none() => statuses::default_id_in(
                        ctx.status_rows(scope, project.as_deref())?,
                        asked.kind,
                    ),
                    _ => statuses::default_status_for_type(
                        scope,
                        project.as_deref(),
                        type_id.as_deref(),
                        asked.kind,
                    )?,
                },
            };
            after = stored.clone();
            status = match &stored {
                Some(id) if asked.kind == Status::Todo => {
                    statuses::kind_of(scope, id)?.unwrap_or(asked.kind)
                }
                _ => asked.kind,
            };
        }
        let moved = status != ticket.status || after != before;
        status_write = Some(StatusWrite {
            stored,
            before,
            after,
        });
        moved
    } else {
        false
    };
    // In the Project the ticket is in after this change.
    let values_changed = if patch.fields.is_empty() && patch.expected_fields.is_empty() {
        false
    } else if let Some(ctx) = ctx.as_deref_mut() {
        let known_empty = ctx.known_empty_fields.contains(&ticket.id);
        let of_project = ctx.field_defs(scope, project.as_deref())?;
        let changed = fields::change_with_defs(
            scope,
            (&ticket.id, reference, project.as_deref()),
            of_project,
            known_empty,
            &patch.fields,
            &patch.expected_fields,
            patch.editing_agent.as_deref(),
        )?;
        if changed {
            ctx.known_empty_fields.remove(&ticket.id);
        }
        changed
    } else {
        fields::change(
            scope,
            &ticket.id,
            reference,
            project.as_deref(),
            &patch.fields,
            &patch.expected_fields,
            patch.editing_agent.as_deref(),
        )?
    };
    let mut delta = PatchAutoLinkDelta {
        decision_activity: None,
        status_changed: moved || home_moved,
        other_ticket_field_changed: values_changed
            || reassigned
            || type_changed
            || (patch.ticket_type.is_some() && home_move.is_some())
            || title.is_some_and(|new| new != ticket.title)
            || patch.body.as_deref().is_some_and(|new| new != ticket.body)
            || patch
                .project_id
                .as_ref()
                .is_some_and(|new| new.as_deref() != ticket.project_id.as_deref()),
        added_to_plan: patch
            .plan_id
            .as_ref()
            .and_then(|new| new.as_deref())
            .filter(|new| Some(*new) != ticket.plan_id.as_deref())
            .map(str::to_owned),
    };
    if status != ticket.status {
        if status == Status::Duplicate {
            return Err(Error::DuplicateNeedsCanonical);
        }
        if ticket.status == Status::Duplicate {
            // Only a change on its own gets here: a bulk one was refused above.
            duplicates::clear(scope, &ticket.id, patch.editing_agent.as_deref())?;
        }
    }
    let review_notification = if status != ticket.status && status == Status::InReview {
        let to = status_write
            .as_ref()
            .and_then(|write| write.after.as_deref());
        let person = scope
            .prepare_cached(
                "SELECT NOT EXISTS(SELECT 1 FROM workflow_steps s WHERE s.status_id = ?1
             AND json_extract(s.who, '$.kind') IN ('holder', 'agent', 'nobody'))",
            )?
            .query_row([to], |row| row.get::<_, bool>(0))?;
        person
            .then(|| inbox::ReviewNotificationBoundary::capture(scope))
            .transpose()?
    } else {
        None
    };
    if let Some(write) = &status_write {
        statuses::write(
            scope,
            &ticket.id,
            status,
            write.stored.as_deref(),
            title,
            patch.body.as_deref(),
        )?;
    } else if title.is_some() || patch.body.is_some() {
        scope
            .prepare_cached(
                "UPDATE tickets SET title = COALESCE(?1, title), body = COALESCE(?2, body) WHERE id = ?3",
            )?
            .execute(params![title, patch.body.as_deref(), ticket.id])?;
    }
    if let Some(body) = patch.body.as_deref()
        && body != ticket.body
    {
        let has_triggers = body_has_link_triggers(body);
        let skip_index = if has_triggers {
            if let Some(ctx) = ctx.as_mut() {
                ctx.body_links_empty = Some(false);
            }
            false
        } else {
            match ctx.as_mut() {
                Some(ctx) => ctx.body_links_empty(scope)?,
                None => false,
            }
        };
        if !skip_index {
            document_links::index_body(scope, &ticket.id, body)?;
        }
    }
    let status_ids = status_write.as_ref().map_or((None, None), |write| {
        (write.before.as_deref(), write.after.as_deref())
    });
    if let Some(notification) = review_notification {
        notification.record(
            scope,
            &ticket.id,
            &ticket.status.to_string(),
            patch.editing_agent.as_deref(),
            status_ids,
        )?;
        if patch.editing_agent.is_none()
            && let Some(number) = patch.expected_status_history_number
            && patch.expected_status == Some(ticket.status)
            && inbox::is_acting_local_person(scope)?
        {
            inbox::resume_review(scope, &ticket.id, number)?;
        }
    } else if moved {
        history::record_status_at(
            scope,
            &ticket.id,
            &ticket.status.to_string(),
            &status.to_string(),
            patch.editing_agent.as_deref(),
            None,
            status_ids,
        )?;
    }
    if moved {
        let local_person = patch.editing_agent.is_none() && inbox::is_acting_local_person(scope)?;
        crate::today::record_ticket_status(scope, &ticket.id, ticket.status, status, local_person)?;
    }
    // A move back to waiting (`CheckAgain`) follows a blocker that opened, whatever it became.
    if moved
        && mode != Mode::CheckAgain
        && mode != Mode::UndoDecision
        && let Some(step) = status_ids.1
    {
        crate::workflow_runs::guard_waiting(
            scope,
            (&ticket.id, reference),
            step,
            patch.editing_agent.as_deref(),
        )?;
    }
    if let Some(choice) = &patch.outcome {
        if !moved {
            return Err(Error::ProjectStatus(
                "An outcome must move the ticket to another status.".into(),
            ));
        }
        if let Some(words) = choice
            .words
            .as_deref()
            .filter(|words| !words.trim().is_empty())
        {
            delta.decision_activity = Some(post_update_by_id(
                scope,
                &ticket.id,
                words,
                patch.editing_agent.as_deref(),
            )?);
        }
        if let Some(result) = decision
            .as_ref()
            .and_then(|decision| decision.named.as_ref())
        {
            crate::provenance::record_workflow_result(
                scope,
                &ticket.id,
                delta.decision_activity.as_ref(),
                result,
            )?;
            if let Some(activity) = &delta.decision_activity {
                delta.decision_activity = Some(activities::get(scope, &ticket.id, &activity.id)?);
            }
        }
    }
    Ok((ticket.id, delta))
}

/// The status a patch asks for: a kind, and the Project status when one is named.
struct Asked {
    kind: Status,
    id: Option<String>,
}

/// Read the status a patch names, in the Project the ticket will be in.
fn asked_status(
    scope: &WriteScope<'_>,
    ticket: &Ticket,
    patch: &TicketPatch,
    type_id: Option<&str>,
    mut ctx: Option<&mut BatchContext>,
) -> Result<Option<Asked>, Error> {
    let project = patch
        .project_id
        .as_ref()
        .unwrap_or(&ticket.project_id)
        .as_deref();
    let kind = match patch.project_status.as_deref() {
        Some(text) => {
            let resolved = match (type_id, ctx.as_deref_mut()) {
                (None, Some(ctx)) => statuses::resolve_in(ctx.status_rows(scope, project)?, text)?,
                _ => statuses::resolve_for_type(scope, project, type_id, text)?,
            };
            match resolved {
                statuses::Named::Status { id, kind } => {
                    if patch.status.is_some_and(|other| other != kind) {
                        return Err(Error::ProjectStatus(format!(
                            "'{text}' is not a status of the kind also given"
                        )));
                    }
                    return Ok(Some(Asked { kind, id: Some(id) }));
                }
                statuses::Named::Kind(kind) => kind,
            }
        }
        None => match patch.status {
            Some(kind) => kind,
            None => return Ok(None),
        },
    };
    let mut id = None;
    // Undo goes back into review with the number of the decision it undoes, and
    // returns to the status the ticket left.
    if kind == Status::InReview
        && let Some(number) = patch.expected_status_history_number
    {
        let left: Option<String> = scope
            .prepare_cached(
                "SELECT from_status_id FROM ticket_history
                  WHERE number = ?1 AND ticket_id = ?2 AND from_value = 'In review'",
            )?
            .query_row(params![number, ticket.id], |row| row.get(0))
            .optional()?
            .flatten();
        if let Some(left) = left {
            let valid = match (type_id, ctx.as_deref_mut()) {
                (None, Some(ctx)) => {
                    statuses::belongs_in(ctx.status_rows(scope, project)?, &left, kind)
                }
                _ => statuses::belongs_for_type(scope, &left, project, type_id, kind)?,
            };
            if valid {
                id = Some(left);
            }
        }
    }
    // A command looks a name up first, so `Done` means the Project's status of that name.
    if id.is_none() {
        let from_cli = match ctx.as_deref_mut() {
            Some(ctx) => ctx.is_from_command_line(scope)?,
            None => provenance::from_command_line(scope)?,
        };
        if from_cli {
            id = match (type_id, ctx) {
                (None, Some(ctx)) => {
                    statuses::named_in(ctx.status_rows(scope, project)?, &kind.to_string())?
                }
                _ => statuses::named_in(
                    &statuses::rows_for_type(scope, project, type_id)?,
                    &kind.to_string(),
                )?,
            };
        }
    }
    Ok(Some(Asked { kind, id }))
}

fn set_plan(
    scope: &WriteScope<'_>,
    ticket: &Ticket,
    plan_id: Option<&str>,
    editing_agent: Option<&str>,
    ctx: Option<&mut BatchContext>,
) -> Result<(), Error> {
    let previous = ticket.plan_id.as_deref();
    if let Some(id) = plan_id {
        if plan_id == previous {
            if !ctx
                .as_deref()
                .is_some_and(|ctx| ctx.active_plans.contains(id))
            {
                let plan = plans::get(scope, id)?;
                if !plan.archived
                    && let Some(ctx) = ctx
                {
                    ctx.active_plans.insert(id.to_owned());
                }
            }
        } else {
            // Moving a ticket out of an archived Plan stays allowed; moving in is not.
            match ctx {
                Some(ctx) => {
                    if !ctx.active_plans.contains(id) {
                        plans::ensure_active(scope, id)?;
                        ctx.active_plans.insert(id.to_owned());
                    }
                }
                None => {
                    plans::ensure_active(scope, id)?;
                }
            }
        }
    }
    if plan_id != previous {
        scope
            .prepare_cached("UPDATE tickets SET plan_id = ?1 WHERE id = ?2")?
            .execute(params![plan_id, ticket.id])?;
        history::record(
            scope,
            &ticket.id,
            "plan",
            previous.unwrap_or(""),
            plan_id.unwrap_or(""),
            editing_agent,
        )?;
    }
    Ok(())
}

pub(crate) fn move_plan_tickets(
    connection: &Connection,
    references: Vec<String>,
    from_plan_id: Option<&str>,
    to_plan_id: Option<&str>,
    skip_conflicts: bool,
) -> Result<PlanTicketMove, Error> {
    if references.is_empty()
        || references.len() > 100
        || serde_json::to_vec(&(&references, from_plan_id, to_plan_id))?.len() > 1_048_576
    {
        return Err(Error::InvalidBatch(
            "supply 1 to 100 operations totaling at most 1 MiB".into(),
        ));
    }
    write_scope::run(connection, |scope| {
        let deadline = Deadline::from_now();
        let refs_json = serde_json::to_string(&references)?;
        let mut loaded: HashMap<String, (String, bool, Option<String>)> =
            HashMap::with_capacity(references.len());
        {
            let mut stmt = scope.prepare_cached(
                "SELECT reference, id, trashed, plan_id FROM tickets
                 WHERE reference IN (SELECT DISTINCT value FROM json_each(?1))",
            )?;
            let mut rows = stmt.query([&refs_json])?;
            while let Some(row) = rows.next()? {
                loaded.insert(row.get(0)?, (row.get(1)?, row.get(2)?, row.get(3)?));
            }
        }
        let mut plan_validated = false;
        let mut updated_ids = Vec::with_capacity(references.len());
        let mut moved_refs = Vec::with_capacity(references.len());
        let mut skipped = Vec::new();
        for reference in references {
            deadline.check()?;
            match loaded.get_mut(&reference) {
                Some((id, false, plan_id)) if plan_id.as_deref() == from_plan_id => {
                    if !plan_validated {
                        if let Some(target_id) = to_plan_id {
                            if to_plan_id == from_plan_id {
                                plans::get(scope, target_id)?;
                            } else {
                                plans::ensure_active(scope, target_id)?;
                            }
                        }
                        plan_validated = true;
                    }
                    if to_plan_id != plan_id.as_deref() {
                        crate::workflow_runs::guard_direct_move(scope, id)?;
                        crate::workflows::outcomes::guard_review(scope, id, &reference, None)?;
                        *plan_id = to_plan_id.map(str::to_owned);
                        updated_ids.push(id.clone());
                    }
                    moved_refs.push(reference);
                }
                Some(_) | None if skip_conflicts => {
                    skipped.push(reference);
                }
                Some((_, true, _)) => return Err(Error::Trashed(reference)),
                Some(_) => return Err(Error::TicketChanged(reference)),
                None => return Err(Error::NotFound(reference)),
            }
        }
        if !updated_ids.is_empty() {
            let ids_json = serde_json::to_string(&updated_ids)?;
            scope
                .prepare_cached(
                    "UPDATE tickets SET plan_id = ?1
                     WHERE id IN (SELECT value FROM json_each(?2))",
                )?
                .execute(params![to_plan_id, ids_json])?;
            scope
                .prepare_cached(
                    "INSERT INTO ticket_history (ticket_id, kind, from_value, to_value, editing_agent)
                     SELECT value, 'plan', ?1, ?2, NULL
                     FROM json_each(?3)
                     ORDER BY key",
                )?
                .execute(params![
                    from_plan_id.unwrap_or(""),
                    to_plan_id.unwrap_or(""),
                    ids_json,
                ])?;
        }
        let tickets = if moved_refs.is_empty() {
            Vec::new()
        } else {
            let refs_json = serde_json::to_string(&moved_refs)?;
            let sql = format!(
                "SELECT t.id, t.reference, t.title, t.status, t.body, t.project_id, t.plan_id, t.trashed, {}, t.number AS local_number \
                 FROM tickets t WHERE t.reference IN (SELECT value FROM json_each(?1))",
                readiness::indicator_sql("t"),
            );
            let mut stmt = scope.prepare_cached(&sql)?;
            let mut fetched = stmt
                .query_map([&refs_json], listed_ticket_from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            drop(stmt);
            hydrate::hydrate(scope, &mut fetched)?;
            let by_ref: HashMap<String, Ticket> = fetched
                .into_iter()
                .map(|ticket| (ticket.reference.clone(), ticket))
                .collect();
            let mut ordered = Vec::with_capacity(moved_refs.len());
            for reference in moved_refs {
                let ticket = by_ref
                    .get(&reference)
                    .cloned()
                    .ok_or(Error::NotFound(reference))?;
                ordered.push(ticket);
            }
            ordered
        };
        Ok(PlanTicketMove { tickets, skipped })
    })
}

/// Validates a new project assignment and records the membership change.
pub(crate) fn set_project(
    scope: &WriteScope<'_>,
    ticket_id: &str,
    current: Option<&str>,
    project_id: Option<&str>,
    agent: Option<&str>,
) -> Result<(), Error> {
    set_project_with_ctx(scope, ticket_id, current, project_id, agent, None)
}

fn set_project_with_ctx(
    scope: &WriteScope<'_>,
    ticket_id: &str,
    current: Option<&str>,
    project_id: Option<&str>,
    agent: Option<&str>,
    ctx: Option<&mut BatchContext>,
) -> Result<(), Error> {
    if project_id != current {
        if let Some(id) = project_id {
            match ctx {
                Some(ctx) => ctx.ensure_active_project(scope, id)?,
                None => projects::ensure_active_id(scope, id)?,
            }
        }
        statuses::set_project(scope, ticket_id, project_id)?;
        history::record(
            scope,
            ticket_id,
            "project",
            current.unwrap_or(""),
            project_id.unwrap_or(""),
            agent,
        )?;
    }
    Ok(())
}

/// The refusal that makes a bulk change differ from one on its own. It comes before every
/// other rule, so a Duplicate is told to lose its link first whatever else is wrong.
fn refuse_leaving_duplicate(
    scope: &WriteScope<'_>,
    current: &Ticket,
    status: Option<Status>,
) -> Result<(), Error> {
    let Some(status) = status else {
        return Ok(());
    };
    if current.status == Status::Duplicate && status != current.status {
        let duplicate_of = read_ticket(scope, &current.reference)?.duplicate_of;
        return Err(Error::InvalidBatch(format!(
            "{} is a duplicate{}; open it and remove the duplicate link before changing its status",
            current.reference,
            duplicate_of
                .map(|of| format!(" of {of}"))
                .unwrap_or_default()
        )));
    }
    Ok(())
}

/// Post an update on a ticket and tell the inbox.
pub(crate) fn post_update(
    scope: &WriteScope<'_>,
    reference: &str,
    content: &str,
    agent: Option<&str>,
) -> Result<Activity, Error> {
    let ticket_id = scope.editable(reference)?;
    post_update_by_id(scope, &ticket_id, content, agent)
}

/// Post an update on a ticket whose editability was already verified.
pub(crate) fn post_update_by_id(
    scope: &WriteScope<'_>,
    ticket_id: &str,
    content: &str,
    agent: Option<&str>,
) -> Result<Activity, Error> {
    post_update_by_id_with_inbox(scope, ticket_id, content, agent, true)
}

fn post_update_by_id_with_inbox(
    scope: &WriteScope<'_>,
    ticket_id: &str,
    content: &str,
    agent: Option<&str>,
    record_inbox: bool,
) -> Result<Activity, Error> {
    let activity = activities::add(scope, ticket_id, content, agent)?;
    if record_inbox {
        inbox::record(scope, ticket_id, "activity", &activity.id, content, agent)?;
    }
    Ok(activity)
}

/// The review decision and the exact status change and update it can undo.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendBackOutcome {
    pub ticket: Ticket,
    pub activity: Activity,
    pub(crate) status_history_number: Option<i64>,
}

pub(crate) fn last_status_change(scope: &WriteScope<'_>, id: &str) -> Result<Option<i64>, Error> {
    Ok(scope
        .prepare_cached(
            "SELECT MAX(number) FROM ticket_history WHERE ticket_id = ?1 AND kind = 'status'",
        )?
        .query_row([id], |row| row.get(0))?)
}

pub(crate) fn send_back(
    connection: &Connection,
    reference: &str,
    brief: &str,
    expected_status_history_number: i64,
) -> Result<SendBackOutcome, Error> {
    write_scope::run(connection, |scope| {
        let current = read_ticket(scope, reference)?;
        if current
            .place
            .as_ref()
            .is_some_and(|place| !place.step.outcomes.is_empty())
        {
            return Err(Error::ProjectStatus(
                "Use the outcomes from this person's review.".into(),
            ));
        }
        let _ = edit(
            scope,
            reference,
            &TicketPatch {
                expected_status: Some(Status::InReview),
                expected_status_history_number: Some(expected_status_history_number),
                status: Some(Status::InProgress),
                ..Default::default()
            },
            Mode::Single,
        )?;
        let activity = post_update(scope, reference, brief, None)?;
        let status_history_number = last_status_change(scope, &activity.ticket_id)?;
        Ok(SendBackOutcome {
            ticket: read_ticket(scope, reference)?,
            activity,
            status_history_number,
        })
    })
}

pub(crate) fn saved_send_back(
    connection: &Connection,
    reference: &str,
    send_request_id: &str,
) -> Result<(SendBackOutcome, i64), Error> {
    let saved: Option<(String, i64)> = connection
        .query_row(
            "SELECT outcome, json_extract(request, '$.expected_status_history_number')
             FROM request_outcomes WHERE id = ?1 AND json_extract(request, '$.operation') = 'send_back'",
            [send_request_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((outcome, review_number)) = saved
        && let crate::WriteResult::SendBack(sent) = serde_json::from_str(&outcome)?
        && sent.ticket.reference == reference
    {
        return Ok((sent, review_number));
    }
    Err(Error::TicketChanged(reference.to_owned()))
}

pub(crate) fn saved_review_handoff_decision(
    connection: &Connection,
    reference: &str,
    send_request_id: &str,
) -> Result<(SendBackOutcome, i64), Error> {
    if let Ok(sent) = saved_send_back(connection, reference, send_request_id) {
        return Ok(sent);
    }
    if let Ok(result) =
        crate::workflows::outcomes::saved_decision(connection, reference, send_request_id)
        && result.hands_off_review()
        && let (Some(activity), Some(review_number)) =
            (result.activity, result.previous_status_number)
    {
        return Ok((
            SendBackOutcome {
                ticket: result.ticket,
                activity,
                status_history_number: result.status_history_number,
            },
            review_number,
        ));
    }
    Err(Error::TicketChanged(reference.into()))
}

pub(crate) fn send_back_is_current(
    scope: &WriteScope<'_>,
    reference: &str,
    sent: &SendBackOutcome,
) -> Result<bool, Error> {
    let id = scope.editable(reference)?;
    Ok(sent.ticket.id == id
        && last_status_change(scope, &id)? == sent.status_history_number
        && activities::get(scope, &id, &sent.activity.id)? == sent.activity)
}

pub(crate) fn undo_send_back(
    connection: &Connection,
    reference: &str,
    sent: SendBackOutcome,
) -> Result<Ticket, Error> {
    write_scope::run(connection, |scope| {
        let id = scope.editable(reference)?;
        // The status may have returned to In progress since this decision. The same
        // status change and update must still be present before undoing either one.
        if !send_back_is_current(scope, reference, &sent)? {
            return Err(Error::TicketChanged(reference.into()));
        }
        let _ = edit(
            scope,
            reference,
            &TicketPatch {
                expected_status: Some(Status::InProgress),
                expected_status_history_number: sent.status_history_number,
                status: Some(Status::InReview),
                ..Default::default()
            },
            Mode::Single,
        )?;
        crate::chats::review_handoff::withdraw(scope, &sent.activity.id)?;
        activities::delete(scope, &id, &sent.activity.id)?;
        inbox::remove_activity_entries(scope, &id, &sent.activity.id)?;
        read_ticket(scope, reference)
    })
}

/// Apply every edit of a combined change to `reference` without reading the ticket back.
pub(crate) fn apply_edits(
    scope: &WriteScope<'_>,
    reference: &str,
    change: TicketChange,
    names: &Names,
    deadline: &Deadline,
    ctx: &mut BatchContext,
) -> Result<(String, PatchAutoLinkDelta), Error> {
    let agent = change.patch.editing_agent.as_deref();
    let mut defaults;
    let patch = if let Some(name) = change
        .patch
        .ticket_type
        .as_ref()
        .and_then(|value| value.as_deref())
        && names.values().any(|created| created == reference)
        && ctx.new_tickets_with_type.insert(reference.to_owned())
    {
        defaults = change.patch.clone();
        let created = read_ticket(scope, reference)?;
        crate::workflows::apply_type_defaults(scope, name, &created, &mut defaults)?;
        &defaults
    } else {
        &change.patch
    };
    let (id, delta) = edit_returning_id(scope, reference, patch, Mode::Bulk, Some(ctx))?;
    if !change.activities.is_empty() {
        let record_inbox = ctx.has_ticket_follows(scope)?;
        for note in &change.activities {
            deadline.check()?;
            post_update_by_id_with_inbox(scope, &id, note, agent, record_inbox)?;
        }
    }
    for tag in &change.add_tags {
        deadline.check()?;
        tags::add_by_id_cached(scope, &id, tag, agent, &mut ctx.tag_groups)?;
    }
    for tag in &change.remove_tags {
        deadline.check()?;
        tags::remove_by_id_cached(scope, &id, tag, agent, &ctx.tag_groups)?;
    }
    if let Some(selection) = &change.set_tag_group {
        deadline.check()?;
        selection.apply(scope, reference, agent)?;
    }
    if let Some(parent) = &change.parent {
        let parent = parent
            .as_deref()
            .map(|parent| resolve(names, parent))
            .transpose()?;
        hierarchy::set_parent(scope, reference, parent.as_deref(), agent)?;
    }
    if !change.remove_blockers.is_empty() {
        let record_inbox = ctx.has_ticket_follows(scope)?;
        relationships::remove_dependencies_for(
            scope,
            (reference, &id),
            &change.remove_blockers,
            names,
            agent,
            deadline,
            record_inbox,
        )?;
    }
    if !change.add_blockers.is_empty() {
        let record_inbox = ctx.has_ticket_follows(scope)?;
        relationships::add_dependencies_for(
            scope,
            (reference, &id),
            &change.add_blockers,
            names,
            agent,
            deadline,
            record_inbox,
        )?;
    }
    Ok((id, delta))
}

/// Make every edit of a combined change to `reference`, in this order: the patch, updates,
/// tags added then removed, the tag group's value, the parent, blockers removed then added.
/// Then read the ticket back once. A change that is part of a batch is made in bulk.
pub(crate) fn apply(
    scope: &WriteScope<'_>,
    reference: &str,
    change: TicketChange,
    names: &Names,
    deadline: &Deadline,
    ctx: &mut BatchContext,
) -> Result<(Ticket, PatchAutoLinkDelta), Error> {
    let (_, delta) = apply_edits(scope, reference, change, names, deadline, ctx)?;
    Ok((read_ticket(scope, reference)?, delta))
}

/// Emit auto-link observations for effective Ticket or Plan changes on an existing Ticket.
pub(crate) fn record_patch_auto_link(
    scope: &WriteScope<'_>,
    ticket: &Ticket,
    delta: &PatchAutoLinkDelta,
    has_status_flag: bool,
    has_activities: bool,
) -> Result<(), Error> {
    if delta.status_changed || delta.other_ticket_field_changed || has_activities {
        // Plan-batch restraint applies to creating Plan member Tickets, not qualifying edits to existing Tickets.
        let op = if has_status_flag {
            crate::chats::auto_link::AutoWriteOp::Status
        } else {
            crate::chats::auto_link::AutoWriteOp::TicketChange
        };
        crate::chats::auto_link::record_write(
            scope,
            crate::ChatLinkKind::Ticket,
            &ticket.id,
            Some(&ticket.reference),
            op,
            false,
            None,
        )?;
    }
    if let Some(plan_id) = delta.added_to_plan.as_deref() {
        crate::chats::auto_link::record_write(
            scope,
            crate::ChatLinkKind::Plan,
            plan_id,
            None,
            crate::chats::auto_link::AutoWriteOp::Plan,
            false,
            None,
        )?;
    }
    Ok(())
}

impl Workspace {
    /// The current destination of a review's Send back action.
    pub fn send_back_destination(&self, reference: &str) -> Result<String, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let ticket = read_ticket(connection, reference)?;
            let kind = Status::InProgress;
            Ok(
                statuses::default_ref_of(connection, ticket.project_id.as_deref(), kind)?
                    .map_or_else(|| kind.to_string(), |status| status.name),
            )
        })
    }

    /// Change one ticket with every edit of a [`TicketChange`], atomically. It is a batch
    /// of one: it has a batch's limits and refuses to leave Duplicate.
    pub fn apply_ticket_change(
        &mut self,
        reference: &str,
        change: TicketChange,
    ) -> Result<Ticket, Error> {
        let mut result = self.apply_batch(vec![crate::BatchOperation::Change {
            ticket: reference.into(),
            change: Box::new(change),
        }])?;
        result
            .pop()
            .ok_or_else(|| Error::InvalidBatch("missing result".into()))
    }

    pub fn create_ticket(&mut self, title: &str) -> Result<Ticket, Error> {
        self.create_ticket_in_project(title, None)
    }

    pub fn create_ticket_in_project(
        &mut self,
        title: &str,
        project_id: Option<&str>,
    ) -> Result<Ticket, Error> {
        self.create_ticket_in_context(title, project_id, None)
    }

    pub fn create_ticket_in_context(
        &mut self,
        title: &str,
        project_id: Option<&str>,
        plan_id: Option<&str>,
    ) -> Result<Ticket, Error> {
        self.create_ticket_with_fields(title, project_id, plan_id, Default::default())
    }

    /// Create a ticket and set field values on it, all or nothing.
    pub fn create_ticket_with_fields(
        &mut self,
        title: &str,
        project_id: Option<&str>,
        plan_id: Option<&str>,
        fields: std::collections::BTreeMap<String, serde_json::Value>,
    ) -> Result<Ticket, Error> {
        if !fields.is_empty() {
            return self.create_ticket_with_patch(
                title,
                project_id,
                plan_id,
                TicketPatch {
                    fields,
                    ..TicketPatch::default()
                },
            );
        }
        let title = non_empty_title(title)?;
        write_scope::run(&self.connection, |scope| {
            let ticket = create(scope, title, project_id, plan_id)?;
            crate::chats::auto_link::record_write(
                scope,
                crate::ChatLinkKind::Ticket,
                &ticket.id,
                Some(&ticket.reference),
                crate::chats::auto_link::AutoWriteOp::Any,
                plan_id.is_some(),
                plan_id,
            )?;
            Ok(ticket)
        })
    }

    /// Create a ticket with typed defaults and edits in a single transaction.
    pub fn create_ticket_with_patch(
        &mut self,
        title: &str,
        project_id: Option<&str>,
        plan_id: Option<&str>,
        mut patch: TicketPatch,
    ) -> Result<Ticket, Error> {
        let title = non_empty_title(title)?;
        patch.title.as_deref().map(non_empty_title).transpose()?;
        write_scope::run(&self.connection, |scope| {
            let created = create(scope, title, project_id, plan_id)?;
            if let Some(name) = patch.ticket_type.clone().flatten() {
                crate::workflows::apply_type_defaults(scope, &name, &created, &mut patch)?;
            }
            edit(scope, &created.reference, &patch, Mode::Single)?;
            let ticket = read_ticket(scope, &created.reference)?;
            crate::chats::auto_link::record_write(
                scope,
                crate::ChatLinkKind::Ticket,
                &ticket.id,
                Some(&ticket.reference),
                crate::chats::auto_link::AutoWriteOp::Any,
                plan_id.is_some(),
                plan_id,
            )?;
            Ok(ticket)
        })
    }

    /// Change a ticket on its own. Leaving Duplicate clears the duplicate link.
    pub fn change_ticket(&mut self, reference: &str, patch: TicketPatch) -> Result<Ticket, Error> {
        patch.title.as_deref().map(non_empty_title).transpose()?;
        write_scope::run(&self.connection, |scope| {
            let delta = edit(scope, reference, &patch, Mode::Single)?;
            let ticket = read_ticket(scope, reference)?;
            let named = patch.status.is_some() || patch.project_status.is_some();
            record_patch_auto_link(scope, &ticket, &delta, named, false)?;
            Ok(ticket)
        })
    }

    pub fn add_activity(
        &mut self,
        reference: &str,
        content: &str,
        agent: Option<&str>,
    ) -> Result<Activity, Error> {
        write_scope::run(&self.connection, |scope| {
            let activity = post_update(scope, reference, content, agent)?;
            crate::chats::auto_link::record_ticket_write(
                scope,
                &activity.ticket_id,
                crate::chats::auto_link::AutoWriteOp::Activity,
                false,
                None,
            )?;
            Ok(activity)
        })
    }
}
