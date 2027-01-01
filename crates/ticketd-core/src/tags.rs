use crate::format::{ChangeToken::Moves, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[
    Table::exported("tags", "name", Moves).legacy_export_order(37),
    Table::exported("ticket_tags", "ticket_id, tag_name", Moves).legacy_export_order(41),
]);

use std::collections::HashMap;

use rusqlite::{Connection, params};

use crate::write_scope::WriteScope;
use crate::{Error, Ticket, Workspace, history, ticket_change, ticket_tag_groups};

pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS tags (name TEXT PRIMARY KEY);
         CREATE TABLE IF NOT EXISTS ticket_tags (
             ticket_id TEXT NOT NULL REFERENCES tickets(id),
             tag_name TEXT NOT NULL REFERENCES tags(name),
             PRIMARY KEY (ticket_id, tag_name)
         );",
    )?;
    Ok(())
}

pub(crate) fn for_ticket(connection: &Connection, id: &str) -> Result<Vec<String>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT tag_name FROM ticket_tags WHERE ticket_id = ?1 ORDER BY tag_name",
    )?;
    Ok(statement
        .query_map([id], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

/// The longest tag a new tagging may use. Tags already stored stay valid.
const MAX_TAG: usize = 100;

/// The tag name as stored. A write checks this before it enters the write scope, so a
/// blank name is refused at once instead of after waiting for another writer's lock.
/// Finding or removing a tag accepts any stored name, so a tag from before the limits
/// can still be removed.
pub(crate) fn normalize(name: &str) -> Result<String, Error> {
    let name = name.trim().to_lowercase();
    if name.is_empty() {
        return Err(Error::EmptyTag);
    }
    Ok(name)
}

/// [`normalize`] for a name that is about to be added: it must also be short and free of
/// the characters that make tags ambiguous (a comma does not split in `list --tag`).
pub(crate) fn normalize_new(name: &str) -> Result<String, Error> {
    let name = normalize(name)?;
    if name.chars().count() > MAX_TAG || name.contains([',', '\t', '\n', '\r']) {
        return Err(Error::InvalidTag { max: MAX_TAG });
    }
    Ok(name)
}

/// Register an unused name for ticket and Document tag operations.
pub(crate) fn ensure_name(connection: &Connection, name: &str) -> Result<bool, Error> {
    let inserted = connection
        .prepare_cached("INSERT INTO tags (name) VALUES (?1) ON CONFLICT(name) DO NOTHING")?
        .execute([name])?;
    if inserted != 0 {
        ticket_tag_groups::define_tag(connection, name)?;
    }
    Ok(inserted != 0)
}

/// One grouped workspace tag's identity and group membership, without usage counts or appearance data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicketTagGroupMember {
    pub id: String,
    pub name: String,
    pub group_id: String,
}

/// Lightweight snapshot of workspace tag groups and their member tags for filter resolution
/// without scanning cross-collection usage counts or appearance metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicketTagGroupLookup {
    pub groups: Vec<crate::TicketTagGroup>,
    pub tags: Vec<TicketTagGroupMember>,
}

impl Workspace {
    /// Read workspace tag groups and their member tag identities without computing
    /// cross-collection usage counts or appearance metadata.
    pub fn ticket_tag_group_lookup(&self) -> Result<TicketTagGroupLookup, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let groups = connection
                .prepare_cached(
                    "SELECT id, name, look, scope FROM ticket_tag_groups ORDER BY position",
                )?
                .query_map([], |row| {
                    Ok(crate::TicketTagGroup {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        look: row.get(2)?,
                        scope: crate::scoped_tags::collections(row.get(3)?),
                    })
                })?
                .collect::<Result<_, _>>()?;
            let tags = connection
                .prepare_cached(
                    "SELECT id, tag_name, group_id FROM ticket_tag_definitions
                      WHERE group_id IS NOT NULL
                      ORDER BY tag_name",
                )?
                .query_map([], |row| {
                    Ok(TicketTagGroupMember {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        group_id: row.get(2)?,
                    })
                })?
                .collect::<Result<_, _>>()?;
            Ok(TicketTagGroupLookup { groups, tags })
        })
    }

    /// Search the workspace tag vocabulary, including tags without current members.
    pub fn search_tags(&self, query: &str, limit: u32) -> Result<Vec<String>, Error> {
        let mut statement = self.connection.prepare_cached(
            "SELECT name FROM tags WHERE instr(name, ?1) > 0 ORDER BY name LIMIT ?2",
        )?;
        Ok(statement
            .query_map(params![query.trim().to_lowercase(), limit.min(50)], |row| {
                row.get(0)
            })?
            .collect::<Result<_, _>>()?)
    }

    /// Add a normalized workspace tag, replacing the previous value of its group, if any.
    pub fn add_tag(&mut self, reference: &str, name: &str) -> Result<Ticket, Error> {
        self.add_tag_as(reference, name, None)
    }

    /// [`Self::add_tag`], attributed to an editing agent.
    pub fn add_tag_as(
        &mut self,
        reference: &str,
        name: &str,
        agent: Option<&str>,
    ) -> Result<Ticket, Error> {
        normalize_new(name)?;
        ticket_change::commit(&self.connection, reference, |scope| {
            add(scope, reference, name, agent)
        })
    }

    /// Remove one normalized tag without replacing other memberships.
    pub fn remove_tag(&mut self, reference: &str, name: &str) -> Result<Ticket, Error> {
        self.remove_tag_as(reference, name, None)
    }

    /// [`Self::remove_tag`], attributed to an editing agent.
    pub fn remove_tag_as(
        &mut self,
        reference: &str,
        name: &str,
        agent: Option<&str>,
    ) -> Result<Ticket, Error> {
        normalize(name)?;
        ticket_change::commit(&self.connection, reference, |scope| {
            remove(scope, reference, name, agent)
        })
    }
}

/// Tag a ticket. The name is checked (see [`normalize_new`]) before the ticket is looked up. Tagging a ticket
/// that already has the tag changes nothing and leaves no history. A change is recorded
/// like any other, which also moves the ticket's `updated_at`.
pub(crate) fn add(
    scope: &WriteScope<'_>,
    reference: &str,
    name: &str,
    agent: Option<&str>,
) -> Result<(), Error> {
    let name = normalize_new(name)?;
    let ticket_id = scope.editable(reference)?;
    add_normalized_by_id(scope, &ticket_id, &name, agent)
}

/// [`add`] for a ticket whose editability was already verified, memoizing ensured
/// tag names and their group membership across a batch transaction.
pub(crate) fn add_by_id_cached(
    scope: &WriteScope<'_>,
    ticket_id: &str,
    name: &str,
    agent: Option<&str>,
    tag_groups: &mut HashMap<String, Option<String>>,
) -> Result<(), Error> {
    let name = normalize_new(name)?;
    let group_id = if let Some(cached) = tag_groups.get(&name) {
        cached.clone()
    } else {
        ensure_name(scope, &name)?;
        let group_id = ticket_tag_groups::group_of(scope, &name)?;
        tag_groups.insert(name.clone(), group_id.clone());
        group_id
    };
    add_normalized_by_id_with_group(scope, ticket_id, &name, agent, group_id.as_deref())
}

fn add_normalized_by_id(
    scope: &WriteScope<'_>,
    ticket_id: &str,
    name: &str,
    agent: Option<&str>,
) -> Result<(), Error> {
    ensure_name(scope, name)?;
    let group_id = ticket_tag_groups::group_of(scope, name)?;
    add_normalized_by_id_with_group(scope, ticket_id, name, agent, group_id.as_deref())
}

fn add_normalized_by_id_with_group(
    scope: &WriteScope<'_>,
    ticket_id: &str,
    name: &str,
    agent: Option<&str>,
    group_id: Option<&str>,
) -> Result<(), Error> {
    if crate::workflows::change_assignment_by_tag(scope, ticket_id, name, true, agent)? {
        return Ok(());
    }
    if let Some(group_id) = group_id {
        crate::workflows::preserve_type_before_group_tag(scope, ticket_id, group_id, agent)?;
        let previous = ticket_tag_groups::selected(scope, ticket_id, group_id)?;
        crate::sync::ticket_tags::supersede_waiting_choice(
            scope,
            crate::TagCollection::Tickets,
            ticket_id,
            group_id,
            Some(name),
            None,
        )?;
        return replace_group_value(
            scope,
            ticket_id,
            previous.as_ref().map(|tag| tag.name.as_str()),
            Some(name),
            agent,
        );
    }
    let changed = scope
        .prepare_cached("INSERT OR IGNORE INTO ticket_tags (ticket_id, tag_name) VALUES (?1, ?2)")?
        .execute(params![ticket_id, name])?;
    if changed != 0 {
        history::record(scope, ticket_id, "tag", "", name, agent)?;
    }
    Ok(())
}

pub(crate) fn replace_group_value(
    scope: &WriteScope<'_>,
    ticket_id: &str,
    previous: Option<&str>,
    next: Option<&str>,
    agent: Option<&str>,
) -> Result<(), Error> {
    if previous == next {
        return Ok(());
    }
    if let Some(previous) = previous {
        scope
            .prepare_cached("DELETE FROM ticket_tags WHERE ticket_id = ?1 AND tag_name = ?2")?
            .execute(params![ticket_id, previous])?;
    }
    if let Some(next) = next {
        scope
            .prepare_cached("INSERT INTO ticket_tags (ticket_id, tag_name) VALUES (?1, ?2)")?
            .execute(params![ticket_id, next])?;
    }
    history::record(
        scope,
        ticket_id,
        "tag",
        previous.unwrap_or_default(),
        next.unwrap_or_default(),
        agent,
    )
}

pub(crate) fn remove(
    scope: &WriteScope<'_>,
    reference: &str,
    name: &str,
    agent: Option<&str>,
) -> Result<(), Error> {
    let name = normalize(name)?;
    let ticket_id = scope.editable(reference)?;
    remove_normalized_by_id(scope, &ticket_id, &name, agent)
}

/// [`remove`] for a ticket whose editability was already verified, consulting
/// any group membership already cached in a batch transaction.
pub(crate) fn remove_by_id_cached(
    scope: &WriteScope<'_>,
    ticket_id: &str,
    name: &str,
    agent: Option<&str>,
    tag_groups: &HashMap<String, Option<String>>,
) -> Result<(), Error> {
    let name = normalize(name)?;
    let group_id = match tag_groups.get(&name) {
        Some(cached) => cached.clone(),
        None => ticket_tag_groups::group_of(scope, &name)?,
    };
    remove_normalized_by_id_with_group(scope, ticket_id, &name, agent, group_id.as_deref())
}

fn remove_normalized_by_id(
    scope: &WriteScope<'_>,
    ticket_id: &str,
    name: &str,
    agent: Option<&str>,
) -> Result<(), Error> {
    let group_id = ticket_tag_groups::group_of(scope, name)?;
    remove_normalized_by_id_with_group(scope, ticket_id, name, agent, group_id.as_deref())
}

fn remove_normalized_by_id_with_group(
    scope: &WriteScope<'_>,
    ticket_id: &str,
    name: &str,
    agent: Option<&str>,
    group_id: Option<&str>,
) -> Result<(), Error> {
    if crate::workflows::change_assignment_by_tag(scope, ticket_id, name, false, agent)? {
        return Ok(());
    }
    if let Some(group_id) = group_id {
        let selected = ticket_tag_groups::selected(scope, ticket_id, group_id)?;
        let previous = selected.as_ref().map(|tag| tag.name.as_str());
        let is_selected = previous == Some(name);
        crate::sync::ticket_tags::supersede_waiting_choice(
            scope,
            crate::TagCollection::Tickets,
            ticket_id,
            group_id,
            if is_selected { None } else { previous },
            (!is_selected).then_some(name),
        )?;
        if is_selected {
            replace_group_value(scope, ticket_id, previous, None, agent)?;
        }
        return Ok(());
    }
    let changed = scope
        .prepare_cached("DELETE FROM ticket_tags WHERE ticket_id = ?1 AND tag_name = ?2")?
        .execute(params![ticket_id, name])?;
    if changed != 0 {
        history::record(scope, ticket_id, "tag", name, "", agent)?;
    }
    Ok(())
}
