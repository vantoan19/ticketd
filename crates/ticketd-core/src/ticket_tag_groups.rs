use crate::format::{ChangeToken::Moves, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[
    Table::exported("ticket_tag_appearance", "singleton, other_look", Moves)
        .legacy_export_order(40),
    Table::exported(
        "ticket_tag_definitions",
        "tag_name, id, group_id, color, description, icon",
        Moves,
    )
    .legacy_export_order(39),
    Table::exported(
        "ticket_tag_groups",
        "position, id, name, name_key, look, scope",
        Moves,
    )
    .legacy_export_order(38),
]);

use std::collections::BTreeSet;

use rusqlite::{
    Connection, OptionalExtension, params,
    types::{FromSql, FromSqlError, FromSqlResult, ValueRef},
};
use serde::{Deserialize, Serialize};
use uuid::{Uuid, uuid};

use crate::write_scope::WriteScope;
use crate::{
    Error, TagCollection, Ticket, TicketTagIcon, Workspace, change_token, read_scope, scoped_tags,
    tags, ticket_change, write_scope,
};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TicketTagColor {
    #[default]
    Neutral,
    Red,
    Orange,
    Yellow,
    Green,
    Teal,
    Purple,
}

impl TicketTagColor {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Neutral => "neutral",
            Self::Red => "red",
            Self::Orange => "orange",
            Self::Yellow => "yellow",
            Self::Green => "green",
            Self::Teal => "teal",
            Self::Purple => "purple",
        }
    }
}

impl FromSql for TicketTagColor {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value.as_str()? {
            "neutral" => Ok(Self::Neutral),
            "red" => Ok(Self::Red),
            "orange" => Ok(Self::Orange),
            "yellow" => Ok(Self::Yellow),
            "green" => Ok(Self::Green),
            "teal" => Ok(Self::Teal),
            "purple" => Ok(Self::Purple),
            _ => Err(FromSqlError::InvalidType),
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TicketTagLook {
    Dot,
    Outline,
    #[default]
    Tint,
    Solid,
}

impl TicketTagLook {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Dot => "dot",
            Self::Outline => "outline",
            Self::Tint => "tint",
            Self::Solid => "solid",
        }
    }
}

impl FromSql for TicketTagLook {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value.as_str()? {
            "dot" => Ok(Self::Dot),
            "outline" => Ok(Self::Outline),
            "tint" => Ok(Self::Tint),
            "solid" => Ok(Self::Solid),
            _ => Err(FromSqlError::InvalidType),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketTagGroup {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub look: TicketTagLook,
    #[serde(default = "TagCollection::default_scope")]
    pub scope: BTreeSet<TagCollection>,
}

impl TicketTagGroup {
    pub fn applies_to(&self, collection: TagCollection) -> bool {
        self.scope.contains(&collection)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketTag {
    pub id: String,
    pub name: String,
    pub group_id: Option<String>,
    #[serde(default)]
    pub color: TicketTagColor,
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<TicketTagIcon>,
    #[serde(default)]
    pub usage_count: u64,
    #[serde(default)]
    pub document_usage_count: u64,
    #[serde(default)]
    pub file_usage_count: u64,
    #[serde(default)]
    pub artifact_usage_count: u64,
    /// Notes on boards that are not in Trash.
    #[serde(default)]
    pub note_usage_count: u64,
    /// This tag means a type when applied to a ticket.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub converted_to_type: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketTagVocabulary {
    pub groups: Vec<TicketTagGroup>,
    pub tags: Vec<TicketTag>,
    pub read_only: bool,
    pub other_look: TicketTagLook,
}

/// The value to apply to a group. A null tag clears the group's current value.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TicketTagGroupSelection {
    pub group_id: String,
    #[serde(deserialize_with = "Deserialize::deserialize")]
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
        require_scoped_group(scope, &self.group_id, TagCollection::Tickets)?;
        let previous = selected(scope, &ticket_id, &self.group_id)?;
        let next = tag_name_in_group(scope, &self.group_id, self.tag_id.as_deref())?;
        if let Some(tag) = next.as_deref() {
            if crate::workflows::change_assignment_by_tag(scope, &ticket_id, tag, true, agent)? {
                return Ok(());
            }
            crate::workflows::preserve_type_before_group_tag(
                scope,
                &ticket_id,
                &self.group_id,
                agent,
            )?;
        } else if previous.is_none() {
            crate::workflows::clear_type_in_tag_group(scope, &ticket_id, &self.group_id, agent)?;
        }
        crate::sync::ticket_tags::supersede_waiting_choice(
            scope,
            crate::TagCollection::Tickets,
            &ticket_id,
            &self.group_id,
            next.as_deref(),
            None,
        )?;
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

pub(crate) fn migrate_appearance(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "ALTER TABLE ticket_tag_groups ADD COLUMN look TEXT NOT NULL DEFAULT 'tint'
             CHECK(look IN ('dot', 'outline', 'tint', 'solid'));
         ALTER TABLE ticket_tag_definitions ADD COLUMN color TEXT NOT NULL DEFAULT 'neutral'
             CHECK(color IN ('neutral', 'red', 'orange', 'yellow', 'green', 'teal', 'purple'));
         ALTER TABLE ticket_tag_definitions ADD COLUMN description TEXT;
         CREATE INDEX ticket_tags_by_name ON ticket_tags(tag_name);
         CREATE TABLE ticket_tag_appearance (
             singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
             other_look TEXT NOT NULL CHECK(other_look IN ('dot', 'outline', 'tint', 'solid'))
         );",
    )?;
    change_token::track(connection, "ticket_tag_appearance")
}

pub(crate) fn migrate_icons(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch("ALTER TABLE ticket_tag_definitions ADD COLUMN icon TEXT;")?;
    Ok(())
}

impl Workspace {
    /// Read the workspace-wide ticket vocabulary and group membership in one snapshot.
    pub fn ticket_tag_vocabulary(&self) -> Result<TicketTagVocabulary, Error> {
        read_scope::run(&self.connection, |connection| {
            let groups = connection
                .prepare_cached(
                    "SELECT id, name, look, scope FROM ticket_tag_groups ORDER BY position",
                )?
                .query_map([], group_from_row)?
                .collect::<Result<_, _>>()?;
            let tags = connection
                .prepare_cached(
                    "WITH
                         ticket_counts AS (
                             SELECT tag_name, COUNT(*) AS cnt
                               FROM ticket_tags
                              GROUP BY tag_name
                         ),
                         doc_counts AS (
                             SELECT tag_name, COUNT(*) AS cnt
                               FROM document_tags
                              GROUP BY tag_name
                         ),
                         att_counts AS (
                             SELECT tag_name, COUNT(*) AS cnt
                               FROM attachment_tags
                              GROUP BY tag_name
                         ),
                         art_counts AS (
                             SELECT tag_name, COUNT(*) AS cnt
                               FROM artifact_tags
                              GROUP BY tag_name
                         ),
                         note_counts AS (
                             SELECT assignment.tag_name, COUNT(*) AS cnt
                               FROM note_tags AS assignment
                               JOIN notes ON notes.id = assignment.note_id
                               JOIN boards ON boards.id = notes.board_id
                              WHERE NOT notes.withdrawn AND notes.trashed_at IS NULL
                                AND NOT boards.trashed
                              GROUP BY assignment.tag_name
                         )
                     SELECT definition.id,
                            definition.tag_name,
                            definition.group_id,
                            definition.color,
                            definition.description,
                            definition.icon,
                            COALESCE(ticket_counts.cnt, 0),
                            COALESCE(doc_counts.cnt, 0),
                            COALESCE(att_counts.cnt, 0),
                            COALESCE(art_counts.cnt, 0),
                            COALESCE(note_counts.cnt, 0),
                            EXISTS (
                                SELECT 1 FROM ticket_types t, json_each(t.took_tags) a
                                 WHERE t.trashed = 0 AND a.value = definition.tag_name
                            )
                       FROM ticket_tag_definitions AS definition
                       LEFT JOIN ticket_counts ON ticket_counts.tag_name = definition.tag_name
                       LEFT JOIN doc_counts ON doc_counts.tag_name = definition.tag_name
                       LEFT JOIN att_counts ON att_counts.tag_name = definition.tag_name
                       LEFT JOIN art_counts ON art_counts.tag_name = definition.tag_name
                       LEFT JOIN note_counts ON note_counts.tag_name = definition.tag_name
                      ORDER BY definition.tag_name",
                )?
                .query_map([], |row| {
                    let mut tag = tag_from_row(row)?;
                    tag.converted_to_type = row.get(11)?;
                    Ok(tag)
                })?
                .collect::<Result<_, _>>()?;
            Ok(TicketTagVocabulary {
                groups,
                tags,
                read_only: connection.is_readonly("main")?,
                other_look: connection
                    .prepare_cached(
                        "SELECT other_look FROM ticket_tag_appearance WHERE singleton = 1",
                    )?
                    .query_row([], |row| row.get(0))
                    .optional()?
                    .unwrap_or(TicketTagLook::Dot),
            })
        })
    }

    /// Change the shared color of a tag without modifying its assignments.
    pub fn update_ticket_tag_color(
        &mut self,
        id: &str,
        color: TicketTagColor,
    ) -> Result<(), Error> {
        write_scope::run(&self.connection, |scope| {
            let changed = scope.execute(
                "UPDATE ticket_tag_definitions SET color = ?1 WHERE id = ?2",
                params![color.as_str(), id],
            )?;
            if changed == 0 {
                return Err(Error::TicketTagNotFound);
            }
            Ok(())
        })
    }

    /// Set or clear the shared icon of a tag without modifying its assignments.
    pub fn update_ticket_tag_icon(
        &mut self,
        id: &str,
        icon: Option<&TicketTagIcon>,
    ) -> Result<(), Error> {
        let icon = icon
            .map(|icon| {
                icon.validate()?;
                serde_json::to_string(icon).map_err(Error::from)
            })
            .transpose()?;
        write_scope::run(&self.connection, |scope| {
            let changed = scope.execute(
                "UPDATE ticket_tag_definitions SET icon = ?1 WHERE id = ?2",
                params![icon, id],
            )?;
            if changed == 0 {
                return Err(Error::TicketTagNotFound);
            }
            Ok(())
        })
    }

    /// Set or clear the one-line description of a workspace tag.
    pub fn update_ticket_tag_description(
        &mut self,
        id: &str,
        description: Option<&str>,
    ) -> Result<(), Error> {
        let description = validate_description(description)?;
        write_scope::run(&self.connection, |scope| {
            let changed = scope.execute(
                "UPDATE ticket_tag_definitions SET description = ?1 WHERE id = ?2",
                params![description, id],
            )?;
            if changed == 0 {
                return Err(Error::TicketTagNotFound);
            }
            Ok(())
        })
    }

    /// Set the look of a group, or the shared look of Other tags.
    pub fn update_ticket_tag_look(
        &mut self,
        group_id: Option<&str>,
        look: TicketTagLook,
    ) -> Result<(), Error> {
        write_scope::run(&self.connection, |scope| {
            if let Some(group_id) = group_id {
                let changed = scope.execute(
                    "UPDATE ticket_tag_groups SET look = ?1 WHERE id = ?2",
                    params![look.as_str(), group_id],
                )?;
                if changed == 0 {
                    return Err(Error::TicketTagGroupNotFound);
                }
            } else {
                scope.execute(
                    "INSERT INTO ticket_tag_appearance (singleton, other_look) VALUES (1, ?1)
                     ON CONFLICT(singleton) DO UPDATE SET other_look = excluded.other_look",
                    [look.as_str()],
                )?;
            }
            Ok(())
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
            require_scoped_group(scope, group_id, TagCollection::Tickets)?;
            let previous = selected(scope, &ticket_id, group_id)?;
            if previous.as_ref().map(|tag| tag.id.as_str()) != expected_tag_id {
                let matches_alias = previous.is_none()
                    && match tag_name_in_group(scope, group_id, expected_tag_id) {
                        Ok(Some(tag)) => {
                            crate::workflows::alias_matches_ticket(scope, &ticket_id, &tag)?
                        }
                        Ok(None) | Err(Error::TicketTagNotInGroup | Error::TicketTagNotFound) => {
                            false
                        }
                        Err(error) => return Err(error),
                    };
                if !matches_alias {
                    return Err(Error::TicketTagGroupValueChanged(reference.to_owned()));
                }
            }
            let next = tag_name_in_group(scope, group_id, next_tag_id)?;
            if let Some(tag) = next.as_deref() {
                if crate::workflows::change_assignment_by_tag(scope, &ticket_id, tag, true, None)? {
                    return Ok(());
                }
                crate::workflows::preserve_type_before_group_tag(
                    scope, &ticket_id, group_id, None,
                )?;
            } else if previous.is_none() {
                crate::workflows::clear_type_in_tag_group(scope, &ticket_id, group_id, None)?;
            }
            crate::sync::ticket_tags::supersede_waiting_choice(
                scope,
                crate::TagCollection::Tickets,
                &ticket_id,
                group_id,
                next.as_deref(),
                None,
            )?;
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

pub(crate) fn tag_name_in_group(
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
        look: TicketTagLook::Tint,
        scope: TagCollection::default_scope(),
    })
}

pub(crate) fn group_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TicketTagGroup> {
    Ok(TicketTagGroup {
        id: row.get(0)?,
        name: row.get(1)?,
        look: row.get(2)?,
        scope: scoped_tags::collections(row.get(3)?),
    })
}

pub(crate) fn group_by_id(
    connection: &Connection,
    id: &str,
) -> Result<Option<TicketTagGroup>, Error> {
    Ok(connection
        .prepare_cached("SELECT id, name, look, scope FROM ticket_tag_groups WHERE id = ?1")?
        .query_row([id], group_from_row)
        .optional()?)
}

fn tag_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TicketTag> {
    Ok(TicketTag {
        id: row.get(0)?,
        name: row.get(1)?,
        group_id: row.get(2)?,
        color: row.get(3)?,
        description: row.get(4)?,
        icon: row
            .get::<_, Option<String>>(5)?
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    5,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })?,
        usage_count: row.get(6)?,
        document_usage_count: row.get(7)?,
        file_usage_count: row.get(8)?,
        artifact_usage_count: row.get(9)?,
        note_usage_count: row.get(10)?,
        converted_to_type: false,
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
         RETURNING id, tag_name, group_id, color, description, icon, 0, 0, 0, 0, 0",
        params![group_id, name],
        tag_from_row,
    )?)
}

pub(crate) fn validate_description(description: Option<&str>) -> Result<Option<&str>, Error> {
    const MAX_DESCRIPTION: usize = 240;
    let description = description.map(str::trim).filter(|text| !text.is_empty());
    if description
        .is_some_and(|text| text.chars().count() > MAX_DESCRIPTION || text.contains(['\r', '\n']))
    {
        return Err(Error::InvalidTicketTagDescription {
            max: MAX_DESCRIPTION,
        });
    }
    Ok(description)
}

pub(crate) fn id_for_name(name: &str) -> String {
    // Legacy flat sync identifies a tag by its stored name.
    const TAG_NAMESPACE: Uuid = uuid!("e8c8aa24-34c4-4e0a-a898-37456ce30366");
    Uuid::new_v5(&TAG_NAMESPACE, name.as_bytes()).to_string()
}

pub(crate) fn define_tag(connection: &Connection, name: &str) -> Result<(), Error> {
    let id = id_for_name(name);
    connection
        .prepare_cached("INSERT INTO ticket_tag_definitions (tag_name, id) VALUES (?1, ?2)")?
        .execute(params![name, id])?;
    Ok(())
}

/// Remove the tag created by an unused template within its guarded Undo transaction.
pub(crate) fn remove_unused_template_tag(
    connection: &Connection,
    tag: &TicketTag,
) -> Result<(), Error> {
    // Record a regular layout change before removing the local vocabulary row.
    crate::ticket_tag_moves::set_group(connection, &tag.id, None)?;
    connection.execute(
        "DELETE FROM ticket_tag_definitions WHERE id = ?1",
        [&tag.id],
    )?;
    connection.execute("DELETE FROM tags WHERE name = ?1", [&tag.name])?;
    Ok(())
}

pub(crate) fn group_of(connection: &Connection, name: &str) -> Result<Option<String>, Error> {
    scoped_tags::group_of(connection, TagCollection::Tickets, name)
}

pub(crate) fn require_scoped_group(
    connection: &Connection,
    group_id: &str,
    collection: TagCollection,
) -> Result<(), Error> {
    group_by_id(connection, group_id)?
        .filter(|group| group.applies_to(collection))
        .ok_or(Error::TicketTagGroupNotFound)?;
    Ok(())
}

pub(crate) struct TagMembership {
    pub id: String,
    pub name: String,
    pub group_id: Option<String>,
}

pub(crate) fn membership_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TagMembership> {
    Ok(TagMembership {
        id: row.get(0)?,
        name: row.get(1)?,
        group_id: row.get(2)?,
    })
}

pub(crate) fn selected(
    connection: &Connection,
    ticket_id: &str,
    group_id: &str,
) -> Result<Option<TagMembership>, Error> {
    scoped_tags::selected(connection, TagCollection::Tickets, ticket_id, group_id)
}
