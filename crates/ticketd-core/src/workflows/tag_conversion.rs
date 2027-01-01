//! Ticket-only aliases for tags taken over by ticket types.

pub(crate) mod merge;

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

use super::{StoredType, TicketType, TypeEntries, count, name_key, save_type, validation};
use crate::{Error, events, tags, ticket_tag_groups};

pub(super) fn migrate(connection: &Transaction<'_>) -> Result<(), Error> {
    // A tag-derived and a native type can be created independently under the
    // same original name. Their IDs are stable, so keep both definitions.
    let legacy: bool =
        connection.pragma_query_value(None, "legacy_alter_table", |row| row.get(0))?;
    connection.pragma_update(None, "legacy_alter_table", true)?;
    let schema = connection.execute_batch(
        "CREATE TABLE ticket_types_with_aliases (
             id TEXT NOT NULL PRIMARY KEY, key TEXT NOT NULL, name TEXT NOT NULL,
             about TEXT NOT NULL DEFAULT '', icon TEXT NOT NULL DEFAULT '',
             color TEXT NOT NULL DEFAULT 'neutral', position INTEGER NOT NULL DEFAULT 0,
             description TEXT NOT NULL DEFAULT '', agent_id TEXT, instructions TEXT NOT NULL DEFAULT '',
             trashed INTEGER NOT NULL DEFAULT 0, workflow_id TEXT,
             took_tags TEXT NOT NULL DEFAULT '[]');
         INSERT INTO ticket_types_with_aliases (
             id, key, name, about, icon, color, position, description, agent_id,
             instructions, trashed, workflow_id
         ) SELECT id, key, name, about, icon, color, position, description, agent_id,
             instructions, trashed, workflow_id FROM ticket_types;
         DROP TABLE ticket_types;
         ALTER TABLE ticket_types_with_aliases RENAME TO ticket_types;
         ALTER TABLE tickets ADD COLUMN type_tag TEXT;
         CREATE INDEX tickets_type_tag ON tickets(type_tag) WHERE type_tag IS NOT NULL;
         CREATE TABLE kept_type_tags (
             tag_id TEXT PRIMARY KEY REFERENCES ticket_tag_definitions(id) ON DELETE CASCADE
         );"
    );
    connection.pragma_update(None, "legacy_alter_table", legacy)?;
    schema?;
    crate::sync::capture::capture_ticket_types(connection)?;
    crate::sync::capture::migrate_unchanged_tickets(connection)?;
    connection.execute_batch(
        "DROP TRIGGER workspace_event_ticket_type;
         CREATE TRIGGER workspace_event_ticket_type AFTER UPDATE OF chosen_type, type_tag ON tickets
         WHEN (OLD.chosen_type IS NOT NEW.chosen_type OR OLD.type_tag IS NOT NEW.type_tag)
             AND OLD.type_id IS NOT NEW.type_id BEGIN
             INSERT INTO workspace_events (type, ticket_id, previous, current, actor)
             SELECT 'ticket.updated', NEW.id,
                 json_object('ticket_type', OLD.type_id), json_object('ticket_type', NEW.type_id),
                 CASE (SELECT applying FROM sync_capture) WHEN 1 THEN 'workspace_sync' ELSE 'person' END;
         END;",
    )?;
    if !crate::format::defer_fresh_triggers_active_on(connection)? {
        adopt_waiting_aliases(connection)?;
    }
    Ok(())
}

fn adopt_waiting_aliases(connection: &Connection) -> Result<(), Error> {
    let pending = connection
        .prepare_cached(
            "SELECT COALESCE(f.wanted, f.content) FROM sync_files f
          JOIN ticket_types t ON t.id = f.id
         WHERE f.kind = 'ticket_type'
           AND instr(COALESCE(f.wanted, f.content), char(10) || 'took_tags:') > 0",
        )?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut affected = BTreeSet::new();
    quietly(connection, || {
        for bytes in pending {
            let Ok(record) = crate::SyncRecord::parse(&bytes) else {
                continue;
            };
            if let Some(crate::SyncValue::Set(names)) = record.fields.get("took_tags") {
                connection
                    .prepare_cached("UPDATE ticket_types SET took_tags = ?2 WHERE id = ?1")?
                    .execute(params![record.id, serde_json::to_string(names)?])?;
                affected.extend(names.iter().cloned());
            }
        }
        for name in affected {
            refresh_tag(connection, &name)?;
        }
        Ok(())
    })
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TagConversionChoice {
    pub tag_id: String,
    pub decision: TagConversionDecision,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TagConversionDecision {
    NewType { name: String },
    ExistingType { type_id: String },
    KeepTag,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagConversionOffer {
    pub group_name: String,
    pub ticket_count: u32,
    pub tag_count: u32,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagConversionPreview {
    pub offer: TagConversionOffer,
    pub tags: Vec<TagConversionRow>,
    pub ready: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagConversionRow {
    pub tag_id: String,
    pub name: String,
    pub ticket_count: u32,
    pub field_count: u32,
    pub automation_count: u32,
    pub keeps_chosen_type_count: u32,
    pub decision: Option<TagConversionDecision>,
}

struct Candidate {
    id: String,
    name: String,
    color: crate::TicketTagColor,
    description: Option<String>,
    icon: Option<crate::TicketTagIcon>,
}

fn candidates(connection: &Connection) -> Result<Option<(String, Vec<Candidate>)>, Error> {
    let group: Option<(String, String)> = connection
        .prepare_cached(
            "SELECT id, name FROM ticket_tag_groups
             WHERE name_key = 'type' AND (scope & 1) <> 0",
        )?
        .query_row([], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    let Some((id, name)) = group else {
        return Ok(None);
    };
    let members = connection
        .prepare_cached(
            "SELECT d.id, d.tag_name, d.color, d.description, d.icon
             FROM ticket_tag_definitions d
             WHERE d.group_id = ?1 AND NOT EXISTS (
                SELECT 1 FROM kept_type_tags k WHERE k.tag_id = d.id
             ) AND NOT EXISTS (
                SELECT 1 FROM ticket_types tt, json_each(tt.took_tags) a
                WHERE tt.trashed = 0 AND a.value = d.tag_name
             ) ORDER BY d.tag_name, d.id",
        )?
        .query_map([id], |row| {
            Ok(Candidate {
                id: row.get(0)?,
                name: row.get(1)?,
                color: row.get(2)?,
                description: row.get(3)?,
                icon: row
                    .get::<_, Option<String>>(4)?
                    .map(|icon| {
                        serde_json::from_str(&icon).map_err(|error| {
                            rusqlite::Error::FromSqlConversionFailure(
                                4,
                                rusqlite::types::Type::Text,
                                Box::new(error),
                            )
                        })
                    })
                    .transpose()?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Some((name, members)))
}

type ReviewMembership = Vec<(
    String,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
)>;

fn membership(connection: &Connection, tag: &str) -> Result<ReviewMembership, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT t.id, t.type_id, t.status, t.project_status_id, t.project_id
               FROM ticket_tags a JOIN tickets t ON t.id = a.ticket_id
              WHERE a.tag_name = ?1 ORDER BY t.id",
        )?
        .query_map([tag], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?
        .collect::<Result<_, _>>()?)
}

pub(super) fn offer(connection: &Connection) -> Result<Option<TagConversionOffer>, Error> {
    let Some((group_name, members)) = candidates(connection)? else {
        return Ok(None);
    };
    let names = members.iter().map(|tag| &tag.name).collect::<Vec<_>>();
    let ticket_count: u32 = connection
        .prepare_cached(
            "SELECT COUNT(DISTINCT ticket_id) FROM ticket_tags
             WHERE tag_name IN (SELECT value FROM json_each(?1))",
        )?
        .query_row([serde_json::to_string(&names)?], |row| row.get(0))?;
    Ok((ticket_count != 0).then_some(TagConversionOffer {
        group_name,
        ticket_count,
        tag_count: count(members.len()),
    }))
}

pub(super) struct PlannedConversion {
    pub preview: TagConversionPreview,
    pub affected: BTreeSet<String>,
    pub basis_members: Vec<ReviewMembership>,
    pub replacements: BTreeMap<String, String>,
    pub kept: Vec<String>,
}

pub(super) fn plan(
    connection: &Connection,
    types: &mut BTreeMap<String, StoredType>,
    choices: &[TagConversionChoice],
) -> Result<PlannedConversion, Error> {
    let (group_name, candidates) =
        candidates(connection)?.ok_or_else(|| validation("the Type tag group is unavailable"))?;
    let mut selected = choices
        .iter()
        .map(|choice| (choice.tag_id.as_str(), &choice.decision))
        .collect::<BTreeMap<_, _>>();
    if selected.len() != choices.len() {
        return Err(validation("choose what each Type tag becomes once"));
    }
    if selected
        .keys()
        .any(|id| !candidates.iter().any(|tag| tag.id == *id))
    {
        // A conversion, a membership edit, or a sync can make the dialog's
        // choices obsolete. Return the current rows so they can be reviewed.
        selected.retain(|id, _| candidates.iter().any(|tag| tag.id == *id));
    }
    let complete = selected.len() == choices.len();
    let fields = crate::fields::workspace_type_placements(connection)?;
    let mut all_tickets = BTreeSet::new();
    let mut affected = BTreeSet::new();
    let mut basis_members = Vec::new();
    let mut replacements = BTreeMap::new();
    let has_types = types.values().any(|stored| !stored.trashed);
    let mut rows = Vec::new();
    let mut kept = Vec::new();
    for tag in candidates {
        let attached = membership(connection, &tag.name)?;
        let chosen = selected.get(tag.id.as_str()).copied();
        let same_name = types
            .values()
            .filter(|kind| !kind.trashed && name_key(&kind.ticket_type.name) == tag.name)
            .map(|kind| &kind.ticket_type.id)
            .collect::<Vec<_>>();
        let proposal = match same_name.as_slice() {
            [id] => Some(TagConversionDecision::ExistingType {
                type_id: (*id).clone(),
            }),
            [] if !has_types => Some(TagConversionDecision::NewType {
                name: title(&tag.name),
            }),
            _ => None,
        };
        let field_count = count(
            fields
                .values()
                .filter(|types| types.contains(&tag.name))
                .count(),
        );
        let automation_count = crate::automations::count_using_ticket_tag(connection, &tag.name)?;
        rows.push(TagConversionRow {
            tag_id: tag.id.clone(),
            name: tag.name.clone(),
            ticket_count: count(attached.len()),
            field_count,
            automation_count,
            keeps_chosen_type_count: count(attached.iter().filter(|row| row.1.is_some()).count()),
            decision: chosen.cloned().or(proposal),
        });
        all_tickets.extend(attached.iter().map(|row| row.0.clone()));
        match chosen {
            Some(TagConversionDecision::KeepTag) => kept.push(tag.id),
            Some(decision) => {
                let destination = take_alias(connection, types, &tag, decision)?;
                for (id, chosen, _, _, _) in &attached {
                    affected.insert(id.clone());
                    if chosen.is_none() {
                        replacements.insert(id.clone(), destination.clone());
                    }
                }
            }
            None => {}
        }
        basis_members.push(attached);
    }
    if all_tickets.is_empty() && choices.is_empty() {
        return Err(validation("the Type tag group is not used on tickets"));
    }
    let ready = complete
        && !all_tickets.is_empty()
        && rows.len() == selected.len()
        && !rows.is_empty()
        && rows
            .iter()
            .all(|row| selected.contains_key(row.tag_id.as_str()))
        && choices
            .iter()
            .any(|choice| choice.decision != TagConversionDecision::KeepTag);
    Ok(PlannedConversion {
        preview: TagConversionPreview {
            offer: TagConversionOffer {
                group_name,
                ticket_count: count(all_tickets.len()),
                tag_count: count(rows.len()),
            },
            tags: rows,
            ready,
        },
        affected,
        basis_members,
        replacements,
        kept,
    })
}

fn title(tag: &str) -> String {
    let mut chars = tag.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

fn take_alias(
    connection: &Connection,
    types: &mut BTreeMap<String, StoredType>,
    tag: &Candidate,
    decision: &TagConversionDecision,
) -> Result<String, Error> {
    let id = match decision {
        TagConversionDecision::KeepTag => {
            return Err(validation("only converted tags name a destination type"));
        }
        TagConversionDecision::ExistingType { type_id } => type_id.clone(),
        TagConversionDecision::NewType { name } => {
            let entries = TypeEntries {
                name: Some(name.clone()),
                color: Some(tag.color),
                about: tag.description.clone(),
                icon: match &tag.icon {
                    Some(crate::TicketTagIcon::Builtin { glyph }) => {
                        Some(glyph.as_str().to_owned())
                    }
                    _ => None,
                },
                ..TypeEntries::default()
            };
            // The display name may be edited. The original tag still owns the identity.
            let mut scratch = types.clone();
            let temporary = save_type(connection, &mut scratch, None, &entries)?;
            let mut converted = scratch
                .remove(&temporary)
                .ok_or_else(|| validation("could not prepare the ticket type"))?;
            converted.ticket_type.id.clone_from(&tag.id);
            converted.key.clone_from(&tag.name);
            if types
                .values()
                .any(|kind| kind.key == tag.name && kind.ticket_type.id != tag.id)
            {
                return Err(validation(format!(
                    "use the existing type with original name {:?} for this tag",
                    tag.name
                )));
            }
            if let Some(previous) = types.get(&tag.id) {
                converted
                    .ticket_type
                    .took_tags
                    .clone_from(&previous.ticket_type.took_tags);
            }
            types.insert(tag.id.clone(), converted);
            tag.id.clone()
        }
    };
    let target = types
        .get_mut(&id)
        .filter(|kind| !kind.trashed)
        .ok_or_else(|| validation("that destination ticket type is unavailable"))?;
    if !target.ticket_type.took_tags.contains(&tag.name) {
        target.ticket_type.took_tags.push(tag.name.clone());
        target.ticket_type.took_tags.sort_unstable();
    }
    Ok(id)
}

pub(crate) fn aliases(connection: &Connection) -> Result<BTreeMap<String, String>, Error> {
    let claims = connection
        .prepare_cached(
            "SELECT a.value, t.id FROM ticket_types t, json_each(t.took_tags) a
         WHERE t.trashed = 0 ORDER BY t.id",
        )?
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut aliases = BTreeMap::new();
    for (name, id) in claims {
        if id == ticket_tag_groups::id_for_name(&name) || !aliases.contains_key(&name) {
            aliases.insert(name, id);
        }
    }
    Ok(aliases)
}

pub(crate) fn alias(connection: &Connection, tag: &str) -> Result<Option<String>, Error> {
    let tag = tags::normalize(tag)?;
    let original_id = ticket_tag_groups::id_for_name(&tag);
    Ok(connection
        .prepare_cached(
            "SELECT t.id FROM ticket_types t, json_each(t.took_tags) alias
             WHERE t.trashed = 0 AND alias.value = ?1
             ORDER BY t.id <> ?2, t.id LIMIT 1",
        )?
        .query_row(params![tag, original_id], |row| row.get(0))
        .optional()?)
}

pub(super) fn aliases_changed(before: Option<&StoredType>, after: &StoredType) -> bool {
    let empty = Vec::new();
    before
        .filter(|kind| !kind.trashed)
        .map_or(&empty, |kind| &kind.ticket_type.took_tags)
        != if after.trashed {
            &empty
        } else {
            &after.ticket_type.took_tags
        }
}

pub(crate) fn quietly<T>(
    connection: &Connection,
    apply: impl FnOnce() -> Result<T, Error>,
) -> Result<T, Error> {
    let actor = events::actor(connection)?;
    let capture: i64 =
        connection.query_row("SELECT applying FROM sync_capture", [], |row| row.get(0))?;
    connection.execute("UPDATE sync_capture SET applying = 1", [])?;
    events::set_actor(connection, Some(events::Acting::Silent))?;
    let result = apply();
    events::set_actor(connection, actor)?;
    connection.execute("UPDATE sync_capture SET applying = ?1", [capture])?;
    result
}

pub(crate) fn refresh_tag(connection: &Connection, name: &str) -> Result<(), Error> {
    let target = alias(connection, name)?;
    let tickets = connection
        .prepare_cached(
            "SELECT t.id, COALESCE(c.id, ?2)
           FROM tickets t LEFT JOIN ticket_types c ON c.id = t.chosen_type AND c.trashed = 0
          WHERE t.type_tag = ?1 OR (?2 IS NOT NULL AND t.id IN (
             SELECT ticket_id FROM ticket_tags WHERE tag_name = ?1
          ))",
        )?
        .query_map(params![name, target], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    quietly(connection, || {
        for (id, effective) in tickets {
            let active_tag = target.as_ref().map(|_| name);
            if active_tag.is_none() {
                // The remembered raw tag is still available as an ordinary assignment.
                restore_explicit_tag(connection, &id, name)?;
            }
            project_ticket(connection, &id, active_tag, effective.as_deref())?;
        }
        if target.is_some() {
            connection.execute("DELETE FROM ticket_tags WHERE tag_name = ?1", [name])?;
        }
        Ok(())
    })
}

fn project_ticket(
    connection: &Connection,
    id: &str,
    tag: Option<&str>,
    effective: Option<&str>,
) -> Result<(), Error> {
    let (project, kind, current_step, current_type): (
        Option<String>,
        String,
        Option<String>,
        Option<String>,
    ) = connection
        .prepare_cached(
            "SELECT project_id, status, project_status_id, type_id FROM tickets WHERE id = ?1",
        )?
        .query_row([id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?;
    let write = |step: Option<&str>| {
        connection.prepare_cached(
            "UPDATE tickets SET type_tag = ?2, type_id = ?3, project_status_id = ?4
             WHERE id = ?1 AND (type_tag IS NOT ?2 OR type_id IS NOT ?3 OR project_status_id IS NOT ?4)",
        )?.execute(params![id, tag, effective, step])?;
        Ok(())
    };
    let old_owner =
        crate::statuses::owner_for_type(connection, project.as_deref(), current_type.as_deref())?;
    let new_owner = crate::statuses::owner_for_type(connection, project.as_deref(), effective)?;
    let kind = kind.parse()?;
    let current_fits = match current_step.as_ref() {
        Some(step) => crate::statuses::belongs_for_type(
            connection,
            step,
            project.as_deref(),
            effective,
            kind,
        )?,
        None => true,
    };
    if old_owner == new_owner && current_fits {
        return write(current_step.as_deref());
    }
    crate::sync::engine::preserve_status_during_type_projection(connection, id, |wanted| {
        let Some(wanted) = wanted else {
            return write(None);
        };
        let step = crate::statuses::carried_for_type(
            connection,
            Some(wanted),
            project.as_deref(),
            effective,
            kind,
        )?;
        write(step.as_deref())
    })
}

pub(crate) fn refresh_type_choice(connection: &Connection, id: &str) -> Result<(), Error> {
    let names = connection
        .prepare_cached(
            "SELECT DISTINCT type_tag FROM tickets WHERE chosen_type = ?1 AND type_tag IS NOT NULL",
        )?
        .query_map([id], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for name in names {
        refresh_tag(connection, &name)?;
    }
    Ok(())
}

pub(super) fn restore_explicit_tag(
    connection: &Connection,
    id: &str,
    name: &str,
) -> Result<bool, Error> {
    tags::ensure_name(connection, name)?;
    let added = connection.execute(
        "INSERT OR IGNORE INTO ticket_tags(ticket_id, tag_name)
         SELECT ?1, ?2 WHERE NOT EXISTS(
            SELECT 1 FROM ticket_tags a JOIN ticket_tag_definitions d ON a.tag_name = d.tag_name
            WHERE a.ticket_id = ?1 AND d.group_id = (
                SELECT group_id FROM ticket_tag_definitions WHERE tag_name = ?2
            )
         )",
        params![id, name],
    )?;
    Ok(added != 0)
}

pub(super) fn remove_restored_tag(
    connection: &Connection,
    id: &str,
    name: &str,
) -> Result<(), Error> {
    connection.execute(
        "DELETE FROM ticket_tags WHERE ticket_id = ?1 AND tag_name = ?2",
        params![id, name],
    )?;
    quietly(connection, || {
        connection.execute(
            "UPDATE tickets SET type_tag = NULL WHERE id = ?1 AND type_tag = ?2",
            params![id, name],
        )?;
        Ok(())
    })
}

pub(crate) fn raw_tag(connection: &Connection, id: &str) -> Result<Option<String>, Error> {
    Ok(connection
        .prepare_cached("SELECT type_tag FROM tickets WHERE id = ?1")?
        .query_row([id], |row| row.get(0))?)
}

pub(crate) fn take_incoming_alias(
    connection: &Connection,
    assignments: &mut BTreeSet<String>,
) -> Result<Option<(String, String)>, Error> {
    let aliases = aliases(connection)?;
    let selected = assignments
        .iter()
        .find_map(|tag| aliases.get(tag).map(|target| (tag.clone(), target.clone())));
    if let Some((tag, _)) = &selected {
        assignments.remove(tag);
    }
    Ok(selected)
}

pub(super) fn restore_alias_to_ticket(
    connection: &Connection,
    id: &str,
    name: &str,
) -> Result<(), Error> {
    if let Some(target) = alias(connection, name)? {
        let effective = connection.prepare_cached(
            "SELECT COALESCE((SELECT id FROM ticket_types WHERE id = t.chosen_type AND trashed = 0), ?2)
             FROM tickets t WHERE t.id = ?1",
        )?.query_row(params![id, target], |row| row.get::<_, String>(0))?;
        quietly(connection, || {
            project_ticket(connection, id, Some(name), Some(&effective))
        })?;
    } else {
        restore_explicit_tag(connection, id, name)?;
    }
    Ok(())
}

pub(super) fn turn_back_tag(kind: &TicketType) -> Option<&str> {
    kind.took_tags
        .iter()
        .find(|tag| ticket_tag_groups::id_for_name(tag) == kind.id)
        .or_else(|| kind.took_tags.first())
        .map(String::as_str)
}
