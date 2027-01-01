//! A synced explicit type and the tag that stood for it are one classification.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::aliases;
use crate::sync::merge::{Conflict, Fields, Merged};
use crate::sync_files::TICKET_TYPE;
use crate::{Error, SyncValue};

pub(crate) const CLASSIFICATION: &str = "ticket_classification";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Choice {
    chosen: Option<String>,
    alias: Option<(String, String)>,
}

#[derive(Default)]
pub(crate) struct Vocabulary {
    aliases: BTreeMap<String, String>,
    types: BTreeMap<String, bool>,
}

#[derive(PartialEq, Eq)]
enum Meaning<'a> {
    Live(&'a str),
    Deleted(&'a str),
    Empty,
}

impl Vocabulary {
    pub(crate) fn load(connection: &Connection) -> Result<Self, Error> {
        let aliases = aliases(connection)?;
        let types = if aliases.is_empty() {
            BTreeMap::new()
        } else {
            connection
                .prepare_cached("SELECT id, trashed FROM ticket_types")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<Result<BTreeMap<_, _>, _>>()?
        };
        Ok(Self { aliases, types })
    }

    fn extract(&self, fields: &Fields) -> Choice {
        let find_grouped = || {
            fields.iter().find_map(|(field, value)| {
                if field.starts_with("tag_group_")
                    && let SyncValue::Text(tag) = value
                    && self.aliases.contains_key(tag)
                {
                    return Some((field.clone(), tag.clone()));
                }
                None
            })
        };
        let find_flat = || match fields.get("tags") {
            Some(SyncValue::Set(tags)) => tags
                .iter()
                .find(|name| self.aliases.contains_key(*name))
                .map(|name| ("tags".to_owned(), name.clone())),
            _ => None,
        };
        Choice {
            chosen: match fields.get(TICKET_TYPE) {
                Some(SyncValue::Text(id)) => Some(id.clone()),
                _ => None,
            },
            alias: find_grouped().or_else(find_flat),
        }
    }

    fn meaning<'a>(&'a self, choice: &'a Choice) -> Meaning<'a> {
        if let Some(chosen) = choice
            .chosen
            .as_deref()
            .filter(|id| self.types.get(*id) == Some(&false))
        {
            Meaning::Live(chosen)
        } else if let Some(id) = choice
            .alias
            .as_ref()
            .and_then(|(_, name)| self.aliases.get(name))
        {
            Meaning::Live(id)
        } else if let Some(chosen) = choice.chosen.as_deref() {
            Meaning::Deleted(chosen)
        } else {
            Meaning::Empty
        }
    }

    fn equivalent(&self, a: &Choice, b: &Choice) -> bool {
        let a_meaning = self.meaning(a);
        let b_meaning = self.meaning(b);
        if a_meaning == b_meaning {
            return match (&a.alias, &b.alias, &a_meaning) {
                (Some((_, left)), Some((_, right)), Meaning::Live(_))
                    if a.chosen.is_none() && b.chosen.is_none() =>
                {
                    left == right
                }
                _ => true,
            };
        }
        matches!(
            (a_meaning, b_meaning),
            (Meaning::Deleted(_), Meaning::Empty) | (Meaning::Empty, Meaning::Deleted(_))
        )
    }

    fn winner<'a>(
        &self,
        base: &'a Choice,
        local: &'a Choice,
        remote: &'a Choice,
    ) -> Option<&'a Choice> {
        let (ours, theirs) = (self.meaning(local), self.meaning(remote));
        let local_changed = !self.equivalent(base, local);
        let remote_changed = !self.equivalent(base, remote);
        match (local_changed, remote_changed) {
            (true, false) => Some(local),
            (false, true) => Some(remote),
            (false, false) if matches!(self.meaning(base), Meaning::Deleted(_)) => {
                if local.chosen.is_none() {
                    Some(local)
                } else {
                    Some(remote)
                }
            }
            // Keep the storage spelling unless an actual edit promotes the alias so
            // an adjacent, independent group tag can be retained.
            (false, false) => Some(remote),
            (true, true) if ours == theirs => {
                if local
                    .chosen
                    .as_deref()
                    .is_some_and(|id| self.types.get(id) == Some(&false))
                {
                    Some(local)
                } else {
                    Some(remote)
                }
            }
            (true, true) if matches!(ours, Meaning::Deleted(_)) => Some(remote),
            (true, true) if matches!(theirs, Meaning::Deleted(_)) => Some(local),
            _ => None,
        }
    }

    fn value(choice: &Choice) -> Result<Option<SyncValue>, Error> {
        if choice.chosen.is_none() && choice.alias.is_none() {
            Ok(None)
        } else {
            Ok(Some(SyncValue::Text(serde_json::to_string(choice)?)))
        }
    }

    pub(crate) fn has_alias(&self, fields: &Fields) -> bool {
        self.extract(fields).alias.is_some()
    }

    pub(crate) fn conflict_value(&self, fields: &Fields) -> Result<Option<SyncValue>, Error> {
        Self::value(&self.extract(fields))
    }

    pub(crate) fn apply_resolution(
        &self,
        fields: &mut Fields,
        value: Option<&SyncValue>,
    ) -> Result<(), Error> {
        let choice = match value {
            Some(SyncValue::Text(value)) => serde_json::from_str(value)?,
            None => Choice::default(),
            Some(_) => return Err(Error::SyncReviewChanged),
        };
        self.put(fields, &choice, false);
        Ok(())
    }

    fn put(&self, fields: &mut Fields, choice: &Choice, keep_adjacent: bool) {
        if let Some(id) = &choice.chosen {
            fields.insert(TICKET_TYPE.into(), SyncValue::Text(id.clone()));
        } else {
            fields.remove(TICKET_TYPE);
        }
        fields.retain(|field, value| {
            !field.starts_with("tag_group_")
                || !matches!(value, SyncValue::Text(tag) if self.aliases.contains_key(tag))
        });
        if let Some(SyncValue::Set(ordinary)) = fields.get_mut("tags") {
            ordinary.retain(|name| !self.aliases.contains_key(name));
            if ordinary.is_empty() {
                fields.remove("tags");
            }
        }
        if let Some((field, tag)) = &choice.alias {
            if field == "tags" {
                if let SyncValue::Set(tags) = fields
                    .entry(field.clone())
                    .or_insert_with(|| SyncValue::Set(BTreeSet::new()))
                {
                    tags.insert(tag.clone());
                }
            } else if !keep_adjacent || !fields.contains_key(field) {
                fields.insert(field.clone(), SyncValue::Text(tag.clone()));
            }
        }
    }

    pub(crate) fn reconcile(
        &self,
        base: &Fields,
        local: &Fields,
        remote: &Fields,
        merged: &mut Merged,
    ) -> Result<(), Error> {
        if self.aliases.is_empty() {
            return Ok(());
        }
        let (base, local, remote) = (
            self.extract(base),
            self.extract(local),
            self.extract(remote),
        );
        if [&base, &local, &remote]
            .iter()
            .all(|choice| choice.alias.is_none())
        {
            return Ok(());
        }
        let generic = self.extract(&merged.fields);
        let both_have_type = matches!(self.meaning(&local), Meaning::Live(_))
            && matches!(self.meaning(&remote), Meaning::Live(_));
        let split_removals = both_have_type
            && generic.chosen.is_none()
            && generic.alias.is_none()
            && base.chosen.is_some()
            && base.alias.is_some();
        let winner = (!split_removals)
            .then(|| self.winner(&base, &local, &remote))
            .flatten();

        let alias_fields = [&base, &local, &remote]
            .into_iter()
            .filter_map(|choice| choice.alias.as_ref().map(|(field, _)| field.as_str()))
            .collect::<BTreeSet<_>>();
        let explicit_is_live = |choice: &Choice| {
            choice
                .chosen
                .as_deref()
                .is_some_and(|id| self.types.get(id) == Some(&false))
        };
        let is_ordinary = |value: Option<&SyncValue>| !matches!(value, Some(SyncValue::Text(name)) if self.aliases.contains_key(name));
        merged.conflicts.retain(|conflict| {
            if conflict.field == TICKET_TYPE {
                return false;
            }
            !alias_fields.contains(conflict.field.as_str())
                || (explicit_is_live(&local)
                    && explicit_is_live(&remote)
                    && is_ordinary(conflict.local.as_ref())
                    && is_ordinary(conflict.remote.as_ref()))
        });

        let mut selected = winner.unwrap_or(&local).clone();
        // The tag placed beside an explicit type is an independent group choice.
        // If it displaced an aliased tag, retain the explicit spelling from the side
        // that actually added the adjacent group tag.
        if let Some((field, _)) = &selected.alias
            && field != "tags"
            && matches!(merged.fields.get(field), Some(SyncValue::Text(name)) if !self.aliases.contains_key(name))
            && let Meaning::Live(id) = self.meaning(&selected)
            && [local.chosen.as_deref(), remote.chosen.as_deref()].contains(&Some(id))
        {
            selected.chosen = Some(id.to_owned());
            selected.alias = None;
        }
        let keep_adjacent = selected
            .chosen
            .as_ref()
            .is_some_and(|id| self.types.get(id) == Some(&false));
        self.put(&mut merged.fields, &selected, keep_adjacent);
        if winner.is_none() {
            merged.conflicts.push(Conflict {
                field: CLASSIFICATION.into(),
                base: Self::value(&base)?,
                local: Self::value(&local)?,
                remote: Self::value(&remote)?,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROUP: &str = "tag_group_fixture";

    fn vocabulary() -> Vocabulary {
        Vocabulary {
            aliases: BTreeMap::from([
                ("bug".into(), "B".into()),
                ("defect".into(), "B".into()),
                ("idea".into(), "I".into()),
            ]),
            types: BTreeMap::from([("B".into(), false), ("I".into(), false), ("X".into(), true)]),
        }
    }

    fn fields(chosen: Option<&str>, tag: Option<&str>) -> Fields {
        chosen
            .into_iter()
            .map(|chosen| (TICKET_TYPE.into(), SyncValue::Text(chosen.into())))
            .chain(
                tag.into_iter()
                    .map(|tag| (GROUP.into(), SyncValue::Text(tag.into()))),
            )
            .collect()
    }

    fn resolve(base: &Fields, ours: &Fields, theirs: &Fields) -> Merged {
        let mut result = crate::sync::merge::merge(base, ours, theirs);
        vocabulary()
            .reconcile(base, ours, theirs, &mut result)
            .unwrap();
        result
    }

    #[test]
    fn classification_examples_use_a_single_review_and_keep_independent_changes() {
        let legacy = fields(None, Some("bug"));
        let promoted = fields(Some("B"), Some("task"));
        let removed = Fields::new();
        assert_eq!(resolve(&legacy, &legacy, &promoted).fields, promoted);
        assert_eq!(resolve(&legacy, &removed, &legacy).fields, removed);

        let ours = fields(None, Some("idea"));
        let theirs = fields(Some("B"), None);
        assert_eq!(resolve(&legacy, &ours, &theirs).fields, ours);

        let a = fields(Some("B"), None);
        let b = fields(Some("I"), None);
        let base = fields(Some("X"), Some("bug"));
        let result = resolve(&base, &a, &b);
        assert!(result.conflicts.is_empty());
        assert_eq!(result.fields, b);

        let left = fields(None, Some("idea"));
        let right = fields(Some("B"), None);
        let competing = resolve(&Fields::new(), &left, &right);
        assert_eq!(competing.conflicts.len(), 1);
        let conflict = &competing.conflicts[0];
        assert_eq!(conflict.field, CLASSIFICATION);
        let mut settled = competing.fields;
        vocabulary()
            .apply_resolution(&mut settled, conflict.remote.as_ref())
            .unwrap();
        assert_eq!(settled, right);
    }

    #[test]
    fn twelve_classification_spellings_across_three_versions_keep_independent_title_edits() {
        let states = [
            fields(None, None),
            fields(None, Some("bug")),
            fields(None, Some("defect")),
            fields(None, Some("idea")),
            fields(None, Some("task")),
            fields(Some("B"), None),
            fields(Some("B"), Some("task")),
            fields(Some("B"), Some("idea")),
            fields(Some("I"), None),
            fields(Some("I"), Some("bug")),
            fields(Some("X"), None),
            fields(Some("X"), Some("bug")),
        ];
        for base in &states {
            for ours in &states {
                for theirs in &states {
                    let mut changed = ours.clone();
                    changed.insert("title".into(), SyncValue::Text("Edited here".into()));
                    let merged = resolve(base, &changed, theirs);
                    assert_eq!(merged.fields.get("title"), changed.get("title"));
                    assert!(
                        merged
                            .conflicts
                            .iter()
                            .filter(|c| c.field == CLASSIFICATION)
                            .count()
                            <= 1
                    );
                    if base == ours {
                        let visible = vocabulary();
                        let expected = visible.extract(theirs);
                        let actual = visible.extract(&merged.fields);
                        assert!(visible.equivalent(&expected, &actual));
                    }
                }
            }
        }
    }
}
