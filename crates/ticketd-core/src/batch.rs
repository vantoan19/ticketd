use std::collections::{HashMap, HashSet};

use crate::ticket_change::{self, BatchContext, Deadline, Names};
use crate::write_scope;
use crate::{ChatLinkKind, Error, Ticket, TicketChange, Workspace};
use serde::{Deserialize, Serialize};

const MAX_BATCH_BYTES: usize = 1_048_576;

struct CountingWriter {
    count: usize,
    limit: usize,
    exceeded: bool,
}

impl std::io::Write for CountingWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.count = self.count.saturating_add(buf.len());
        if self.count > self.limit {
            self.exceeded = true;
            return Err(std::io::Error::other("batch byte limit exceeded"));
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn exceeds_batch_bytes(value: &impl Serialize) -> Result<bool, Error> {
    let mut writer = CountingWriter {
        count: 0,
        limit: MAX_BATCH_BYTES,
        exceeded: false,
    };
    match serde_json::to_writer(&mut writer, value) {
        Ok(()) => Ok(false),
        Err(_) if writer.exceeded => Ok(true),
        Err(error) => Err(Error::InvalidBatch(error.to_string())),
    }
}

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
        if operations.is_empty() || operations.len() > 100 || exceeds_batch_bytes(&operations)? {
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
            let _origin_cache = crate::provenance::OriginContextGuard::enter(scope);
            let mut batch_ctx = BatchContext::default();
            let mut presence: Option<crate::hydrate::TablePresence> = None;
            let create_count = operations
                .iter()
                .filter(|op| matches!(op, BatchOperation::Create { .. }))
                .count();
            let change_count = operations.len() - create_count;
            let mut reserved_refs =
                crate::device::issue_references(scope, create_count)?.into_iter();
            // Pre-compute which Create slots are untouched by any later Change so their
            // `(number, updated_at)` metadata can be read back in one batched query.
            let mut defer_create_meta = vec![false; operations.len()];
            if create_count >= 2 {
                let mut touched_later: HashSet<&str> = HashSet::new();
                for (index, op) in operations.iter().enumerate().rev() {
                    match op {
                        BatchOperation::Create { name, .. } => {
                            defer_create_meta[index] = !touched_later.contains(name.as_str());
                        }
                        BatchOperation::Change { ticket, change } => {
                            if let Some(name) = ticket.strip_prefix('$') {
                                touched_later.insert(name);
                            }
                            if let Some(Some(parent)) = &change.parent
                                && let Some(name) = parent.strip_prefix('$')
                            {
                                touched_later.insert(name);
                            }
                            for blocker in change.add_blockers.iter().chain(&change.remove_blockers)
                            {
                                if let Some(name) = blocker.strip_prefix('$') {
                                    touched_later.insert(name);
                                }
                            }
                        }
                    }
                }
            }
            // Pre-compute per-index safety for deferring per-op `read_ticket` hydration.
            // A Change at `i` on `T_i` can be hydrated at batch end iff no later op `j > i`:
            // 1. mutates `T_i` directly (as target, new/old parent, or added/removed blocker), or
            // 2. mutates projected metadata (`title`, `status`, `project_status`, `project_id`) of
            //    any neighbor of `T_i` (parent, child, blocker, or duplicate canonical).
            let mut defer_safe = vec![false; operations.len()];
            if change_count >= 2 {
                fn bump<'a>(map: &mut HashMap<&'a str, usize>, key: &'a str, value: usize) {
                    map.entry(key)
                        .and_modify(|current| *current = (*current).max(value))
                        .or_insert(value);
                }
                let mut last_meta_change: HashMap<&str, usize> = HashMap::new();
                let mut existing_status_changed = false;
                let mut existing_parent_ops: Vec<&str> = Vec::new();
                for (index, op) in operations.iter().enumerate() {
                    if let BatchOperation::Change { ticket, change } = op {
                        if change.patch.title.is_some()
                            || change.patch.status.is_some()
                            || change.patch.project_status.is_some()
                            || change.patch.project_id.is_some()
                        {
                            last_meta_change.insert(ticket.as_str(), index);
                        }
                        if !ticket.starts_with('$') {
                            if change.patch.status.is_some()
                                || change.patch.project_status.is_some()
                            {
                                existing_status_changed = true;
                            }
                            if change.parent.is_some() {
                                existing_parent_ops.push(ticket.as_str());
                            }
                        }
                    }
                }
                let preexisting_parent: HashMap<String, String> = if existing_parent_ops.is_empty()
                {
                    HashMap::new()
                } else {
                    let p = match presence {
                        Some(p) => p,
                        None => {
                            let probed = crate::hydrate::TablePresence::probe(scope)?;
                            presence = Some(probed);
                            probed
                        }
                    };
                    if p.ticket_parents {
                        let refs_json = serde_json::to_string(&existing_parent_ops)?;
                        scope
                            .prepare_cached(
                                "SELECT child.reference, parent.reference
                                   FROM json_each(?1) j
                                   JOIN tickets child ON child.reference = j.value
                                   JOIN ticket_parents tp ON tp.child_id = child.id
                                   JOIN tickets parent ON parent.id = tp.parent_id",
                            )?
                            .query_map([refs_json], |row| Ok((row.get(0)?, row.get(1)?)))?
                            .collect::<Result<_, _>>()?
                    } else {
                        HashMap::new()
                    }
                };
                let mut current_parent: HashMap<&str, &str> = preexisting_parent
                    .iter()
                    .map(|(child, parent)| (child.as_str(), parent.as_str()))
                    .collect();
                let mut last_touched: HashMap<&str, usize> = HashMap::new();
                let mut max_neighbor_meta: HashMap<&str, usize> = HashMap::new();
                let mut in_batch_neighbor_changes_later = vec![false; operations.len()];
                for (index, op) in operations.iter().enumerate() {
                    if let BatchOperation::Change { ticket, change } = op {
                        let target = ticket.as_str();
                        last_touched.insert(target, index);
                        if let Some(next_parent) = &change.parent {
                            if let Some(old_parent) = current_parent.get(target).copied() {
                                last_touched.insert(old_parent, index);
                            }
                            if let Some(parent) = next_parent.as_deref() {
                                current_parent.insert(target, parent);
                                last_touched.insert(parent, index);
                                if let Some(&meta_idx) = last_meta_change.get(parent) {
                                    bump(&mut max_neighbor_meta, target, meta_idx);
                                }
                                if let Some(&meta_idx) = last_meta_change.get(target) {
                                    bump(&mut max_neighbor_meta, parent, meta_idx);
                                }
                            } else {
                                current_parent.remove(target);
                            }
                        }
                        for blocker in &change.remove_blockers {
                            last_touched.insert(blocker.as_str(), index);
                        }
                        for blocker in &change.add_blockers {
                            let blocker = blocker.as_str();
                            last_touched.insert(blocker, index);
                            if let Some(&meta_idx) = last_meta_change.get(blocker) {
                                bump(&mut max_neighbor_meta, target, meta_idx);
                            }
                        }
                        in_batch_neighbor_changes_later[index] = max_neighbor_meta
                            .get(target)
                            .is_some_and(|&meta_idx| meta_idx > index);
                    }
                }
                for (index, op) in operations.iter().enumerate() {
                    if let BatchOperation::Change { ticket, .. } = op {
                        let target = ticket.as_str();
                        let touched_later = last_touched
                            .get(target)
                            .is_some_and(|&last_idx| last_idx > index);
                        defer_safe[index] =
                            !touched_later && !in_batch_neighbor_changes_later[index];
                    }
                }
                let meta_changed_existing: Vec<&str> = last_meta_change
                    .keys()
                    .copied()
                    .filter(|key| !key.starts_with('$'))
                    .collect();
                if !meta_changed_existing.is_empty() {
                    let deferred_existing: Vec<&str> = operations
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
                    if !deferred_existing.is_empty() {
                        let p = match presence {
                            Some(p) => p,
                            None => {
                                let probed = crate::hydrate::TablePresence::probe(scope)?;
                                presence = Some(probed);
                                probed
                            }
                        };
                        if p.dependencies || p.ticket_parents {
                            let deferred_json = serde_json::to_string(&deferred_existing)?;
                            let changed_json = serde_json::to_string(&meta_changed_existing)?;
                            let mut max_db_neighbor: HashMap<String, usize> = HashMap::new();
                            let mut stmt = scope.prepare_cached(
                                "WITH targets(id, reference) AS MATERIALIZED (
                                     SELECT t.id, t.reference FROM json_each(?1) j
                                       JOIN tickets t ON t.reference = j.value
                                 ), changed(id, reference) AS MATERIALIZED (
                                     SELECT t.id, t.reference FROM json_each(?2) j
                                       JOIN tickets t ON t.reference = j.value
                                 )
                                 SELECT t.reference, c.reference
                                   FROM targets t
                                   JOIN dependencies d ON d.dependent_id = t.id
                                   JOIN changed c ON c.id = d.blocker_id
                                 UNION ALL
                                 SELECT t.reference, c.reference
                                   FROM targets t
                                   JOIN ticket_parents tp ON tp.child_id = t.id
                                   JOIN changed c ON c.id = tp.parent_id
                                 UNION ALL
                                 SELECT t.reference, c.reference
                                   FROM targets t
                                   JOIN ticket_parents tp ON tp.parent_id = t.id
                                   JOIN changed c ON c.id = tp.child_id",
                            )?;
                            let mut rows = stmt.query([deferred_json, changed_json])?;
                            while let Some(row) = rows.next()? {
                                let target_ref: String = row.get(0)?;
                                let neighbor_ref: String = row.get(1)?;
                                if let Some(&meta_idx) = last_meta_change.get(neighbor_ref.as_str())
                                {
                                    max_db_neighbor
                                        .entry(target_ref)
                                        .and_modify(|cur| *cur = (*cur).max(meta_idx))
                                        .or_insert(meta_idx);
                                }
                            }
                            drop(rows);
                            drop(stmt);
                            for (i, op) in operations.iter().enumerate() {
                                if let BatchOperation::Change { ticket, .. } = op
                                    && defer_safe[i]
                                    && max_db_neighbor
                                        .get(ticket.as_str())
                                        .is_some_and(|&meta_idx| meta_idx > i)
                                {
                                    defer_safe[i] = false;
                                }
                            }
                        }
                        if p.duplicate_tickets && existing_status_changed {
                            let deferred_json = serde_json::to_string(&deferred_existing)?;
                            let duplicated: HashSet<String> = scope
                                .prepare_cached(
                                    "SELECT t.reference FROM json_each(?1) j
                                       JOIN tickets t ON t.reference = j.value
                                      WHERE EXISTS (SELECT 1 FROM duplicate_tickets d WHERE d.source_id = t.id)",
                                )?
                                .query_map([deferred_json], |row| row.get(0))?
                                .collect::<Result<_, _>>()?;
                            for (i, op) in operations.iter().enumerate() {
                                if let BatchOperation::Change { ticket, .. } = op
                                    && defer_safe[i]
                                    && duplicated.contains(ticket.as_str())
                                {
                                    defer_safe[i] = false;
                                }
                            }
                        }
                    }
                }
                if defer_safe.iter().filter(|&&safe| safe).count() < 2 {
                    defer_safe.fill(false);
                }
            }
            let mut results: Vec<Option<Ticket>> = Vec::with_capacity(operations.len());
            let mut deferred_creates: Vec<(usize, String)> = Vec::new();
            let mut deferred: Vec<(usize, String)> = Vec::new();
            let mut created = Vec::new();
            let mut created_set = HashSet::new();
            let mut existing_changes = Vec::new();
            let mut wrote_tags = false;
            let mut wrote_fields = false;
            let mut wrote_activities = false;
            let mut wrote_parents = false;
            let mut wrote_deps = false;
            for (index, operation) in operations.into_iter().enumerate() {
                let can_defer = defer_safe[index];
                let can_defer_create = defer_create_meta[index];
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
                            let reference = reserved_refs.next().ok_or_else(|| {
                                Error::InvalidBatch("missing reserved reference".into())
                            })?;
                            let ticket = ticket_change::create_in_batch(
                                scope,
                                &title,
                                project_id.as_deref(),
                                reference,
                                can_defer_create,
                                &mut batch_ctx,
                            )?;
                            names.insert(name, ticket.reference.clone());
                            created_set.insert(ticket.id.clone());
                            created.push(ticket.id.clone());
                            if can_defer_create {
                                deferred_creates.push((index, ticket.id.clone()));
                            }
                            Ok(Some(ticket))
                        }
                        BatchOperation::Change { ticket, change } => {
                            let reference = ticket_change::resolve(&names, &ticket)?;
                            let has_activities = !change.activities.is_empty();
                            let has_status_flag = change.patch.status.is_some()
                                || change.patch.project_status.is_some();
                            wrote_tags |= !change.add_tags.is_empty()
                                || change
                                    .set_tag_group
                                    .as_ref()
                                    .is_some_and(|selection| selection.tag_id.is_some());
                            wrote_fields |= !change.patch.fields.is_empty();
                            wrote_activities |= has_activities;
                            wrote_parents |= matches!(change.parent, Some(Some(_)));
                            wrote_deps |= !change.add_blockers.is_empty();
                            if can_defer {
                                let (id, delta) = ticket_change::apply_edits(
                                    scope,
                                    &reference,
                                    *change,
                                    &names,
                                    &deadline,
                                    &mut batch_ctx,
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
                                    scope,
                                    &reference,
                                    *change,
                                    &names,
                                    &deadline,
                                    &mut batch_ctx,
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
            if !deferred_creates.is_empty() {
                let ids_json = serde_json::to_string(
                    &deferred_creates
                        .iter()
                        .map(|(_, id)| id.as_str())
                        .collect::<Vec<_>>(),
                )?;
                let mut stmt = scope.prepare_cached(
                    "SELECT id, number, updated_at FROM tickets WHERE id IN (SELECT value FROM json_each(?1))",
                )?;
                let mut meta: HashMap<String, (i64, Option<String>)> = stmt
                    .query_map([ids_json], |row| {
                        Ok((row.get(0)?, (row.get(1)?, row.get(2)?)))
                    })?
                    .collect::<Result<_, _>>()?;
                drop(stmt);
                for (slot, id) in deferred_creates {
                    let (number, updated_at) =
                        meta.remove(&id).ok_or_else(|| Error::NotFound(id))?;
                    if let Some(ticket) = results[slot].as_mut() {
                        ticket.local_number = Some(number);
                        ticket.updated_at = updated_at;
                    }
                }
            }
            if !deferred.is_empty() {
                let presence = match presence {
                    Some(mut p) => {
                        p.ticket_tags |= wrote_tags;
                        p.ticket_field_values |= wrote_fields;
                        p.activities |= wrote_activities;
                        p.ticket_parents |= wrote_parents;
                        p.dependencies |= wrote_deps;
                        p
                    }
                    None => crate::hydrate::TablePresence::probe(scope)?,
                };
                let ids_json = serde_json::to_string(
                    &deferred
                        .iter()
                        .map(|(_, id)| id.as_str())
                        .collect::<Vec<_>>(),
                )?;
                let held_sql = if presence.external_ownership {
                    crate::source::held_sql("t.id")
                } else {
                    "0".to_owned()
                };
                let (meta_cols, activity_join) = crate::hydrate::inlined_meta_sql("t", presence);
                let mut stmt = scope.prepare_cached(&format!(
                    "SELECT t.id, t.reference, t.title, t.status, t.body, t.project_id, t.plan_id, t.trashed, \
                            {held_sql}, t.number AS local_number, {meta_cols} \
                       FROM tickets t {activity_join} \
                      WHERE t.id IN (SELECT value FROM json_each(?1))"
                ))?;
                let found = stmt
                    .query_map([ids_json], |row| {
                        let mut ticket = crate::ticket_from_row(row)?;
                        let held: bool = row.get(8)?;
                        let flags = crate::hydrate::apply_inlined_meta(&mut ticket, row, 10)?;
                        Ok((ticket, held, flags))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                drop(stmt);
                let mut tickets = Vec::with_capacity(found.len());
                let mut flags = Vec::with_capacity(found.len());
                let mut held_by_id = HashMap::with_capacity(found.len());
                for (ticket, held, meta_flags) in found {
                    held_by_id.insert(ticket.id.clone(), held);
                    tickets.push(ticket);
                    flags.push(meta_flags);
                }
                crate::hydrate::hydrate_inlined_with_presence(
                    scope,
                    &mut tickets,
                    &flags,
                    presence,
                )?;
                let mut hydrated: HashMap<String, Ticket> = tickets
                    .into_iter()
                    .map(|mut ticket| {
                        let held = held_by_id.get(&ticket.id).copied().unwrap_or(false);
                        ticket.availability = crate::readiness::judge(
                            ticket.status,
                            ticket.trashed,
                            held || ticket.project_status.as_ref().is_some_and(|status| {
                                status.id == crate::statuses::NEEDS_INFO_STATUS_ID
                            }),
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
