use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::{Uuid, uuid};

use crate::write_scope::WriteScope;
use crate::{Error, Ticket, Workspace, change_token, read_scope, tags, ticket_change, write_scope};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketTagGroup {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketTag {
    pub id: String,
    pub name: String,
    pub group_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketTagVocabulary {
    pub groups: Vec<TicketTagGroup>,
    pub tags: Vec<TicketTag>,
    pub read_only: bool,
}

/// The value to apply to a group. A null tag clears the group's current value.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TicketTagGroupSelection {
    pub group_id: String,
    pub tag_id: Option<String>,
}

impl TicketTagGroupSelection {
    pub(crate) fn apply(
        &self,
        scope: &WriteScope<'_>,
        reference: &str,
        agent: Option<&str>,
    ) -> Result<(), Error> {
        let ticket_id = scope.editable(reference)?;
        require_group(scope, &self.group_id)?;
        let previous = selected(scope, &ticket_id, &self.group_id)?;
        let next = tag_name_in_group(scope, &self.group_id, self.tag_id.as_deref())?;
        tags::replace_group_value(
            scope,
            &ticket_id,
            previous.as_ref().map(|tag| tag.name.as_str()),
            next.as_deref(),
            agent,
        )
    }
}

pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    // Ticket and Document assignments keep their existing name-based storage. Only
    // ticket workflows consult group membership. Give every legacy name an opaque ID.
    connection.execute_batch(
        "CREATE TABLE ticket_tag_groups (
             position INTEGER PRIMARY KEY,
             id TEXT NOT NULL UNIQUE,
             name TEXT NOT NULL,
             name_key TEXT NOT NULL UNIQUE
         );
         CREATE TABLE ticket_tag_definitions (
             tag_name TEXT PRIMARY KEY NOT NULL REFERENCES tags(name) ON UPDATE CASCADE,
             id TEXT NOT NULL UNIQUE,
             group_id TEXT REFERENCES ticket_tag_groups(id)
         );
         CREATE TRIGGER ticket_tag_one_value BEFORE INSERT ON ticket_tags
         WHEN EXISTS (
             SELECT 1 FROM ticket_tag_definitions AS incoming
             JOIN ticket_tag_definitions AS present ON present.group_id = incoming.group_id
             JOIN ticket_tags AS assigned ON assigned.tag_name = present.tag_name
             WHERE incoming.tag_name = NEW.tag_name AND assigned.ticket_id = NEW.ticket_id
               AND assigned.tag_name <> NEW.tag_name
         ) BEGIN
             SELECT RAISE(ABORT, 'a ticket can have only one value from each tag group');
         END;",
    )?;
    let mut names = connection.prepare("SELECT name FROM tags")?;
    for name in names.query_map([], |row| row.get::<_, String>(0))? {
        define_tag(connection, &name?)?;
    }
    change_token::track(connection, "ticket_tag_groups")?;
    change_token::track(connection, "ticket_tag_definitions")
}

impl Workspace {
    /// Read the workspace-wide ticket vocabulary and group membership in one snapshot.
    pub fn ticket_tag_vocabulary(&self) -> Result<TicketTagVocabulary, Error> {
        read_scope::run(&self.connection, |connection| {
            let groups = connection
                .prepare_cached("SELECT id, name FROM ticket_tag_groups ORDER BY position")?
                .query_map([], group_from_row)?
                .collect::<Result<_, _>>()?;
            let tags = connection
                .prepare_cached(
                    "SELECT id, tag_name, group_id FROM ticket_tag_definitions ORDER BY tag_name",
                )?
                .query_map([], tag_from_row)?
                .collect::<Result<_, _>>()?;
            Ok(TicketTagVocabulary {
                groups,
                tags,
                read_only: connection.is_readonly("main")?,
            })
        })
    }

    /// Create a group and its new tags in one write. Moving existing tags needs a review.
    pub fn create_ticket_tag_group(
        &mut self,
        name: &str,
        new_tags: &[String],
    ) -> Result<TicketTagGroup, Error> {
        let name = validate_group_name(name)?;
        let new_tags = new_tags
            .iter()
            .map(|tag| tags::normalize_new(tag))
            .collect::<Result<Vec<_>, _>>()?;
        write_scope::run(&self.connection, |scope| {
            let group = insert_group(scope, name)?;
            for tag in new_tags {
                create_tag(scope, &group.id, &tag)?;
            }
            Ok(group)
        })
    }

    /// Add a new name to an existing group. Existing names keep their membership.
    pub fn add_ticket_tag_to_group(
        &mut self,
        group_id: &str,
        name: &str,
    ) -> Result<TicketTag, Error> {
        let name = tags::normalize_new(name)?;
        write_scope::run(&self.connection, |scope| {
            require_group(scope, group_id)?;
            create_tag(scope, group_id, &name)
        })
    }

    /// Set or clear the group's value after checking what the picker last saw.
    /// Undo uses the value it just saved as the expected value.
    pub fn set_ticket_tag_group_value(
        &mut self,
        reference: &str,
        group_id: &str,
        expected_tag_id: Option<&str>,
        next_tag_id: Option<&str>,
    ) -> Result<Ticket, Error> {
        ticket_change::commit(&self.connection, reference, |scope| {
            let ticket_id = scope.editable(reference)?;
            require_group(scope, group_id)?;
            let previous = selected(scope, &ticket_id, group_id)?;
            if previous.as_ref().map(|tag| tag.id.as_str()) != expected_tag_id {
                return Err(Error::TicketTagGroupValueChanged(reference.to_owned()));
            }
            let next = tag_name_in_group(scope, group_id, next_tag_id)?;
            tags::replace_group_value(
                scope,
                &ticket_id,
                previous.as_ref().map(|tag| tag.name.as_str()),
                next.as_deref(),
                None,
            )
        })
    }
}

fn tag_name_in_group(
    connection: &Connection,
    group_id: &str,
    tag_id: Option<&str>,
) -> Result<Option<String>, Error> {
    tag_id
        .map(|tag_id| {
            connection
                .prepare_cached(
                    "SELECT tag_name FROM ticket_tag_definitions WHERE id = ?1 AND group_id = ?2",
                )?
                .query_row(params![tag_id, group_id], |row| row.get(0))
                .optional()?
                .ok_or(Error::TicketTagNotInGroup)
        })
        .transpose()
}

pub(crate) fn validate_group_name(name: &str) -> Result<&str, Error> {
    let name = name.trim();
    const MAX: usize = 100;
    if name.is_empty() || name.chars().count() > MAX || name.contains(['\n', '\r', '\t']) {
        return Err(Error::InvalidTicketTagGroupName { max: MAX });
    }
    Ok(name)
}

pub(crate) fn insert_group(connection: &Connection, name: &str) -> Result<TicketTagGroup, Error> {
    let id = Uuid::new_v4().to_string();
    let inserted = connection.execute(
        "INSERT INTO ticket_tag_groups (id, name, name_key) VALUES (?1, ?2, ?3)
         ON CONFLICT(name_key) DO NOTHING",
        params![id, name, name.to_lowercase()],
    )?;
    if inserted == 0 {
        return Err(Error::TicketTagGroupNameTaken(name.to_owned()));
    }
    Ok(TicketTagGroup {
        id,
        name: name.to_owned(),
    })
}

fn group_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TicketTagGroup> {
    Ok(TicketTagGroup {
        id: row.get(0)?,
        name: row.get(1)?,
    })
}

pub(crate) fn group_by_id(
    connection: &Connection,
    id: &str,
) -> Result<Option<TicketTagGroup>, Error> {
    Ok(connection
        .prepare_cached("SELECT id, name FROM ticket_tag_groups WHERE id = ?1")?
        .query_row([id], group_from_row)
        .optional()?)
}

pub(crate) fn tag_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TicketTag> {
    Ok(TicketTag {
        id: row.get(0)?,
        name: row.get(1)?,
        group_id: row.get(2)?,
    })
}

fn require_group(connection: &Connection, group_id: &str) -> Result<(), Error> {
    let exists: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM ticket_tag_groups WHERE id = ?1)",
        [group_id],
        |row| row.get(0),
    )?;
    if exists {
        Ok(())
    } else {
        Err(Error::TicketTagGroupNotFound)
    }
}

pub(crate) fn create_tag(
    connection: &Connection,
    group_id: &str,
    name: &str,
) -> Result<TicketTag, Error> {
    if !tags::ensure_name(connection, name)? {
        return Err(Error::TicketTagNameTaken(name.to_owned()));
    }
    Ok(connection.query_row(
        "UPDATE ticket_tag_definitions SET group_id = ?1 WHERE tag_name = ?2
         RETURNING id, tag_name, group_id",
        params![group_id, name],
        tag_from_row,
    )?)
}

pub(crate) fn define_tag(connection: &Connection, name: &str) -> Result<(), Error> {
    // Older Workspaces and flat sync files identify a tag by its stored name.
    // The same name must receive the same initial identity on each device.
    const TAG_NAMESPACE: Uuid = uuid!("e8c8aa24-34c4-4e0a-a898-37456ce30366");
    let id = Uuid::new_v5(&TAG_NAMESPACE, name.as_bytes()).to_string();
    connection
        .prepare_cached("INSERT INTO ticket_tag_definitions (tag_name, id) VALUES (?1, ?2)")?
        .execute(params![name, id])?;
    Ok(())
}

pub(crate) fn group_of(connection: &Connection, name: &str) -> Result<Option<String>, Error> {
    Ok(connection
        .prepare_cached("SELECT group_id FROM ticket_tag_definitions WHERE tag_name = ?1")?
        .query_row([name], |row| row.get(0))
        .optional()?
        .flatten())
}

pub(crate) fn selected(
    connection: &Connection,
    ticket_id: &str,
    group_id: &str,
) -> Result<Option<TicketTag>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT definition.id, definition.tag_name, definition.group_id
             FROM ticket_tags AS assignment
             JOIN ticket_tag_definitions AS definition ON definition.tag_name = assignment.tag_name
             WHERE assignment.ticket_id = ?1 AND definition.group_id = ?2",
        )?
        .query_row(params![ticket_id, group_id], tag_from_row)
        .optional()?)
}
