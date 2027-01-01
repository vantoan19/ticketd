//! The draft of edits by hand put on top of a newer version. Each edit goes along,
//! is there already, or both sides changed what it changes and the person decides.
//! Nothing is written: the answer is worked out from the draft as it was kept, so a
//! second newer version runs the same step again (ADR 0083).

use std::collections::{BTreeMap, BTreeSet};

use super::{
    ARTIFACT_DESIGN_MEMBER, CombineChoice, CombineSide, DesignEdit, DesignPosition, DesignThing,
    controls::find_property,
    draft::{apply_one, check, position_of, string, value},
    hand_words::{Pages, changed},
    list, parse,
    words::{address_of, find_words, words_at},
};
use crate::artifacts::ArtifactMember;
use crate::{Error, Workspace};

pub(super) type Decisions = BTreeMap<String, CombineSide>;

/// The draft on a newer version.
pub(super) struct Carried {
    pub steps: Vec<Vec<DesignEdit>>,
    pub choices: Vec<CombineChoice>,
    /// By choice: the words as they were before both changes, where words were changed.
    pub was: BTreeMap<String, String>,
    /// The choices that are about the words of a button.
    pub buttons: BTreeSet<String>,
}

enum Outcome {
    Keep(DesignEdit),
    /// The new version holds it, or the person chose theirs.
    Drop,
    Ask(CombineChoice),
}

/// One screen's page in the newer version.
struct Shown {
    file: String,
    digest: String,
    page: Vec<u8>,
}

/// The newer version while the edits go onto it, one after another.
struct Onto<'a> {
    workspace: &'a Workspace,
    members: Vec<ArtifactMember>,
    list: String,
    /// Of the version the draft was started on, for the names of what is gone.
    was: String,
    pages: Pages,
    /// By screen or state: the file the newer version shows it from.
    files: BTreeMap<String, String>,
    decisions: &'a Decisions,
    /// What `Carried` says about the questions.
    words_were: BTreeMap<String, String>,
    buttons: BTreeSet<String>,
}

fn entries(list: &str, key: &str) -> Vec<String> {
    value(list, key)
        .and_then(list::entries)
        .map_or_else(Vec::new, |all| all.into_iter().map(str::to_owned).collect())
}

fn entry(list: &str, keys: &[&str], id: &str) -> Option<String> {
    keys.iter()
        .flat_map(|key| entries(list, key))
        .find(|entry| string(entry, "id").as_deref() == Some(id))
}

fn keys(thing: DesignThing) -> &'static [&'static str] {
    match thing {
        DesignThing::Screen => &["screens", "states"],
        DesignThing::Section => &["sections"],
        DesignThing::Note => &["notes"],
    }
}

fn plain(words: &str) -> String {
    words.replace("\r\n", "\n").trim().to_owned()
}

/// A question about `target`; `ask` makes its ID of it and both sides.
fn question(
    subject: &str,
    target: &str,
    title: String,
    yours: &str,
    theirs: &str,
) -> CombineChoice {
    CombineChoice {
        id: target.to_owned(),
        screens: Vec::new(),
        title,
        subject: subject.to_owned(),
        yours: yours.to_owned(),
        theirs: theirs.to_owned(),
        can_yours: false,
        can_theirs: true,
        chosen: None,
    }
}

/// Where the person's own later edits take these words.
fn last_words(
    to: &str,
    later: &[&DesignEdit],
    mut same: impl FnMut(&DesignEdit, &str) -> Option<String>,
) -> String {
    later
        .iter()
        .fold(to.to_owned(), |end, edit| same(edit, &end).unwrap_or(end))
}

fn last_position(id: &str, to: DesignPosition, later: &[&DesignEdit]) -> DesignPosition {
    later.iter().fold(to, |end, edit| match edit {
        DesignEdit::Move { id: other, to, .. } if other == id => *to,
        _ => end,
    })
}

impl Onto<'_> {
    fn title_of(&self, id: &str) -> String {
        [&self.list, &self.was]
            .iter()
            .find_map(|list| {
                string(
                    &entry(list, &["screens", "states", "sections"], id)?,
                    "title",
                )
            })
            .unwrap_or_else(|| id.to_owned())
    }

    /// Asks, unless the person has decided: theirs drops the edit, yours makes `mine`.
    fn ask(&self, mut choice: CombineChoice, mine: Option<DesignEdit>) -> Outcome {
        choice.id = format!(
            "{}:{}:{}:{}",
            choice.subject, choice.id, choice.yours, choice.theirs
        );
        match (self.decisions.get(&choice.id), mine) {
            (Some(CombineSide::Theirs), _) => Outcome::Drop,
            (Some(CombineSide::Yours), Some(mine)) => Outcome::Keep(mine),
            (_, mine) => {
                choice.can_yours = mine.is_some();
                Outcome::Ask(choice)
            }
        }
    }

    fn page(&self, file: &str) -> Result<Option<(&ArtifactMember, Vec<u8>)>, Error> {
        let Some(member) = self.members.iter().find(|member| member.name == file) else {
            return Ok(None);
        };
        let bytes = match self.pages.get(file) {
            Some(bytes) => bytes.clone(),
            // Too large, or its File was removed: as good as gone.
            None => match self.workspace.page_bytes(member) {
                Ok(bytes) => bytes,
                Err(Error::Artifact(_)) => return Ok(None),
                Err(error) => return Err(error),
            },
        };
        Ok(Some((member, bytes)))
    }

    /// The file that shows `screen` now, which may be another than the edit was made in.
    fn shown(&self, screen: &str) -> Result<Option<Shown>, Error> {
        let Some(file) = self.files.get(screen) else {
            return Ok(None);
        };
        Ok(self.page(file)?.map(|(member, page)| Shown {
            file: file.clone(),
            digest: member.sha256.clone(),
            page,
        }))
    }

    fn text(&mut self, edit: &DesignEdit, later: &[&DesignEdit]) -> Result<Outcome, Error> {
        let DesignEdit::Text {
            screen,
            file,
            from,
            to,
            address,
            ..
        } = edit
        else {
            return Ok(Outcome::Drop);
        };
        let title = self.title_of(screen);
        let Some(Shown {
            file: now_in,
            digest,
            page,
        }) = self.shown(screen)?
        else {
            let mut choice = question("text", screen, title, to, "");
            choice.screens.push(screen.clone());
            return Ok(self.ask(choice, None));
        };
        let change = |from: &str, address: String| DesignEdit::Text {
            screen: screen.clone(),
            file: now_in.clone(),
            from: from.to_owned(),
            to: to.clone(),
            address,
            digest: digest.clone(),
        };
        if let Some(address) = address_of(&page, from) {
            return Ok(Outcome::Keep(change(from, address)));
        }
        let end = last_words(to, later, |edit, end| match edit {
            DesignEdit::Text {
                file: other,
                from,
                to,
                ..
            } if other == file && from == end => Some(to.clone()),
            _ => None,
        });
        if address_of(&page, &end).is_some() {
            return Ok(Outcome::Drop);
        }
        let now = words_at(&page, address);
        let mine = now
            .as_deref()
            .filter(|now| find_words(&page, now, Some(address)).is_ok())
            .map(|now| change(now, address.clone()));
        let target = format!("{screen}:{address}");
        let theirs = now.as_deref().unwrap_or_default();
        let mut choice = question("text", &target, title, to, theirs);
        choice.screens.push(screen.clone());
        let asked = self.ask(choice, mine);
        if let Outcome::Ask(choice) = &asked {
            self.words_were.insert(choice.id.clone(), from.clone());
            let element = address.rsplit(" > ").next().unwrap_or_default();
            if element.starts_with("button:") {
                self.buttons.insert(choice.id.clone());
            }
        }
        Ok(asked)
    }

    /// A value a control set. It goes along where the property still says what it said.
    fn value(&self, edit: &DesignEdit, later: &[&DesignEdit]) -> Result<Outcome, Error> {
        let DesignEdit::Value {
            screen,
            file,
            variable,
            from,
            to,
            ..
        } = edit
        else {
            return Ok(Outcome::Drop);
        };
        let control = entries(&self.list, "controls")
            .into_iter()
            .chain(entries(&self.was, "controls"))
            .find(|control| {
                string(control, "screen").as_deref() == Some(screen)
                    && string(control, "variable").as_deref() == Some(variable)
            })
            .and_then(|control| string(&control, "title"));
        let screen_title = self.title_of(screen);
        let title = match control {
            Some(control) => format!("{screen_title} · {control}"),
            None => screen_title,
        };
        let now = self.shown(screen)?.and_then(|shown| {
            let at = find_property(&shown.page, variable)?;
            let now = std::str::from_utf8(&shown.page[at]).ok()?.to_owned();
            Some((shown.file, shown.digest, now))
        });
        let mut asked = question(
            "value",
            &format!("{screen}:{variable}"),
            title,
            to,
            now.as_ref().map_or("", |(_, _, now)| now),
        );
        asked.screens.push(screen.clone());
        let Some((now_in, digest, now)) = now else {
            return Ok(self.ask(asked, None));
        };
        let end = last_words(to, later, |edit, end| match edit {
            DesignEdit::Value {
                file: other,
                variable: of,
                from,
                to,
                ..
            } if other == file && of == variable && from == end => Some(to.clone()),
            _ => None,
        });
        if now == end {
            return Ok(Outcome::Drop);
        }
        let mine = DesignEdit::Value {
            screen: screen.clone(),
            file: now_in,
            variable: variable.clone(),
            from: now.clone(),
            to: to.clone(),
            digest,
        };
        Ok(if now == *from {
            Outcome::Keep(mine)
        } else {
            self.ask(asked, Some(mine))
        })
    }

    /// A section title or a note: its words are changed or it is removed (`to: None`).
    fn words(
        &mut self,
        thing: DesignThing,
        id: &str,
        from: &str,
        to: Option<&str>,
        later: &[&DesignEdit],
    ) -> Outcome {
        let (subject, field) = match thing {
            DesignThing::Note => ("note", "text"),
            _ => ("title", "title"),
        };
        let made = |from: &str| match (thing, to) {
            (DesignThing::Note, Some(to)) => DesignEdit::NoteText {
                id: id.into(),
                from: from.into(),
                to: to.into(),
            },
            (DesignThing::Note, None) => DesignEdit::RemoveNote {
                id: id.into(),
                from: from.into(),
            },
            (_, Some(to)) => DesignEdit::SectionTitle {
                id: id.into(),
                from: from.into(),
                to: to.into(),
            },
            (_, None) => DesignEdit::RemoveSection {
                id: id.into(),
                from: from.into(),
            },
        };
        let title = self.title_of(id);
        let Some(now) = entry(&self.list, keys(thing), id) else {
            return match to {
                None => Outcome::Drop,
                Some(to) => self.ask(question(subject, id, title, to, ""), None),
            };
        };
        let now = plain(&string(&now, field).unwrap_or_default());
        if let Some(to) = to {
            let end = last_words(to, later, |edit, _| match edit {
                DesignEdit::SectionTitle { id: other, to, .. }
                | DesignEdit::NoteText { id: other, to, .. }
                    if other == id =>
                {
                    Some(to.clone())
                }
                _ => None,
            });
            if now == plain(&end) {
                return Outcome::Drop;
            }
        }
        if now == plain(from) {
            return Outcome::Keep(made(&now));
        }
        let choice = question(subject, id, title, to.unwrap_or_default(), &now);
        let asked = self.ask(choice, Some(made(&now)));
        if let Outcome::Ask(choice) = &asked {
            self.words_were.insert(choice.id.clone(), from.to_owned());
        }
        asked
    }

    /// `person` is false for the places written down along with what the person did:
    /// they only fill in where the newer version says nothing.
    fn edit(
        &mut self,
        edit: &DesignEdit,
        person: bool,
        later: &[&DesignEdit],
    ) -> Result<Outcome, Error> {
        Ok(match edit {
            DesignEdit::Move { thing, id, to, .. } => match entry(&self.list, keys(*thing), id) {
                Some(now) => {
                    let at = position_of(&now);
                    if (!person && at.is_some()) || at == Some(last_position(id, *to, later)) {
                        Outcome::Drop
                    } else {
                        Outcome::Keep(DesignEdit::Move {
                            thing: *thing,
                            id: id.clone(),
                            from: at,
                            to: *to,
                        })
                    }
                }
                None if person => {
                    let mut choice = question("screen", id, self.title_of(id), "Moved", "");
                    if matches!(thing, DesignThing::Screen) {
                        choice.screens.push(id.clone());
                    }
                    self.ask(choice, None)
                }
                None => Outcome::Drop,
            },
            DesignEdit::SectionTitle { id, from, to } => {
                self.words(DesignThing::Section, id, from, Some(to), later)
            }
            DesignEdit::NoteText { id, from, to } => {
                self.words(DesignThing::Note, id, from, Some(to), later)
            }
            DesignEdit::RemoveSection { id, from } => {
                self.words(DesignThing::Section, id, from, None, later)
            }
            DesignEdit::RemoveNote { id, from } => {
                self.words(DesignThing::Note, id, from, None, later)
            }
            DesignEdit::AddSection { id, .. } | DesignEdit::AddNote { id, .. } => {
                let (keys, field, words) = match edit {
                    DesignEdit::AddSection { title, .. } => (["sections"], "title", title),
                    DesignEdit::AddNote { text, .. } => (["notes"], "text", text),
                    _ => return Ok(Outcome::Drop),
                };
                let end = last_words(words, later, |edit, _| match edit {
                    DesignEdit::SectionTitle { id: other, to, .. }
                    | DesignEdit::NoteText { id: other, to, .. }
                        if other == id =>
                    {
                        Some(to.clone())
                    }
                    _ => None,
                });
                let there = entry(&self.list, &keys, id).is_some_and(|now| {
                    plain(&string(&now, field).unwrap_or_default()) == plain(&end)
                });
                if there {
                    Outcome::Drop
                } else {
                    Outcome::Keep(edit.clone())
                }
            }
            DesignEdit::Text { .. } => self.text(edit, later)?,
            DesignEdit::Value { .. } => self.value(edit, later)?,
        })
    }

    /// Makes a kept edit, so that the next one finds what it left. Nothing changes
    /// when it cannot be made.
    fn make(&mut self, edit: &DesignEdit) -> Result<(), Error> {
        let list = apply_one(&self.list, edit)?;
        check(&self.list, &list)?;
        if let DesignEdit::Text { file, .. } | DesignEdit::Value { file, .. } = edit
            && let Some((_, page)) = self.page(file)?
        {
            let page = changed(&page, edit)?;
            self.pages.insert(file.clone(), page);
        }
        self.list = list;
        Ok(())
    }

    /// An edit the newer version leaves no room for: only theirs can be taken.
    fn no_room(&self, edit: &DesignEdit) -> Outcome {
        let thing = |keys: &[&str], id: &str, field: &str| {
            entry(&self.list, keys, id)
                .and_then(|now| string(&now, field))
                .unwrap_or_default()
        };
        let section = |id: &str| thing(&["sections"], id, "title");
        let note = |id: &str| thing(&["notes"], id, "text");
        let (subject, id, yours, theirs) = match edit {
            DesignEdit::Move { id, .. } => ("screen", id.clone(), "Moved", String::new()),
            DesignEdit::SectionTitle { id, to, .. }
            | DesignEdit::AddSection { id, title: to, .. } => {
                ("title", id.clone(), to.as_str(), section(id))
            }
            DesignEdit::RemoveSection { id, .. } => ("title", id.clone(), "", section(id)),
            DesignEdit::NoteText { id, to, .. } | DesignEdit::AddNote { id, text: to, .. } => {
                ("note", id.clone(), to.as_str(), note(id))
            }
            DesignEdit::RemoveNote { id, .. } => ("note", id.clone(), "", note(id)),
            DesignEdit::Text {
                screen,
                address,
                to,
                ..
            } => (
                "text",
                format!("{screen}:{address}"),
                to.as_str(),
                String::new(),
            ),
            DesignEdit::Value {
                screen,
                variable,
                to,
                ..
            } => (
                "value",
                format!("{screen}:{variable}"),
                to.as_str(),
                String::new(),
            ),
        };
        let shown = id.split(':').next().unwrap_or_default();
        let choice = question(subject, &id, self.title_of(shown), yours, &theirs);
        self.ask(choice, None)
    }
}

impl Workspace {
    pub(super) fn carry_design_hand(
        &self,
        artifact_id: &str,
        from_version: &str,
        onto_version: &str,
        steps: &[Vec<DesignEdit>],
        decisions: &Decisions,
    ) -> Result<Carried, Error> {
        let members = self
            .artifact(artifact_id, Some(onto_version))?
            .version
            .members;
        let listed = |version: &str| -> Result<String, Error> {
            // A version without a list has nothing the edits could go onto.
            match self.design_list_text(artifact_id, version) {
                Ok((text, _)) => Ok(text),
                Err(Error::Artifact(_)) => Ok("{}".into()),
                Err(error) => Err(error),
            }
        };
        let list = listed(onto_version)?;
        let files = parse(list.as_bytes(), None, &Default::default()).map_or_else(
            |_| BTreeMap::new(),
            |design| {
                let screens = design.screens.into_iter().map(|s| (s.id, s.destination));
                let states = design.states.into_iter().map(|s| (s.id, s.destination));
                screens
                    .chain(states)
                    .map(|(id, to)| (id, to.file))
                    .collect()
            },
        );
        let mut onto = Onto {
            workspace: self,
            list,
            files,
            // Only for the names of what is gone, so the draft reads without it.
            was: listed(from_version).unwrap_or_else(|_| "{}".into()),
            members,
            pages: Pages::new(),
            decisions,
            words_were: BTreeMap::new(),
            buttons: BTreeSet::new(),
        };
        debug_assert!(
            onto.members
                .iter()
                .any(|m| m.name == ARTIFACT_DESIGN_MEMBER)
                || onto.list == "{}"
        );
        let all: Vec<&DesignEdit> = steps.iter().flatten().collect();
        let mut at = 0;
        let mut carried = Carried {
            steps: Vec::new(),
            choices: Vec::new(),
            was: BTreeMap::new(),
            buttons: BTreeSet::new(),
        };
        for step in steps {
            let mut kept = Vec::new();
            // The last edit of a step is what the person did.
            let mut lost = false;
            for (index, edit) in step.iter().enumerate() {
                let person = index + 1 == step.len();
                at += 1;
                let mut outcome = onto.edit(edit, person, &all[at..])?;
                if let Outcome::Keep(edit) = &outcome {
                    match onto.make(edit) {
                        Ok(()) => {}
                        // What was only written down along with a move is let go.
                        Err(Error::Artifact(_)) if !person => outcome = Outcome::Drop,
                        Err(Error::Artifact(_)) => outcome = onto.no_room(edit),
                        Err(error) => return Err(error),
                    }
                }
                match outcome {
                    Outcome::Keep(edit) => kept.push(edit),
                    Outcome::Drop => lost |= person,
                    Outcome::Ask(choice) => {
                        lost |= person;
                        carried.choices.push(choice);
                    }
                }
            }
            // Without it, the places written down along with it mean nothing.
            if !lost && !kept.is_empty() {
                carried.steps.push(kept);
            }
        }
        carried.was = onto.words_were;
        carried.buttons = onto.buttons;
        Ok(carried)
    }
}
