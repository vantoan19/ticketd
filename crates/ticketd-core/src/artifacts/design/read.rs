//! Reading `ticketd-design.json` one entry at a time, so that one bad entry leaves out
//! only itself. What follows from a missing entry is not named a second time.

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value, value::RawValue};

use super::{
    ArtifactDesign, DesignControl, DesignDestination, DesignFlow, DesignList, DesignNote,
    DesignOmission, DesignPage, DesignPosition, DesignScreen, DesignSection, DesignState,
    controls::{self, MAX_CONTROLS, MAX_PER_SCREEN},
    problem,
};
use crate::Error;

const MAX_SCREENS: usize = 200;
const MAX_STATES: usize = 200;
const MAX_FLOWS: usize = 50;
const MAX_STEPS: usize = 100;
const MAX_PAGES: usize = 50;
const MAX_SECTIONS: usize = 100;
const MAX_NOTES: usize = 200;
const NOTE_LIMIT: usize = 2_000;
const ID_LIMIT: usize = 64;
pub(super) const TITLE_LIMIT: usize = 120;
const LOCATION_LIMIT: usize = 512;
const SIZES: std::ops::RangeInclusive<u32> = 100..=4000;
const NOTE_WIDTHS: std::ops::RangeInclusive<u32> = 160..=800;
const FARTHEST: f64 = 100_000.0;

/// What is wrong with an entry and what to do about it.
type Fault = (String, String);

fn fault(problem: impl Into<String>, fix: impl Into<String>) -> Fault {
    (problem.into(), fix.into())
}

/// One entry of a list, and how to name it when something is wrong with it.
struct Entry {
    list: DesignList,
    place: u32,
    line: u32,
    fields: Map<String, Value>,
}

impl Entry {
    fn text(&self, key: &str) -> Option<&str> {
        self.fields.get(key).and_then(Value::as_str)
    }

    /// Its ID when it has a usable one, or else its place, such as "Screen 7".
    fn label(&self) -> String {
        match self.text("id") {
            Some(id) if is_id(id) => id.to_owned(),
            _ => place_label(self.list, self.place),
        }
    }

    fn name(&self) -> String {
        match self.text("title").map(str::trim) {
            Some(title) if is_title(title) => title.to_owned(),
            _ if self.list == DesignList::Notes => match self.text("id") {
                Some(id) if is_id(id) => format!("Note {id}"),
                _ => place_label(self.list, self.place),
            },
            _ => self.label(),
        }
    }

    fn omission(&self, (problem, fix): Fault, left_out: bool) -> DesignOmission {
        DesignOmission {
            list: self.list,
            entry: self.label(),
            place: self.place,
            name: self.name(),
            line: self.line,
            problem: format!("{} {problem}", self.name()),
            fix,
            left_out,
        }
    }
}

fn place_label(list: DesignList, place: u32) -> String {
    let one = match list {
        DesignList::Screens => "Screen",
        DesignList::States => "State",
        DesignList::Flows => "Flow",
        DesignList::Pages => "Page",
        DesignList::Sections => "Section",
        DesignList::Notes => "Note",
        DesignList::Controls => "Control",
    };
    format!("{one} {place}")
}

fn is_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= ID_LIMIT
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn is_title(title: &str) -> bool {
    !title.is_empty()
        && title.chars().count() <= TITLE_LIMIT
        && !title.chars().any(char::is_control)
}

/// The lists of the file, and what was found wrong with them so far.
struct Reader<'a> {
    text: &'a str,
    lists: HashMap<String, &'a RawValue>,
    omitted: Vec<DesignOmission>,
}

/// The entries of one list, and every ID it names, usable or not.
struct List {
    entries: Vec<Entry>,
    declared: HashSet<String>,
}

impl Reader<'_> {
    fn line(&self, raw: &RawValue) -> u32 {
        // A raw value borrowed from the text starts where it stands in it.
        let at = (raw.get().as_ptr() as usize).saturating_sub(self.text.as_ptr() as usize);
        let before = self.text.as_bytes().get(..at).unwrap_or_default();
        1 + before.iter().filter(|&&byte| byte == b'\n').count() as u32
    }

    /// A fault of a whole list, or of what no single entry holds.
    fn list_fault(&mut self, list: DesignList, key: &str, place: u32, line: u32, fault: Fault) {
        let entry = if place == 0 {
            key.to_owned()
        } else {
            place_label(list, place)
        };
        self.omitted.push(DesignOmission {
            list,
            name: entry.clone(),
            entry,
            place,
            line,
            problem: fault.0,
            fix: fault.1,
            left_out: true,
        });
    }

    fn list(&mut self, list: DesignList, key: &str, limit: usize) -> List {
        let mut found = List {
            entries: Vec::new(),
            declared: HashSet::new(),
        };
        let Some(raw) = self.lists.get(key).copied() else {
            return found;
        };
        let Ok(items) = serde_json::from_str::<Vec<&RawValue>>(raw.get()) else {
            let line = self.line(raw);
            self.list_fault(
                list,
                key,
                0,
                line,
                fault(
                    format!("\"{key}\" is not a list."),
                    format!("Write \"{key}\" as [ … ]."),
                ),
            );
            return found;
        };
        for (at, item) in items.into_iter().enumerate() {
            let place = at as u32 + 1;
            let fields = serde_json::from_str::<Map<String, Value>>(item.get());
            if let Ok(fields) = &fields
                && let Some(id) = fields.get("id").and_then(Value::as_str)
            {
                found.declared.insert(id.to_owned());
            }
            if at == limit {
                let line = self.line(item);
                self.list_fault(
                    list,
                    key,
                    place,
                    line,
                    fault(
                        format!("The list has more than {limit} {key}; the rest are left out."),
                        format!("Keep \"{key}\" to {limit} or fewer."),
                    ),
                );
            }
            if at >= limit {
                continue;
            }
            match fields {
                Ok(fields) => found.entries.push(Entry {
                    list,
                    place,
                    line: self.line(item),
                    fields,
                }),
                Err(_) => {
                    let line = self.line(item);
                    let label = place_label(list, place);
                    self.list_fault(
                        list,
                        key,
                        place,
                        line,
                        fault(format!("{label} is not an object."), "Write it as { … }."),
                    );
                }
            }
        }
        found
    }

    fn leave_out(&mut self, entry: &Entry, fault: Fault) {
        self.omitted.push(entry.omission(fault, true));
    }

    /// The entry is used, but not all of it.
    fn drop_part(&mut self, entry: &Entry, fault: Fault) {
        self.omitted.push(entry.omission(fault, false));
    }

    fn position(&mut self, entry: &Entry) -> Option<DesignPosition> {
        let value = entry.fields.get("position")?;
        let along = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_f64)
                .filter(|at| at.fract() == 0.0 && at.abs() <= FARTHEST)
                .map(|at| at as i32)
        };
        match (along("x"), along("y")) {
            (Some(x), Some(y)) => Some(DesignPosition { x, y }),
            _ => {
                self.drop_part(
                    entry,
                    fault(
                        "has a position that is not two whole numbers from -100000 to 100000.",
                        "Give \"position\" an \"x\" and a \"y\" in pixels, or leave it out.",
                    ),
                );
                None
            }
        }
    }

    /// The ID an optional field points at, when the list it points into has it.
    fn reference(
        &mut self,
        entry: &Entry,
        key: &str,
        used: &[&str],
        into: &List,
    ) -> Option<String> {
        let value = entry.fields.get(key)?;
        let id = value.as_str().unwrap_or_default();
        if used.contains(&id) {
            return Some(id.to_owned());
        }
        if !into.declared.contains(id) {
            self.drop_part(
                entry,
                fault(
                    format!("names a {key} that the list does not have."),
                    format!("Give \"{key}\" the ID of one of the {key}s, or leave it out."),
                ),
            );
        }
        None
    }

    /// The screen and state IDs of a section or a flow that are there to show.
    fn steps(
        &mut self,
        entry: &Entry,
        steps: &[Value],
        shown: &HashSet<String>,
        declared: &HashSet<&str>,
    ) -> Vec<String> {
        let mut kept = Vec::new();
        let mut unknown = None;
        for step in steps {
            match step.as_str() {
                Some(id) if shown.contains(id) => kept.push(id.to_owned()),
                Some(id) if declared.contains(id) => {}
                _ => unknown = unknown.or(Some(step)),
            }
        }
        if let Some(step) = unknown {
            let step = step
                .as_str()
                .map_or_else(|| step.to_string(), str::to_owned);
            self.drop_part(
                entry,
                fault(
                    format!("names '{step}', which is no screen or state."),
                    "Use the ID of a screen or a state, or remove it.",
                ),
            );
        }
        kept
    }
}

/// A usable ID that no earlier entry took.
fn checked_id(entry: &Entry, seen: &mut HashSet<String>) -> Result<String, Fault> {
    let id = entry.text("id").filter(|id| is_id(id)).ok_or_else(|| {
        fault(
            "has no usable ID.",
            "Give it an \"id\" of up to 64 letters, digits, '-' and '_'.",
        )
    })?;
    if !seen.insert(id.to_owned()) {
        return Err(fault(
            format!("uses the ID '{id}', which an earlier entry has."),
            "Give it an ID of its own.",
        ));
    }
    Ok(id.to_owned())
}

fn checked_title(entry: &Entry) -> Result<String, Fault> {
    entry
        .text("title")
        .map(str::trim)
        .filter(|title| is_title(title))
        .map(str::to_owned)
        .ok_or_else(|| {
            fault(
                "has no one-line title.",
                format!("Give it a \"title\" of at most {TITLE_LIMIT} characters."),
            )
        })
}

/// What a preview may go to.
struct Files<'a> {
    pages: Option<&'a [String]>,
    removed: &'a HashSet<&'a str>,
}

impl Files<'_> {
    fn destination(&self, entry: &Entry, file: &str) -> Result<DesignDestination, Fault> {
        if self.removed.contains(file) {
            return Err(fault("cannot be shown: its File was removed.", ""));
        }
        if self
            .pages
            .is_some_and(|pages| !pages.iter().any(|page| page == file))
        {
            return Err(fault(
                format!("points to '{file}', which is not a page of this version."),
                "Name an HTML file that is part of this Design.",
            ));
        }
        let location = |key: &str, lead: char| {
            let value = match entry.fields.get(key) {
                None => Some(""),
                Some(value) => value.as_str(),
            };
            let value = value.map(|value| value.strip_prefix(lead).unwrap_or(value));
            match value {
                Some(value)
                    if value.len() <= LOCATION_LIMIT
                        && !value.chars().any(|c| c.is_control() || c.is_whitespace())
                        && !(lead == '?' && value.contains('#')) =>
                {
                    Ok(value.to_owned())
                }
                _ => Err(fault(
                    format!("has a {key} that is not part of an address."),
                    format!("Write \"{key}\" without spaces, or leave it out."),
                )),
            }
        };
        Ok(DesignDestination {
            file: file.to_owned(),
            query: location("query", '?')?,
            hash: location("hash", '#')?,
        })
    }
}

fn screen(
    entry: &Entry,
    files: &Files<'_>,
    ids: &mut HashSet<String>,
) -> Result<DesignScreen, Fault> {
    let id = checked_id(entry, ids)?;
    let title = checked_title(entry)?;
    let side = |key: &str| {
        entry
            .fields
            .get("size")
            .and_then(|size| size.get(key))
            .and_then(Value::as_u64)
            .and_then(|side| u32::try_from(side).ok())
            .filter(|side| SIZES.contains(side))
    };
    let (Some(width), Some(height)) = (side("width"), side("height")) else {
        return Err(fault(
            "has a size outside 100 to 4000 pixels, or none.",
            "Give \"size\" a \"width\" and a \"height\" from 100 to 4000.",
        ));
    };
    let file = entry
        .text("file")
        .ok_or_else(|| fault("names no page.", "Give it the \"file\" it shows."))?;
    Ok(DesignScreen {
        destination: files.destination(entry, file)?,
        id,
        title,
        width,
        height,
        page: String::new(),
        position: None,
    })
}

/// A state, or nothing when its screen is already named as missing.
fn state(
    entry: &Entry,
    files: &Files<'_>,
    ids: &mut HashSet<String>,
    screens: &[DesignScreen],
    declared: &HashSet<String>,
) -> Result<Option<DesignState>, Fault> {
    let id = checked_id(entry, ids)?;
    let title = checked_title(entry)?;
    let on = entry.text("screen").unwrap_or_default();
    let Some(screen) = screens.iter().find(|screen| screen.id == on) else {
        if declared.contains(on) {
            return Ok(None);
        }
        return Err(fault(
            format!("belongs to '{on}', which is not a screen."),
            "Give \"screen\" the ID of one of the screens.",
        ));
    };
    let file = entry.text("file").unwrap_or(&screen.destination.file);
    Ok(Some(DesignState {
        destination: files.destination(entry, file)?,
        screen: screen.id.clone(),
        id,
        title,
        page: String::new(),
        position: None,
    }))
}

fn note(entry: &Entry, ids: &mut HashSet<String>) -> Result<(String, String), Fault> {
    let id = checked_id(entry, ids)?;
    let text = entry
        .text("text")
        .map(|text| text.replace("\r\n", "\n"))
        .filter(|text| {
            !text.trim().is_empty() && !text.chars().any(|c| c.is_control() && !"\n\t".contains(c))
        })
        .ok_or_else(|| fault("has no text.", "Give it a \"text\" in plain words."))?;
    Ok((id, text))
}

pub(super) fn read(
    bytes: &[u8],
    pages: Option<&[String]>,
    removed: &HashSet<&str>,
) -> Result<ArtifactDesign, Error> {
    let unreadable =
        |error: &dyn std::fmt::Display| problem(format_args!("is not a list of screens: {error}"));
    let text = std::str::from_utf8(bytes).map_err(|error| unreadable(&error))?;
    let lists: HashMap<String, &RawValue> =
        serde_json::from_str(text).map_err(|error| unreadable(&error))?;
    if !lists
        .get("screens")
        .is_some_and(|raw| raw.get().starts_with('['))
    {
        return Err(unreadable(&"it has no \"screens\" list"));
    }
    let mut reader = Reader {
        text,
        lists,
        omitted: Vec::new(),
    };
    let files = Files { pages, removed };

    let listed_pages = reader.list(DesignList::Pages, "pages", MAX_PAGES);
    let mut seen = HashSet::new();
    let mut design_pages = Vec::new();
    for entry in &listed_pages.entries {
        match checked_id(entry, &mut seen)
            .and_then(|id| checked_title(entry).map(|title| DesignPage { id, title }))
        {
            Ok(page) => design_pages.push(page),
            Err(fault) => reader.leave_out(entry, fault),
        }
    }
    let page_ids: Vec<&str> = design_pages.iter().map(|page| page.id.as_str()).collect();
    let first_page = page_ids.first().copied().unwrap_or_default();

    let listed_screens = reader.list(DesignList::Screens, "screens", MAX_SCREENS);
    let listed_states = reader.list(DesignList::States, "states", MAX_STATES);
    let declared: HashSet<&str> = listed_screens
        .declared
        .iter()
        .chain(&listed_states.declared)
        .map(String::as_str)
        .collect();
    let mut ids = HashSet::new();
    let mut shown = HashSet::new();
    // Each destination with the page it names itself, if any.
    let mut screens = Vec::new();
    for entry in &listed_screens.entries {
        match screen(entry, &files, &mut ids) {
            Ok(mut screen) => {
                screen.position = reader.position(entry);
                let own = reader.reference(entry, "page", &page_ids, &listed_pages);
                screen.page = own.unwrap_or_default();
                shown.insert(screen.id.clone());
                screens.push(screen);
            }
            Err(fault) => reader.leave_out(entry, fault),
        }
    }
    if screens.is_empty() {
        return Err(
            match reader.omitted.iter().find(|omission| omission.left_out) {
                Some(first) => problem(format_args!(
                    "names no usable screen. {} {}",
                    first.problem, first.fix
                )),
                None => problem("names no screen"),
            },
        );
    }
    let mut states = Vec::new();
    for entry in &listed_states.entries {
        match state(entry, &files, &mut ids, &screens, &listed_screens.declared) {
            Ok(Some(mut state)) => {
                state.position = reader.position(entry);
                let own = reader.reference(entry, "page", &page_ids, &listed_pages);
                state.page = own.unwrap_or_default();
                shown.insert(state.id.clone());
                states.push(state);
            }
            Ok(None) => {}
            Err(fault) => reader.leave_out(entry, fault),
        }
    }

    let listed_sections = reader.list(DesignList::Sections, "sections", MAX_SECTIONS);
    let mut seen = HashSet::new();
    let mut sections = Vec::new();
    let mut in_section: HashMap<String, String> = HashMap::new();
    for entry in &listed_sections.entries {
        let (id, title) = match checked_id(entry, &mut seen)
            .and_then(|id| checked_title(entry).map(|title| (id, title)))
        {
            Ok(named) => named,
            Err(fault) => {
                reader.leave_out(entry, fault);
                continue;
            }
        };
        let position = reader.position(entry);
        let own = reader.reference(entry, "page", &page_ids, &listed_pages);
        let listed = entry.fields.get("screens").and_then(Value::as_array);
        if listed.is_none() && position.is_none() {
            reader.leave_out(
                entry,
                fault(
                    "has neither screens nor a position.",
                    "Give it \"screens\", a list of IDs, or a \"position\".",
                ),
            );
            continue;
        }
        let steps = listed.map_or_else(Vec::new, |listed| {
            reader.steps(entry, listed, &shown, &declared)
        });
        // Naming the page on the screens alone is enough.
        let page = own.unwrap_or_else(|| {
            steps
                .iter()
                .find_map(|step| {
                    let screens = screens.iter().map(|screen| (&screen.id, &screen.page));
                    let states = states.iter().map(|state| (&state.id, &state.page));
                    screens
                        .chain(states)
                        .find(|(id, page)| *id == step && !page.is_empty())
                        .map(|(_, page)| page.clone())
                })
                .unwrap_or_else(|| first_page.to_owned())
        });
        for step in &steps {
            in_section
                .entry(step.clone())
                .or_insert_with(|| page.clone());
        }
        sections.push(DesignSection {
            id,
            title,
            screens: steps,
            page,
            position,
        });
    }
    for screen in &mut screens {
        if screen.page.is_empty() {
            screen.page = in_section
                .get(&screen.id)
                .map_or(first_page, String::as_str)
                .to_owned();
        }
    }
    // A state that no section lists stands with its screen.
    for state in &mut states {
        if state.page.is_empty() {
            state.page = in_section
                .get(&state.id)
                .map(String::as_str)
                .or_else(|| {
                    screens
                        .iter()
                        .find(|screen| screen.id == state.screen)
                        .map(|screen| screen.page.as_str())
                })
                .unwrap_or(first_page)
                .to_owned();
        }
    }

    let listed_notes = reader.list(DesignList::Notes, "notes", MAX_NOTES);
    let section_ids: Vec<&str> = sections.iter().map(|section| section.id.as_str()).collect();
    let mut seen = HashSet::new();
    let mut notes = Vec::new();
    for entry in &listed_notes.entries {
        let (id, mut text) = match note(entry, &mut seen) {
            Ok(note) => note,
            Err(fault) => {
                reader.leave_out(entry, fault);
                continue;
            }
        };
        if let Some((cut, _)) = text.char_indices().nth(NOTE_LIMIT) {
            text.truncate(cut);
            reader.drop_part(
                entry,
                fault(
                    "is longer than 2000 characters; the end is left out.",
                    "Shorten it, or split it into two notes.",
                ),
            );
        }
        let width = entry.fields.get("width").and_then(|value| {
            let width = value
                .as_u64()
                .and_then(|width| u32::try_from(width).ok())
                .filter(|width| NOTE_WIDTHS.contains(width));
            if width.is_none() {
                reader.drop_part(
                    entry,
                    fault(
                        "has a width outside 160 to 800 pixels.",
                        "Give \"width\" from 160 to 800, or leave it out.",
                    ),
                );
            }
            width
        });
        let position = reader.position(entry);
        let section = reader.reference(entry, "section", &section_ids, &listed_sections);
        let page = reader
            .reference(entry, "page", &page_ids, &listed_pages)
            .or_else(|| {
                let own = section.as_ref()?;
                sections
                    .iter()
                    .find(|section| section.id == *own)
                    .map(|section| section.page.clone())
            })
            .unwrap_or_else(|| first_page.to_owned());
        notes.push(DesignNote {
            id,
            text,
            width,
            page,
            section,
            position,
        });
    }

    let listed_flows = reader.list(DesignList::Flows, "flows", MAX_FLOWS);
    let mut seen = HashSet::new();
    let mut flows = Vec::new();
    for entry in &listed_flows.entries {
        let flow = checked_id(entry, &mut seen).and_then(|id| {
            let title = checked_title(entry)?;
            match entry.fields.get("steps").and_then(Value::as_array) {
                Some(steps) if !steps.is_empty() => Ok((id, title, steps)),
                _ => Err(fault("has no steps.", "Give \"steps\" a list of IDs.")),
            }
        });
        let (id, title, steps) = match flow {
            Ok(flow) => flow,
            Err(fault) => {
                reader.leave_out(entry, fault);
                continue;
            }
        };
        if steps.len() > MAX_STEPS {
            reader.drop_part(
                entry,
                fault(
                    format!("has more than {MAX_STEPS} steps; the rest are left out."),
                    "Split it into two flows.",
                ),
            );
        }
        let within = steps.get(..MAX_STEPS).unwrap_or(steps);
        let steps = reader.steps(entry, within, &shown, &declared);
        if !steps.is_empty() {
            flows.push(DesignFlow { id, title, steps });
        }
    }

    let listed_controls = reader.list(DesignList::Controls, "controls", MAX_CONTROLS);
    let mut seen = HashSet::new();
    let mut design_controls: Vec<DesignControl> = Vec::new();
    for entry in &listed_controls.entries {
        let on = entry.text("screen").unwrap_or_default();
        if !shown.contains(on) && declared.contains(on) {
            continue;
        }
        let control = checked_id(entry, &mut seen).and_then(|id| {
            let title = checked_title(entry)?;
            if !shown.contains(on) {
                return Err(fault(
                    format!("belongs to '{on}', which is no screen or state."),
                    "Give \"screen\" the ID of a screen or a state.",
                ));
            }
            let control = controls::read(&entry.fields, id, title, on.to_owned())
                .map_err(|(problem, fix)| fault(problem, fix))?;
            let others = design_controls.iter().filter(|other| other.screen == on);
            if others.clone().count() == MAX_PER_SCREEN {
                return Err(fault(
                    format!("is one too many: a screen has at most {MAX_PER_SCREEN} controls."),
                    "Keep the ones a person will want to try.",
                ));
            }
            if others
                .clone()
                .any(|other| other.variable == control.variable)
            {
                return Err(fault(
                    "changes the same property as an earlier control.",
                    "Give each control a property of its own.",
                ));
            }
            Ok(control)
        });
        match control {
            Ok(control) => design_controls.push(control),
            Err(fault) => reader.leave_out(entry, fault),
        }
    }

    Ok(ArtifactDesign {
        screens,
        states,
        flows,
        pages: design_pages,
        sections,
        notes,
        controls: design_controls,
        omitted: reader.omitted,
        missing: None,
    })
}
