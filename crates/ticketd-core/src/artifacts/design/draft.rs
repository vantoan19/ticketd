//! Edits of a Design made by hand. They are a draft on this computer, one for an
//! Artifact, on the version it started from, until "Save version" makes an ordinary
//! version of them (ADR 0083). A draft is a list of small edits, not a changed copy of
//! the list of screens: each names its kind, what it changes and what it expects to
//! find there. Saving changes the text of the list and nothing else.

use std::{fs, io::Read as _};

use rusqlite::{Connection, OptionalExtension as _, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{ARTIFACT_DESIGN_MEMBER, DesignPosition, MANIFEST_BYTES, list, parse};
use crate::artifacts::{ArtifactRevision, ArtifactSaveStatus, ArtifactSource, NewArtifactMember};
use crate::format::{ChangeToken::Unchanged, Storage, Table, named::Migration};
use crate::{Error, Workspace, write_scope};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "artifacts.design_hand_drafts",
        requires: &["artifacts.versions"],
        apply: |tx| {
            Ok(tx.execute_batch(
                "CREATE TABLE design_hand_drafts (
                     artifact_id TEXT PRIMARY KEY,
                     -- The version the edits are made on.
                     version_id TEXT NOT NULL,
                     -- Every step, those that were undone too.
                     steps TEXT NOT NULL,
                     -- How many of them are in effect.
                     done INTEGER NOT NULL
                 );",
            )?)
        },
        tables: &[Table::omitted(
            "design_hand_drafts",
            "device-local edits of a Design that are not saved as a version",
            Unchanged,
        )],
    }],
};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesignThing {
    /// A screen or a state.
    Screen,
    Section,
    Note,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// One small edit. `from` is what it expects to find.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DesignEdit {
    Move {
        thing: DesignThing,
        id: String,
        from: Option<DesignPosition>,
        to: DesignPosition,
    },
    SectionTitle {
        id: String,
        from: String,
        to: String,
    },
    NoteText {
        id: String,
        from: String,
        to: String,
    },
    AddSection {
        id: String,
        title: String,
        /// Empty in a Design without pages.
        page: String,
        position: DesignPosition,
    },
    AddNote {
        id: String,
        text: String,
        page: String,
        position: DesignPosition,
    },
    /// A title that lists no screens.
    RemoveSection {
        id: String,
        from: String,
    },
    RemoveNote {
        id: String,
        from: String,
    },
    /// A few words of a screen's own page. The list of screens stays as it is.
    Text {
        screen: String,
        file: String,
        from: String,
        to: String,
        /// Where the live page showed them.
        address: String,
        /// Of the file in the version the edit is made on.
        digest: String,
    },
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The draft of one Design.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignHand {
    pub artifact_id: String,
    /// The version it started from.
    pub version_id: String,
    pub version_number: Option<u32>,
    /// That version is still the current one, so it can be edited and saved.
    pub current: bool,
    /// The steps in effect, oldest first.
    pub steps: Vec<Vec<DesignEdit>>,
    /// Something was undone and can be done again.
    pub redo: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum DesignHandSave {
    Saved {
        version_id: String,
        number: u32,
    },
    /// Somebody saved a newer version first. The draft stays and nothing was written.
    Newer,
}

struct Row {
    version_id: String,
    steps: Vec<Vec<DesignEdit>>,
    done: usize,
}

fn row(conn: &Connection, artifact_id: &str) -> Result<Option<Row>, Error> {
    let found: Option<(String, String, usize)> = conn
        .prepare_cached(
            "SELECT version_id, steps, done FROM design_hand_drafts WHERE artifact_id = ?1",
        )?
        .query_row([artifact_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .optional()?;
    found
        .map(|(version_id, steps, done)| {
            let steps: Vec<Vec<DesignEdit>> = serde_json::from_str(&steps)?;
            Ok(Row {
                version_id,
                done: done.min(steps.len()),
                steps,
            })
        })
        .transpose()
}

fn write(conn: &Connection, artifact_id: &str, row: &Row) -> Result<(), Error> {
    conn.execute(
        "INSERT OR REPLACE INTO design_hand_drafts(artifact_id, version_id, steps, done)
         VALUES (?1, ?2, ?3, ?4)",
        params![
            artifact_id,
            row.version_id,
            serde_json::to_string(&row.steps)?,
            row.done
        ],
    )?;
    Ok(())
}

fn forget(conn: &Connection, artifact_id: &str) -> Result<(), Error> {
    conn.execute(
        "DELETE FROM design_hand_drafts WHERE artifact_id = ?1",
        [artifact_id],
    )?;
    Ok(())
}

/// The version a draft with edits in effect is on.
pub(crate) fn drafted_version(
    conn: &Connection,
    artifact_id: &str,
) -> Result<Option<String>, Error> {
    Ok(row(conn, artifact_id)?
        .filter(|row| row.done > 0)
        .map(|row| row.version_id))
}

fn current_version(conn: &Connection, artifact_id: &str) -> Result<String, Error> {
    Ok(conn.query_row(
        "SELECT current_version_id FROM artifacts WHERE id = ?1",
        [artifact_id],
        |row| row.get(0),
    )?)
}

impl Workspace {
    /// The edits by hand that are not saved yet.
    pub fn design_hand(&self, artifact_id: &str) -> Result<Option<DesignHand>, Error> {
        let conn = &self.connection;
        let Some(mut row) = row(conn, artifact_id)? else {
            return Ok(None);
        };
        let version_number = conn
            .prepare_cached(
                "SELECT number FROM artifact_versions WHERE artifact_id = ?1 AND id = ?2",
            )?
            .query_row([artifact_id, &row.version_id], |row| row.get(0))
            .optional()?;
        let redo = row.done < row.steps.len();
        row.steps.truncate(row.done);
        Ok(Some(DesignHand {
            artifact_id: artifact_id.to_owned(),
            current: current_version(conn, artifact_id)? == row.version_id,
            version_id: row.version_id,
            version_number,
            steps: row.steps,
            redo,
        }))
    }

    /// Adds one step to the draft of the current version. What was undone is forgotten.
    pub fn keep_design_hand(
        &mut self,
        artifact_id: &str,
        version_id: &str,
        edits: Vec<DesignEdit>,
    ) -> Result<DesignHand, Error> {
        let (text, _) = self.design_list_text(artifact_id, version_id)?;
        if edits
            .iter()
            .any(|edit| matches!(edit, DesignEdit::Text { .. }))
        {
            let mut steps = self
                .design_hand(artifact_id)?
                .filter(|hand| hand.version_id == version_id)
                .map_or_else(Vec::new, |hand| hand.steps);
            steps.push(edits.clone());
            let members = self
                .artifact(artifact_id, Some(version_id))?
                .version
                .members;
            self.worded_pages(&members, &steps)?;
        }
        write_scope::run(&self.connection, |tx| {
            if current_version(tx, artifact_id)? != version_id {
                return Err(refused(
                    "a newer version was saved, so this one cannot be edited",
                ));
            }
            let mut draft = match row(tx, artifact_id)? {
                Some(row) if row.version_id == version_id => row,
                Some(row) if row.done > 0 => {
                    return Err(refused(
                        "your changes by hand are on an earlier version: save or discard them first",
                    ));
                }
                _ => Row {
                    version_id: version_id.to_owned(),
                    steps: Vec::new(),
                    done: 0,
                },
            };
            draft.steps.truncate(draft.done);
            let before = applied(&text, &draft.steps)?;
            let after = apply(&before, &edits)?;
            check(&before, &after)?;
            draft.steps.push(edits.clone());
            draft.done = draft.steps.len();
            write(tx, artifact_id, &draft)
        })?;
        self.design_hand(artifact_id)?
            .ok_or_else(|| refused("the change was not kept"))
    }

    /// Undo with `back`, or redo.
    pub fn step_design_hand(
        &mut self,
        artifact_id: &str,
        back: bool,
    ) -> Result<Option<DesignHand>, Error> {
        write_scope::run(&self.connection, |tx| {
            let Some(mut draft) = row(tx, artifact_id)? else {
                return Ok(());
            };
            if current_version(tx, artifact_id)? != draft.version_id {
                return Ok(());
            }
            draft.done = if back {
                draft.done.saturating_sub(1)
            } else {
                (draft.done + 1).min(draft.steps.len())
            };
            write(tx, artifact_id, &draft)
        })?;
        self.design_hand(artifact_id)
    }

    /// Throws the draft away.
    pub fn discard_design_hand(&mut self, artifact_id: &str) -> Result<(), Error> {
        write_scope::run(&self.connection, |tx| forget(tx, artifact_id))
    }

    /// Saves the draft as an ordinary version by the person: the list of screens is
    /// changed, and every other member stays as it is.
    pub fn save_design_hand(
        &mut self,
        request_id: &str,
        artifact_id: &str,
        note: &str,
    ) -> Result<DesignHandSave, Error> {
        let Some(draft) = row(&self.connection, artifact_id)?.filter(|row| row.done > 0) else {
            return Err(refused("there is nothing to save"));
        };
        if current_version(&self.connection, artifact_id)? != draft.version_id {
            return Ok(DesignHandSave::Newer);
        }
        let (text, members) = self.design_list_text(artifact_id, &draft.version_id)?;
        let steps = &draft.steps[..draft.done];
        let text = applied(&text, steps)?;
        let version = self.artifact(artifact_id, Some(&draft.version_id))?.version;
        let mut pages = self.worded_pages(&version.members, steps)?;
        pages.insert(ARTIFACT_DESIGN_MEMBER.into(), text.into_bytes());
        let folder = tempfile::tempdir()?;
        let members = members
            .into_iter()
            .enumerate()
            .map(|(at, (name, role))| {
                let source = match pages.get(&name) {
                    Some(bytes) => {
                        let path = folder.path().join(at.to_string());
                        fs::write(&path, bytes)?;
                        ArtifactSource::Path(path)
                    }
                    None => ArtifactSource::Member(name.clone()),
                };
                Ok(NewArtifactMember {
                    source,
                    name: Some(name),
                    role,
                })
            })
            .collect::<Result<_, Error>>()?;
        let save = self.revise_artifact_if_current(
            request_id,
            artifact_id,
            ArtifactRevision {
                expected_version_id: draft.version_id,
                members,
                primary: None,
                agent: None,
                note: Some(note.to_owned()),
            },
        )?;
        if save.status == ArtifactSaveStatus::Conflict {
            return Ok(DesignHandSave::Newer);
        }
        write_scope::run(&self.connection, |tx| forget(tx, artifact_id))?;
        Ok(DesignHandSave::Saved {
            version_id: save.artifact.version.id,
            number: save.artifact.version.number,
        })
    }

    /// The text of a version's list of screens, and the names and roles of its members.
    fn design_list_text(
        &self,
        artifact_id: &str,
        version_id: &str,
    ) -> Result<(String, Vec<(String, String)>), Error> {
        let version = self.artifact(artifact_id, Some(version_id))?.version;
        let member = version
            .members
            .iter()
            .find(|member| member.name == ARTIFACT_DESIGN_MEMBER)
            .filter(|member| member.size_bytes <= MANIFEST_BYTES)
            .ok_or_else(|| refused("this version has no list of screens to change"))?;
        let mut text = String::new();
        self.open_member(member)?
            .take(MANIFEST_BYTES)
            .read_to_string(&mut text)?;
        let members = version
            .members
            .into_iter()
            .map(|member| (member.name, member.role))
            .collect();
        Ok((text, members))
    }
}

fn refused(why: &str) -> Error {
    Error::Artifact(why.to_owned())
}

/// The list after an edit must be read as well as before it.
fn check(before: &str, after: &str) -> Result<(), Error> {
    if after.len() as u64 > MANIFEST_BYTES {
        return Err(refused("the list of screens would be larger than 256 KiB"));
    }
    let read = |text: &str| parse(text.as_bytes(), None, &Default::default());
    let was = read(before)?.omitted;
    match read(after)?
        .omitted
        .into_iter()
        .find(|omitted| !was.iter().any(|old| old.problem == omitted.problem))
    {
        Some(new) => Err(refused(&new.problem)),
        None => Ok(()),
    }
}

fn applied(text: &str, steps: &[Vec<DesignEdit>]) -> Result<String, Error> {
    steps
        .iter()
        .try_fold(text.to_owned(), |text, edits| apply(&text, edits))
}

fn apply(text: &str, edits: &[DesignEdit]) -> Result<String, Error> {
    edits
        .iter()
        .try_fold(text.to_owned(), |text, edit| apply_one(&text, edit))
}

/// The value of a member of an object, as it is written.
fn value<'a>(object: &'a str, key: &str) -> Option<&'a str> {
    list::members(object)?
        .into_iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value)
}

fn string(object: &str, key: &str) -> Option<String> {
    serde_json::from_str(value(object, key)?).ok()
}

fn position_of(entry: &str) -> Option<DesignPosition> {
    let position: Value = serde_json::from_str(value(entry, "position")?).ok()?;
    let along = |key: &str| position.get(key)?.as_f64().map(|at| at as i32);
    Some(DesignPosition {
        x: along("x")?,
        y: along("y")?,
    })
}

fn written(position: DesignPosition) -> String {
    format!("{{ \"x\": {}, \"y\": {} }}", position.x, position.y)
}

fn quoted(text: &str) -> String {
    Value::from(text).to_string()
}

fn gone() -> Error {
    refused("what this edit changes is no longer in the list of screens")
}

/// The list with the entry of `id` in `key` replaced, or removed with `None`.
fn with_entry(
    text: &str,
    key: &str,
    id: &str,
    change: impl FnOnce(&str) -> Result<Option<String>, Error>,
) -> Result<String, Error> {
    let array = value(text, key).ok_or_else(gone)?;
    let mut entries = list::entries(array).ok_or_else(gone)?;
    let at = entries
        .iter()
        .position(|entry| string(entry, "id").as_deref() == Some(id))
        .ok_or_else(gone)?;
    let changed = change(entries[at])?;
    match &changed {
        Some(changed) => entries[at] = changed,
        None => {
            entries.remove(at);
        }
    }
    let array = list::with_entries(array, &entries);
    Ok(list::with_field(text, key, Some(&array)))
}

/// The list with one more entry at the end of `key`.
fn with_new(text: &str, key: &str, id: &str, entry: &str) -> Result<String, Error> {
    let array = value(text, key).unwrap_or("[]");
    let mut entries = list::entries(array).ok_or_else(gone)?;
    if entries
        .iter()
        .any(|entry| string(entry, "id").as_deref() == Some(id))
    {
        return Err(refused("the list of screens has this ID already"));
    }
    entries.push(entry);
    let array = list::with_entries(array, &entries);
    Ok(list::with_field(text, key, Some(&array)))
}

/// The notes of a section that is removed stay where they stand, in no section.
fn unsectioned(text: &str, section: &str) -> Result<String, Error> {
    let Some(array) = value(text, "notes") else {
        return Ok(text.to_owned());
    };
    let entries = list::entries(array).ok_or_else(gone)?;
    let notes: Vec<String> = entries
        .into_iter()
        .map(|note| match string(note, "section") {
            Some(of) if of == section => list::with_field(note, "section", None),
            _ => note.to_owned(),
        })
        .collect();
    let notes: Vec<&str> = notes.iter().map(String::as_str).collect();
    let array = list::with_entries(array, &notes);
    Ok(list::with_field(text, "notes", Some(&array)))
}

/// `key` of the entry of `id` replaced, where it says `from`.
fn with_words(
    text: &str,
    list_key: &str,
    id: &str,
    key: &str,
    from: &str,
    to: &str,
) -> Result<String, Error> {
    with_entry(text, list_key, id, |entry| {
        expect_words(entry, key, from)?;
        Ok(Some(list::with_field(entry, key, Some(&quoted(to)))))
    })
}

/// The window reads a title without the space around it.
fn expect_words(entry: &str, key: &str, from: &str) -> Result<(), Error> {
    let found = string(entry, key).map(|words| words.replace("\r\n", "\n"));
    if found.as_deref().map(str::trim) == Some(from.trim()) {
        Ok(())
    } else {
        Err(refused("these words were changed in the meantime"))
    }
}

fn entry(members: &[(&str, Option<String>)]) -> String {
    let members: Vec<String> = members
        .iter()
        .filter_map(|(key, value)| Some(format!("\"{key}\": {}", value.as_ref()?)))
        .collect();
    format!("{{ {} }}", members.join(", "))
}

fn apply_one(text: &str, edit: &DesignEdit) -> Result<String, Error> {
    let on_page = |page: &str| (!page.is_empty()).then(|| quoted(page));
    match edit {
        DesignEdit::Move {
            thing,
            id,
            from,
            to,
        } => {
            let keys: &[&str] = match thing {
                DesignThing::Screen => &["screens", "states"],
                DesignThing::Section => &["sections"],
                DesignThing::Note => &["notes"],
            };
            let key = keys
                .iter()
                .find(|key| {
                    value(text, key)
                        .and_then(list::entries)
                        .is_some_and(|entries| {
                            entries
                                .iter()
                                .any(|entry| string(entry, "id").as_deref() == Some(id))
                        })
                })
                .ok_or_else(gone)?;
            with_entry(text, key, id, |entry| {
                if position_of(entry) != *from {
                    return Err(refused("this was moved in the meantime"));
                }
                Ok(Some(list::with_field(
                    entry,
                    "position",
                    Some(&written(*to)),
                )))
            })
        }
        DesignEdit::SectionTitle { id, from, to } => {
            with_words(text, "sections", id, "title", from, to)
        }
        DesignEdit::NoteText { id, from, to } => with_words(text, "notes", id, "text", from, to),
        DesignEdit::AddSection {
            id,
            title,
            page,
            position,
        } => with_new(
            text,
            "sections",
            id,
            &entry(&[
                ("id", Some(quoted(id))),
                ("title", Some(quoted(title))),
                ("page", on_page(page)),
                ("position", Some(written(*position))),
            ]),
        ),
        DesignEdit::AddNote {
            id,
            text: words,
            page,
            position,
        } => with_new(
            text,
            "notes",
            id,
            &entry(&[
                ("id", Some(quoted(id))),
                ("text", Some(quoted(words))),
                ("page", on_page(page)),
                ("position", Some(written(*position))),
            ]),
        ),
        DesignEdit::RemoveSection { id, from } => {
            let without = with_entry(text, "sections", id, |entry| {
                expect_words(entry, "title", from)?;
                let listed = value(entry, "screens").and_then(list::entries);
                if listed.is_some_and(|screens| !screens.is_empty()) {
                    return Err(refused("this section holds screens, so it keeps a title"));
                }
                Ok(None)
            })?;
            unsectioned(&without, id)
        }
        DesignEdit::Text { .. } => Ok(text.to_owned()),
        DesignEdit::RemoveNote { id, from } => with_entry(text, "notes", id, |entry| {
            expect_words(entry, "text", from)?;
            Ok(None)
        }),
    }
}
