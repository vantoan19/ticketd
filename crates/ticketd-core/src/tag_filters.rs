use rusqlite::types::Value;
use serde::{Deserialize, Serialize};

use crate::{Error, TagCollection, TicketTagGroupFilter};

/// Every ordinary tag and active group must match. Choices inside a group are alternatives.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryTagFilter {
    pub tags: Vec<String>,
    pub tag_ids: Vec<String>,
    pub tag_groups: Vec<TicketTagGroupFilter>,
    /// Match only items with no assignments in this collection.
    pub untagged: bool,
}

impl LibraryTagFilter {
    /// Add the collection's filter conditions to a query with numbered parameters.
    /// The caller supplies an internal SQL alias and may reuse the expression across query branches.
    pub(crate) fn conditions(
        &self,
        collection: TagCollection,
        alias: &str,
        values: &mut Vec<Value>,
    ) -> Result<String, Error> {
        let (table, key) = collection.assignments();
        let belongs_to_item = format!("assigned.{key} = {alias}.id");
        let mut sql = String::new();
        for tag in &self.tags {
            let name = tag.trim().to_lowercase();
            if name.is_empty() {
                return Err(Error::EmptyTag);
            }
            values.push(name.into());
            let parameter = values.len();
            sql.push_str(&format!(
                " AND EXISTS (SELECT 1 FROM {table} assigned
                   WHERE {belongs_to_item} AND assigned.tag_name = ?{parameter})"
            ));
        }
        for id in &self.tag_ids {
            values.push(id.clone().into());
            let parameter = values.len();
            sql.push_str(&format!(
                " AND EXISTS (SELECT 1 FROM {table} assigned WHERE {belongs_to_item}
                   AND assigned.tag_name = (SELECT tag_name FROM ticket_tag_definitions WHERE id = ?{parameter}))"
            ));
        }
        let scope = collection.bit();
        for group in &self.tag_groups {
            let choices: Vec<_> = group
                .tag_ids
                .iter()
                .map(Some)
                .chain(group.include_empty.then_some(None))
                .collect();
            if choices.is_empty() {
                continue;
            }
            values.push(group.group_id.clone().into());
            let group_id = values.len();
            values.push(serde_json::to_string(&choices)?.into());
            let choices = values.len();
            // A group outside this collection, or one that was removed, cannot
            // match an empty choice. The group invariant permits one member at most.
            sql.push_str(&format!(
                " AND EXISTS (
                    SELECT 1 FROM ticket_tag_groups g, json_each(?{choices}) choice
                    WHERE g.id = ?{group_id} AND (g.scope & {scope}) <> 0 AND choice.value IS (
                        SELECT tag.id FROM {table} assigned
                        JOIN ticket_tag_definitions tag ON tag.tag_name = assigned.tag_name
                        WHERE {belongs_to_item} AND tag.group_id = g.id
                    )
                )"
            ));
        }
        if self.untagged {
            sql.push_str(&format!(
                " AND NOT EXISTS (SELECT 1 FROM {table} assigned WHERE {belongs_to_item})"
            ));
        }
        Ok(sql)
    }
}
