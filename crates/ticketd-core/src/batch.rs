use std::collections::HashSet;

use crate::ticket_change::{self, Deadline, Names};
use crate::write_scope;
use crate::{ChatLinkKind, Error, Ticket, TicketChange, Workspace};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum BatchOperation {
    Create {
        name: String,
        title: String,
        project_id: Option<String>,
    },
    Change {
        ticket: String,
        change: Box<TicketChange>,
    },
}

impl Workspace {
    /// Apply a plan atomically. References prefixed with `$` refer to earlier creates.
    pub fn apply_batch(&mut self, operations: Vec<BatchOperation>) -> Result<Vec<Ticket>, Error> {
        self.apply_batch_following(operations, false)
    }

    /// Apply a plan atomically and, when `follow_created` is set, make the local person
    /// follow every ticket the plan creates in the same write. Following starts after the
    /// plan's own edits, so setting up a new ticket does not fill the inbox.
    pub fn apply_batch_following(
        &mut self,
        operations: Vec<BatchOperation>,
        follow_created: bool,
    ) -> Result<Vec<Ticket>, Error> {
        if operations.is_empty()
            || operations.len() > 100
            || serde_json::to_vec(&operations)
                .map_err(|e| Error::InvalidBatch(e.to_string()))?
                .len()
                > 1_048_576
        {
            return Err(Error::InvalidBatch(
                "supply 1 to 100 operations totaling at most 1 MiB".into(),
            ));
        }
        let edits: usize = operations
            .iter()
            .map(|operation| match operation {
                BatchOperation::Create { .. } => 1,
                BatchOperation::Change { change, .. } => {
                    1 + change.activities.len()
                        + change.add_tags.len()
                        + change.remove_tags.len()
                        + usize::from(change.set_tag_group.is_some())
                        + change.add_blockers.len()
                        + change.remove_blockers.len()
                }
            })
            .sum();
        if edits > 1000 {
            return Err(Error::InvalidBatch(
                "at most 1000 individual edits are allowed".into(),
            ));
        }
        write_scope::run(&self.connection, |scope| {
            let deadline = Deadline::from_now();
            let mut names = Names::new();
            let change_count = operations
                .iter()
                .filter(|op| matches!(op, BatchOperation::Change { .. }))
                .count();
            // Pre-compute per-index safety for deferring per-op `read_ticket` hydration.
            let mut defer_safe = vec![false; operations.len()];
            if change_count >= 2 {
                let mut later_has_rel = false;
                let mut later_changes_meta = false;
                let mut later_targets: HashSet<&str> = HashSet::new();
                for (index, op) in operations.iter().enumerate().rev() {
                    if let BatchOperation::Change { ticket, change } = op {
                        let own_has_rel = change.parent.is_some()
                            || !change.add_blockers.is_empty()
                            || !change.remove_blockers.is_empty();
                        defer_safe[index] = !later_has_rel
                            && !own_has_rel
                            && !later_targets.contains(ticket.as_str());
                        later_has_rel |= own_has_rel;
                        later_changes_meta |= change.patch.title.is_some()
                            || change.patch.status.is_some()
                            || change.patch.project_status.is_some();
                        later_targets.insert(ticket.as_str());
                    }
                }
                if later_changes_meta {
                    let raw_refs: Vec<&str> = operations
                        .iter()
                        .enumerate()
                        .filter_map(|(i, op)| match op {
                            BatchOperation::Change { ticket, .. }
                                if defer_safe[i] && !ticket.starts_with('$') =>
                            {
                                Some(ticket.as_str())
                            }
                            _ => None,
                        })
                        .collect();
                    let linked: HashSet<String> = if raw_refs.is_empty() {
                        HashSet::new()
                    } else {
                        let refs_json = serde_json::to_string(&raw_refs)?;
                        scope
                            .prepare_cached(
                                "SELECT t.reference FROM json_each(?1) j
                                   JOIN tickets t ON t.reference = j.value
                                  WHERE EXISTS (SELECT 1 FROM dependencies d WHERE d.dependent_id = t.id)
                                     OR EXISTS (SELECT 1 FROM ticket_parents p WHERE p.parent_id = t.id OR p.child_id = t.id)
                                     OR EXISTS (SELECT 1 FROM duplicate_tickets q WHERE q.source_id = t.id OR q.canonical_id = t.id)",
                            )?
                            .query_map([refs_json], |row| row.get(0))?
                            .collect::<Result<_, _>>()?
                    };
                    for (i, op) in operations.iter().enumerate() {
                        if let BatchOperation::Change { ticket, .. } = op
                            && defer_safe[i]
                            && (ticket.starts_with('$') || linked.contains(ticket.as_str()))
                        {
                            defer_safe[i] = false;
                        }
                    }
                }
            }
            let mut results: Vec<Option<Ticket>> = Vec::with_capacity(operations.len());
            let mut deferred: Vec<(usize, String)> = Vec::new();
            let mut created = Vec::new();
            let mut created_set = HashSet::new();
            let mut existing_changes = Vec::new();
            for (index, operation) in operations.into_iter().enumerate() {
                let can_defer = defer_safe[index];
                let result = (|| {
                    deadline.check()?;
                    match operation {
                        BatchOperation::Create {
                            name,
                            title,
                            project_id,
                        } => {
                            if name.is_empty() || name.starts_with('$') || names.contains_key(&name)
                            {
                                return Err(Error::InvalidBatch(format!(
                                    "invalid or duplicate local name '{name}'"
                                )));
                            }
                            let ticket =
                                ticket_change::create(scope, &title, project_id.as_deref(), None)?;
                            names.insert(name, ticket.reference.clone());
                            created_set.insert(ticket.id.clone());
                            created.push(ticket.id.clone());
                            Ok(Some(ticket))
                        }
                        BatchOperation::Change { ticket, change } => {
                            let reference = ticket_change::resolve(&names, &ticket)?;
                            let has_activities = !change.activities.is_empty();
                            let has_status_flag = change.patch.status.is_some()
                                || change.patch.project_status.is_some();
                            if can_defer {
                                let (id, delta) = ticket_change::apply_edits(
                                    scope, &reference, *change, &names, &deadline,
                                )?;
                                if !created_set.contains(&id) {
                                    existing_changes.push((
                                        index,
                                        delta,
                                        has_status_flag,
                                        has_activities,
                                    ));
                                }
                                deferred.push((index, id));
                                Ok(None)
                            } else {
                                let (updated, delta) = ticket_change::apply(
                                    scope, &reference, *change, &names, &deadline,
                                )?;
                                if !created_set.contains(&updated.id) {
                                    existing_changes.push((
                                        index,
                                        delta,
                                        has_status_flag,
                                        has_activities,
                                    ));
                                }
                                Ok(Some(updated))
                            }
                        }
                    }
                })();
                results.push(result.map_err(|source| Error::BatchOperation {
                    index,
                    source: Box::new(name_created(source, &names)),
                })?);
            }
            if !deferred.is_empty() {
                let ids_json = serde_json::to_string(
                    &deferred
                        .iter()
                        .map(|(_, id)| id.as_str())
                        .collect::<Vec<_>>(),
                )?;
                let mut stmt = scope.prepare_cached(&format!(
                    "SELECT id, reference, title, status, body, project_id, plan_id, trashed, {}, number AS local_number
                       FROM tickets WHERE id IN (SELECT value FROM json_each(?1))",
                    crate::source::held_sql("tickets.id")
                ))?;
                let found = stmt
                    .query_map([ids_json], |row| {
                        Ok((crate::ticket_from_row(row)?, row.get::<_, bool>(8)?))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                drop(stmt);
                let mut tickets = Vec::with_capacity(found.len());
                let mut held_by_id = std::collections::HashMap::with_capacity(found.len());
                for (ticket, held) in found {
                    held_by_id.insert(ticket.id.clone(), held);
                    tickets.push(ticket);
                }
                crate::hydrate::hydrate(scope, &mut tickets)?;
                let mut hydrated: std::collections::HashMap<String, Ticket> = tickets
                    .into_iter()
                    .map(|mut ticket| {
                        let held = held_by_id.get(&ticket.id).copied().unwrap_or(false);
                        ticket.availability = crate::readiness::judge(
                            ticket.status,
                            ticket.trashed,
                            held,
                            ticket.prerequisites.iter().map(|blocker| blocker.status),
                        )
                        .indicator();
                        (ticket.id.clone(), ticket)
                    })
                    .collect();
                for (slot, id) in deferred {
                    let ticket = hydrated.remove(&id).ok_or_else(|| Error::NotFound(id))?;
                    results[slot] = Some(ticket);
                }
            }
            let results: Vec<Ticket> = results.into_iter().flatten().collect();
            if crate::chats::writer_chat(scope)?.is_some() {
                if !created.is_empty() {
                    let mut latest_by_id: std::collections::HashMap<&str, &Ticket> =
                        std::collections::HashMap::with_capacity(results.len());
                    for ticket in &results {
                        latest_by_id.insert(ticket.id.as_str(), ticket);
                    }
                    for id in &created {
                        if let Some(ticket) = latest_by_id.get(id.as_str()) {
                            crate::chats::auto_link::record_write(
                                scope,
                                ChatLinkKind::Ticket,
                                &ticket.id,
                                Some(&ticket.reference),
                                crate::chats::auto_link::AutoWriteOp::Any,
                                ticket.plan_id.is_some(),
                                ticket.plan_id.as_deref(),
                            )?;
                        }
                    }
                }
                for (slot, delta, has_status_flag, has_activities) in &existing_changes {
                    ticket_change::record_patch_auto_link(
                        scope,
                        &results[*slot],
                        delta,
                        *has_status_flag,
                        *has_activities,
                    )?;
                }
            }
            if follow_created {
                for id in created {
                    crate::inbox::follow(scope, &id)?;
                }
            }
            Ok(results)
        })
    }
}

/// Reword a failure so tickets the batch created are called by the caller's `$name`.
/// They exist only inside the batch, so their references (which the next create reuses)
/// would send the caller looking for tickets that were never saved. Tickets that existed
/// before the batch keep their references. The original error stays as the cause.
fn name_created(error: Error, names: &Names) -> Error {
    let message = error.to_string();
    let named = rename_references(&message, names);
    if named == message {
        return error;
    }
    Error::BatchNamed {
        message: named,
        source: Box::new(error),
    }
}

/// Replace each whole reference token in `text` that a batch name stands for. A reference
/// is only replaced as a whole word, so `T-NH2` never matches inside `T-NH23`.
fn rename_references(text: &str, names: &Names) -> String {
    let is_word = |c: char| c.is_alphanumeric() || c == '-' || c == '_' || c == '$';
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        match names.iter().find(|(_, reference)| **reference == *word) {
            Some((name, _)) => {
                out.push('$');
                out.push_str(name);
            }
            None => out.push_str(word),
        }
        word.clear();
    };
    for c in text.chars() {
        if is_word(c) {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}
