use crate::format::{ChangeToken::Moves, Storage, Table};

pub(crate) const STORAGE: Storage =
    Storage::baseline(&[
        Table::exported("attachment_tags", "attachment_id, tag_name", Moves).legacy_export_order(8),
    ]);

use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{
    Error, Workspace, attachments, change_token, read_scope, tags, ticket_tag_groups, write_scope,
};

/// The collection where a Workspace tag group can enforce one choice.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TagCollection {
    #[default]
    Tickets,
    Documents,
    Files,
}

impl TagCollection {
    pub(crate) const ALL: [Self; 3] = [Self::Tickets, Self::Documents, Self::Files];

    pub(crate) const fn bit(self) -> i64 {
        match self {
            Self::Tickets => 1,
            Self::Documents => 2,
            Self::Files => 4,
        }
    }

    pub(crate) const fn assignments(self) -> (&'static str, &'static str) {
        match self {
            Self::Tickets => ("ticket_tags", "ticket_id"),
            Self::Documents => ("document_tags", "document_id"),
            Self::Files => ("attachment_tags", "attachment_id"),
        }
    }

    pub(crate) fn default_scope() -> BTreeSet<Self> {
        BTreeSet::from([Self::Tickets])
    }
}

pub(crate) fn scope_mask(collections: &BTreeSet<TagCollection>) -> i64 {
    collections
        .iter()
        .fold(0, |bits, collection| bits | collection.bit())
}

pub(crate) fn collections(mask: i64) -> BTreeSet<TagCollection> {
    TagCollection::ALL
        .into_iter()
        .filter(|collection| (mask & collection.bit()) != 0)
        .collect()
}

pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "ALTER TABLE ticket_tag_groups ADD COLUMN scope INTEGER NOT NULL DEFAULT 1
             CHECK (scope BETWEEN 0 AND 7);
         CREATE TABLE attachment_tags (
             attachment_id TEXT NOT NULL REFERENCES attachments(id) ON DELETE CASCADE,
             tag_name TEXT NOT NULL REFERENCES tags(name),
             PRIMARY KEY (attachment_id, tag_name)
         );
         CREATE INDEX attachment_tags_by_name ON attachment_tags(tag_name);
         DROP TRIGGER ticket_tag_one_value;",
    )?;
    for collection in TagCollection::ALL {
        let (table, key) = collection.assignments();
        let bit = collection.bit();
        let trigger = match collection {
            TagCollection::Tickets => "ticket_tag_one_value",
            TagCollection::Documents => "document_tag_one_value",
            TagCollection::Files => "attachment_tag_one_value",
        };
        connection.execute_batch(&format!(
            "CREATE TRIGGER {trigger} BEFORE INSERT ON {table}
             WHEN EXISTS (
                 SELECT 1 FROM ticket_tag_definitions AS incoming
                 JOIN ticket_tag_groups AS tag_group ON tag_group.id = incoming.group_id
                 JOIN ticket_tag_definitions AS present ON present.group_id = incoming.group_id
                 JOIN {table} AS assigned ON assigned.tag_name = present.tag_name
                 WHERE incoming.tag_name = NEW.tag_name AND assigned.{key} = NEW.{key}
                   AND assigned.tag_name <> NEW.tag_name AND (tag_group.scope & {bit}) <> 0
             ) BEGIN
                 SELECT RAISE(ABORT, 'an item can have only one value from each applicable tag group');
             END;"
        ))?;
    }
    change_token::track(connection, "attachment_tags")
}

impl Workspace {
    /// Read direct assignments on the file identity, including unused or quarantined files.
    pub fn attachment_tags(&self, id: &str) -> Result<Vec<String>, Error> {
        read_scope::run(&self.connection, |connection| {
            attachments::read_attachment(connection, id)?;
            assigned_tags(connection, TagCollection::Files, id)
        })
    }

    /// Add or remove a direct file tag. Adding an applicable group value replaces its current value.
    pub fn set_attachment_tag(&mut self, id: &str, tag: &str, present: bool) -> Result<(), Error> {
        self.write_attachment_tag(id, tag, present, false)
    }

    /// Change an ordinary File assignment if the tag still belongs outside applicable groups.
    pub fn set_attachment_ordinary_tag(
        &mut self,
        id: &str,
        tag: &str,
        present: bool,
    ) -> Result<(), Error> {
        self.write_attachment_tag(id, tag, present, true)
    }

    fn write_attachment_tag(
        &mut self,
        id: &str,
        tag: &str,
        present: bool,
        ordinary_only: bool,
    ) -> Result<(), Error> {
        self.in_write_scope(|workspace| {
            attachments::read_attachment(&workspace.connection, id)?;
            crate::attachment_revisions::merge::ensure_unmerged(&workspace.connection, id)?;
            set_tag(
                &workspace.connection,
                TagCollection::Files,
                id,
                tag,
                present,
                ordinary_only,
            )
        })
    }

    /// Set or clear the Document's choice if it still matches the value the picker saw.
    pub fn set_document_tag_group_value(
        &mut self,
        id: &str,
        group_id: &str,
        expected_tag_id: Option<&str>,
        next_tag_id: Option<&str>,
    ) -> Result<Vec<String>, Error> {
        self.in_write_scope(|workspace| {
            let document = workspace.show_document(id)?;
            crate::documents::ensure_document_project_active(&workspace.connection, &document)?;
            set_group_value(
                &workspace.connection,
                TagCollection::Documents,
                id,
                group_id,
                expected_tag_id,
                next_tag_id,
            )
        })
    }

    /// Set or clear the file's choice if it still matches the value the picker saw.
    pub fn set_attachment_tag_group_value(
        &mut self,
        id: &str,
        group_id: &str,
        expected_tag_id: Option<&str>,
        next_tag_id: Option<&str>,
    ) -> Result<Vec<String>, Error> {
        write_scope::run(&self.connection, |scope| {
            attachments::read_attachment(scope, id)?;
            crate::attachment_revisions::merge::ensure_unmerged(scope, id)?;
            set_group_value(
                scope,
                TagCollection::Files,
                id,
                group_id,
                expected_tag_id,
                next_tag_id,
            )
        })
    }
}

pub(crate) fn assigned_tags(
    connection: &Connection,
    collection: TagCollection,
    id: &str,
) -> Result<Vec<String>, Error> {
    let (table, key) = collection.assignments();
    Ok(connection
        .prepare_cached(&format!(
            "SELECT tag_name FROM {table} WHERE {key} = ?1 ORDER BY tag_name"
        ))?
        .query_map([id], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

pub(crate) fn set_tag(
    connection: &Connection,
    collection: TagCollection,
    id: &str,
    tag: &str,
    present: bool,
    ordinary_only: bool,
) -> Result<(), Error> {
    let name = if present {
        tags::normalize_new(tag)?
    } else {
        // Older Workspaces could already contain names that new writes would reject.
        tags::normalize(tag)?
    };
    if let Some(group) = group_of(connection, collection, &name)? {
        if ordinary_only {
            return Err(Error::TagBecameGroupChoice);
        }
        let previous = selected(connection, collection, id, &group)?;
        let previous = previous.as_ref().map(|tag| tag.name.as_str());
        let removing_choice = !present && previous == Some(&name);
        let next = if present {
            Some(name.as_str())
        } else if removing_choice {
            None
        } else {
            previous
        };
        super::sync::ticket_tags::supersede_waiting_choice(
            connection,
            collection,
            id,
            &group,
            next,
            (!present && !removing_choice).then_some(name.as_str()),
        )?;
        if present && let Some(previous) = previous.filter(|previous| *previous != name) {
            set_assignment(connection, collection, id, previous, false)?;
        }
    }
    if present {
        tags::ensure_name(connection, &name)?;
    }
    set_assignment(connection, collection, id, &name, present)
}

pub(crate) fn set_assignment(
    connection: &Connection,
    collection: TagCollection,
    id: &str,
    tag: &str,
    present: bool,
) -> Result<(), Error> {
    let (table, key) = collection.assignments();
    let sql = if present {
        format!("INSERT OR IGNORE INTO {table} ({key}, tag_name) VALUES (?1, ?2)")
    } else {
        format!("DELETE FROM {table} WHERE {key} = ?1 AND tag_name = ?2")
    };
    connection.prepare_cached(&sql)?.execute(params![id, tag])?;
    Ok(())
}

pub(crate) fn group_of(
    connection: &Connection,
    collection: TagCollection,
    name: &str,
) -> Result<Option<String>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT tag.group_id FROM ticket_tag_definitions AS tag
         JOIN ticket_tag_groups AS tag_group ON tag_group.id = tag.group_id
         WHERE tag.tag_name = ?1 AND (tag_group.scope & ?2) <> 0",
        )?
        .query_row(params![name, collection.bit()], |row| row.get(0))
        .optional()?)
}

pub(crate) fn selected(
    connection: &Connection,
    collection: TagCollection,
    id: &str,
    group_id: &str,
) -> Result<Option<ticket_tag_groups::TagMembership>, Error> {
    let (table, key) = collection.assignments();
    Ok(connection
        .prepare_cached(&format!(
            "SELECT tag.id, tag.tag_name, tag.group_id
             FROM {table} AS assignment
             JOIN ticket_tag_definitions AS tag ON tag.tag_name = assignment.tag_name
             JOIN ticket_tag_groups AS tag_group ON tag_group.id = tag.group_id
             WHERE assignment.{key} = ?1 AND tag.group_id = ?2 AND (tag_group.scope & ?3) <> 0",
        ))?
        .query_row(
            params![id, group_id, collection.bit()],
            ticket_tag_groups::membership_from_row,
        )
        .optional()?)
}

fn set_group_value(
    connection: &Connection,
    collection: TagCollection,
    id: &str,
    group_id: &str,
    expected: Option<&str>,
    next: Option<&str>,
) -> Result<Vec<String>, Error> {
    ticket_tag_groups::require_scoped_group(connection, group_id, collection)?;
    let current = selected(connection, collection, id, group_id)?;
    if current.as_ref().map(|tag| tag.id.as_str()) != expected {
        return Err(Error::TicketTagGroupValueChanged(id.to_owned()));
    }
    let name = ticket_tag_groups::tag_name_in_group(connection, group_id, next)?;
    super::sync::ticket_tags::supersede_waiting_choice(
        connection,
        collection,
        id,
        group_id,
        name.as_deref(),
        None,
    )?;
    if expected != next {
        if let Some(current) = current {
            set_assignment(connection, collection, id, &current.name, false)?;
        }
        if let Some(name) = name {
            set_assignment(connection, collection, id, &name, true)?;
        }
    }
    assigned_tags(connection, collection, id)
}
