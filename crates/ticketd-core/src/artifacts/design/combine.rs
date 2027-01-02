//! Putting two changes of one version together (ADR 0062): what only one side changed is
//! kept, and what both changed differently is a choice. This knows file names, bytes and
//! the list of screens, not where they are stored or how a person is asked.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{ARTIFACT_DESIGN_MEMBER, list};

/// The lists whose entries are matched by ID.
const LISTS: [&str; 7] = [
    "pages", "sections", "screens", "states", "flows", "notes", "controls",
];
/// Fields that list IDs: what either side added or took out is added or taken out.
const ID_LISTS: [&str; 2] = ["screens", "steps"];
/// Compared as a whole, whatever their bytes look like.
const PICTURES: [&str; 12] = [
    "png", "jpg", "jpeg", "gif", "webp", "avif", "svg", "ico", "woff", "woff2", "ttf", "otf",
];
/// Past this many line pairs a text is compared as a whole.
const MOST_PAIRS: usize = 4_000_000;
/// The most words of a choice that are shown.
const MOST_WORDS: usize = 80;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CombineSide {
    /// The unfinished work.
    Yours,
    /// The version that is current.
    Theirs,
}

#[derive(Debug, Clone, Copy)]
pub enum CombineContent<'a> {
    Bytes(&'a [u8]),
    /// Every side has these contents or their difference needs no reading.
    Unread,
    /// Its File was removed, so there are no bytes to show or to take apart.
    Removed,
}

/// One file of one side.
#[derive(Debug, Clone, Copy)]
pub struct CombineFile<'a> {
    pub name: &'a str,
    pub role: &'a str,
    /// Equal digests are equal contents.
    pub digest: &'a str,
    pub content: CombineContent<'a>,
}

/// Where the contents of a combined file come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CombinedFrom {
    Yours,
    Theirs,
    /// Put together from both.
    Written(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CombinedFile {
    pub name: String,
    pub role: String,
    pub from: CombinedFrom,
}

/// Something both sides changed differently.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CombineChoice {
    /// The same while both sides say the same, so that a decision outlives a newer save.
    pub id: String,
    /// The screens it shows on; empty when it is not about one screen.
    pub screens: Vec<String>,
    /// What a person calls them, or the entry or file in question.
    pub title: String,
    /// Such as `text`, `picture`, `screen` or a field of the list.
    pub subject: String,
    /// The words in question.
    pub yours: String,
    pub theirs: String,
    /// False where that side's File was removed.
    pub can_yours: bool,
    pub can_theirs: bool,
    pub chosen: Option<CombineSide>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Combined {
    /// The complete set. An open choice stands as yours until it is made.
    pub files: Vec<CombinedFile>,
    pub choices: Vec<CombineChoice>,
    /// The files whose File was removed.
    pub removed: Vec<String>,
}

struct Screen {
    id: String,
    title: String,
    files: BTreeSet<String>,
}

type Files<'a> = BTreeMap<String, &'a CombineFile<'a>>;

struct Merge<'a> {
    start: Files<'a>,
    yours: Files<'a>,
    theirs: Files<'a>,
    screens: Vec<Screen>,
    decisions: &'a BTreeMap<String, CombineSide>,
    choices: Vec<CombineChoice>,
    /// Files that a choice about a screen settles with it.
    settled: HashMap<String, CombineSide>,
    seen: HashMap<String, u32>,
}

fn by_name<'a>(files: &'a [CombineFile<'a>]) -> Files<'a> {
    files
        .iter()
        .map(|file| (file.name.to_ascii_lowercase(), file))
        .collect()
}

fn same(a: Option<&&CombineFile<'_>>, b: Option<&&CombineFile<'_>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.digest == b.digest && a.role == b.role,
        (None, None) => true,
        _ => false,
    }
}

fn text_of<'a>(file: Option<&&CombineFile<'a>>) -> Option<&'a str> {
    match file?.content {
        CombineContent::Bytes(bytes) => std::str::from_utf8(bytes)
            .ok()
            .filter(|text| !text.contains('\0')),
        CombineContent::Unread | CombineContent::Removed => None,
    }
}

fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map_or(String::new(), |(_, end)| end.to_ascii_lowercase())
}

/// Put `yours` and `theirs`, both made from `start`, together.
pub fn combine<'a>(
    start: &'a [CombineFile<'a>],
    yours: &'a [CombineFile<'a>],
    theirs: &'a [CombineFile<'a>],
    decisions: &'a BTreeMap<String, CombineSide>,
) -> Combined {
    let mut merge = Merge {
        start: by_name(start),
        yours: by_name(yours),
        theirs: by_name(theirs),
        screens: Vec::new(),
        decisions,
        choices: Vec::new(),
        settled: HashMap::new(),
        seen: HashMap::new(),
    };
    for side in [&merge.theirs, &merge.yours, &merge.start] {
        read_screens(side, &mut merge.screens);
    }
    let listed = ARTIFACT_DESIGN_MEMBER;
    let manifest = merge.manifest();
    let names: BTreeSet<String> = merge
        .yours
        .keys()
        .chain(merge.theirs.keys())
        .filter(|name| manifest.is_none() || name.as_str() != listed)
        .cloned()
        .collect();
    let mut files: Vec<CombinedFile> = names.iter().filter_map(|name| merge.file(name)).collect();
    files.extend(manifest);
    let removed = files
        .iter()
        .filter(|file| {
            let name = file.name.to_ascii_lowercase();
            let from = match file.from {
                CombinedFrom::Yours => merge.yours.get(&name),
                CombinedFrom::Theirs => merge.theirs.get(&name),
                CombinedFrom::Written(_) => None,
            };
            from.is_some_and(|from| matches!(from.content, CombineContent::Removed))
        })
        .map(|file| file.name.clone())
        .collect();
    Combined {
        files,
        choices: merge.choices,
        removed,
    }
}

/// The screens a side's list names, with the pages each shows. The first naming stands.
fn read_screens(side: &Files<'_>, into: &mut Vec<Screen>) {
    let Some(list) = text_of(side.get(ARTIFACT_DESIGN_MEMBER))
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
    else {
        return;
    };
    let text = |entry: &Value, key: &str| {
        entry
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_ascii_lowercase)
    };
    let entries = |key: &str| {
        list.get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
    };
    for entry in entries("screens") {
        let Some(id) = entry.get("id").and_then(Value::as_str) else {
            continue;
        };
        let at = match into.iter().position(|screen| screen.id == id) {
            Some(at) => at,
            None => {
                let title = entry.get("title").and_then(Value::as_str).unwrap_or(id);
                into.push(Screen {
                    id: id.to_owned(),
                    title: title.to_owned(),
                    files: BTreeSet::new(),
                });
                into.len() - 1
            }
        };
        into[at].files.extend(text(entry, "file"));
    }
    for entry in entries("states") {
        let on = entry.get("screen").and_then(Value::as_str);
        if let Some(screen) = into
            .iter_mut()
            .find(|screen| Some(screen.id.as_str()) == on)
        {
            screen.files.extend(text(entry, "file"));
        }
    }
}

impl Merge<'_> {
    /// An ID that stands for exactly these words in this place.
    fn id(&mut self, parts: &[&str]) -> String {
        let mut hash = Sha256::new();
        for part in parts {
            hash.update(part.as_bytes());
            hash.update([0]);
        }
        let id: String = hash
            .finalize()
            .iter()
            .take(8)
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let count = self.seen.entry(id.clone()).or_insert(0);
        *count += 1;
        match *count {
            1 => id,
            n => format!("{id}-{n}"),
        }
    }

    /// Record a choice and answer which side stands for now.
    fn choose(&mut self, mut choice: CombineChoice) -> CombineSide {
        let allowed = |side: &CombineSide| match side {
            CombineSide::Yours => choice.can_yours,
            CombineSide::Theirs => choice.can_theirs,
        };
        choice.chosen = self.decisions.get(&choice.id).copied().filter(allowed);
        let stands = choice.chosen.unwrap_or(if choice.can_yours {
            CombineSide::Yours
        } else {
            CombineSide::Theirs
        });
        self.choices.push(choice);
        stands
    }

    fn titles(&self, screens: &[String]) -> String {
        screens
            .iter()
            .filter_map(|id| self.screens.iter().find(|screen| screen.id == *id))
            .map(|screen| screen.title.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The screens that show `name`: those whose own page it is, or else those whose
    /// pages name it.
    fn shown_on(&self, name: &str) -> Vec<String> {
        let own: Vec<String> = self
            .screens
            .iter()
            .filter(|screen| screen.files.contains(name))
            .map(|screen| screen.id.clone())
            .collect();
        if !own.is_empty() {
            return own;
        }
        let named = |page: &String| {
            [&self.yours, &self.theirs].into_iter().any(|side| {
                text_of(side.get(page)).is_some_and(|text| text.to_ascii_lowercase().contains(name))
            })
        };
        self.screens
            .iter()
            .filter(|screen| screen.files.iter().any(named))
            .map(|screen| screen.id.clone())
            .collect()
    }

    fn taken(&self, name: &str, side: CombineSide) -> Option<CombinedFile> {
        let (files, from) = match side {
            CombineSide::Yours => (&self.yours, CombinedFrom::Yours),
            CombineSide::Theirs => (&self.theirs, CombinedFrom::Theirs),
        };
        files.get(name).map(|file| CombinedFile {
            name: file.name.to_owned(),
            role: file.role.to_owned(),
            from,
        })
    }

    fn file(&mut self, name: &str) -> Option<CombinedFile> {
        if let Some(&side) = self.settled.get(name) {
            return self.taken(name, side);
        }
        let (was, yours, theirs) = (
            self.start.get(name).copied(),
            self.yours.get(name).copied(),
            self.theirs.get(name).copied(),
        );
        let (was, yours, theirs) = (was.as_ref(), yours.as_ref(), theirs.as_ref());
        if same(yours, theirs) || same(yours, was) {
            return self.taken(name, CombineSide::Theirs);
        }
        if same(theirs, was) {
            return self.taken(name, CombineSide::Yours);
        }
        if !PICTURES.contains(&extension(name).as_str())
            && let (Some(was), Some(yours), Some(theirs)) = (was, yours, theirs)
            && let (Some(a), Some(b), Some(c)) = (
                text_of(Some(was)),
                text_of(Some(yours)),
                text_of(Some(theirs)),
            )
            && let Some(text) = self.lines(name, a, b, c)
        {
            let role = if yours.role == was.role {
                theirs.role
            } else {
                yours.role
            };
            let from = if text.as_bytes() == c.as_bytes() && role == theirs.role {
                CombinedFrom::Theirs
            } else if text.as_bytes() == b.as_bytes() && role == yours.role {
                CombinedFrom::Yours
            } else {
                CombinedFrom::Written(text.into_bytes())
            };
            return Some(CombinedFile {
                name: theirs.name.to_owned(),
                role: role.to_owned(),
                from,
            });
        }
        let shown = yours.or(theirs)?.name.to_owned();
        let kind = match extension(name).as_str() {
            "woff" | "woff2" | "ttf" | "otf" => "font",
            end if PICTURES.contains(&end) => "picture",
            _ => "file",
        };
        let said = |file: Option<&&CombineFile<'_>>| match file {
            None => "Removed",
            Some(file) if matches!(file.content, CombineContent::Removed) => "Its File was removed",
            Some(_) if was.is_none() => "Added",
            Some(_) => "Changed",
        };
        let there = |file: Option<&&CombineFile<'_>>| {
            file.is_none_or(|file| !matches!(file.content, CombineContent::Removed))
        };
        let screens = self.shown_on(name);
        let title = match self.titles(&screens) {
            titles if titles.is_empty() => shown,
            titles => titles,
        };
        let id = self.id(&[
            "file",
            name,
            yours.map_or("", |file| file.digest),
            theirs.map_or("", |file| file.digest),
        ]);
        let side = self.choose(CombineChoice {
            id,
            screens,
            title,
            subject: kind.to_owned(),
            yours: said(yours).to_owned(),
            theirs: said(theirs).to_owned(),
            can_yours: there(yours),
            can_theirs: there(theirs),
            chosen: None,
        });
        self.taken(name, side)
    }

    /// Both texts put together by lines, with a choice for each place both changed
    /// differently. `None` when they are too large to compare by lines.
    fn lines(&mut self, name: &str, was: &str, yours: &str, theirs: &str) -> Option<String> {
        fn split(text: &str) -> Vec<&str> {
            text.split_inclusive('\n').collect()
        }
        let (was, yours, theirs) = (split(was), split(yours), split(theirs));
        let in_yours = matched(&was, &yours)?;
        let in_theirs = matched(&was, &theirs)?;
        let mut out = String::new();
        let (mut at, mut a, mut b) = (0, 0, 0);
        loop {
            let next =
                (at..was.len()).find_map(|line| Some((line, in_yours[line]?, in_theirs[line]?)));
            let (line, to_a, to_b) = next.unwrap_or((was.len(), yours.len(), theirs.len()));
            let base = was[at..line].concat();
            let ours = yours[a..to_a].concat();
            let other = theirs[b..to_b].concat();
            if ours == other || ours == base {
                out.push_str(&other);
            } else if other == base {
                out.push_str(&ours);
            } else {
                let side = self.hunk(name, &base, &ours, &other);
                out.push_str(match side {
                    CombineSide::Yours => &ours,
                    CombineSide::Theirs => &other,
                });
            }
            let Some((line, to_a, to_b)) = next else {
                return Some(out);
            };
            out.push_str(was[line]);
            (at, a, b) = (line + 1, to_a + 1, to_b + 1);
        }
    }

    fn hunk(&mut self, name: &str, was: &str, yours: &str, theirs: &str) -> CombineSide {
        // Two sides that read the same are nothing to choose from.
        if collapsed(yours) == collapsed(theirs) {
            return CombineSide::Theirs;
        }
        let (subject, a, b) = difference(&extension(name), yours, theirs);
        let screens = self.shown_on(name);
        let title = match self.titles(&screens) {
            titles if titles.is_empty() => name.to_owned(),
            titles => titles,
        };
        let id = self.id(&["text", name, was, yours, theirs]);
        self.choose(CombineChoice {
            id,
            screens,
            title,
            subject: subject.to_owned(),
            yours: a,
            theirs: b,
            can_yours: true,
            can_theirs: true,
            chosen: None,
        })
    }

    /// The list of screens put together entry by entry and field by field; `None` when
    /// it is to be treated as any other file.
    fn manifest(&mut self) -> Option<CombinedFile> {
        let name = ARTIFACT_DESIGN_MEMBER;
        let was = self.start.get(name).copied();
        let yours = self.yours.get(name).copied()?;
        let theirs = self.theirs.get(name).copied()?;
        let a = text_of(Some(&yours))?;
        let c = text_of(Some(&theirs))?;
        let s = text_of(was.as_ref()).unwrap_or("{}");
        let (start_root, yours_root, theirs_root) = (object(s)?, object(a)?, object(c)?);
        let keys: Vec<&String> = union(&theirs_root, &yours_root, &start_root);
        let mut out = c.to_owned();
        for key in keys {
            let get = |root: &[(String, &str)]| {
                root.iter()
                    .find(|(name, _)| name == key)
                    .map(|(_, value)| (*value).to_owned())
            };
            let (s, y, t) = (get(&start_root), get(&yours_root), get(&theirs_root));
            let (s, y, t) = (s.as_deref(), y.as_deref(), t.as_deref());
            let merged = if LISTS.contains(&key.as_str())
                && [s, y, t]
                    .iter()
                    .flatten()
                    .all(|value| list::entries(value).is_some())
            {
                Some(self.list(key, s, y, t))
                    .filter(|merged| t.is_some() || list::entries(merged) != Some(Vec::new()))
            } else {
                self.value(&[key], key, &[], s, y, t)
            };
            if merged.as_deref() != t {
                out = list::with_field(&out, key, merged.as_deref());
            }
        }
        let from = if out == c {
            CombinedFrom::Theirs
        } else if out == a {
            CombinedFrom::Yours
        } else {
            CombinedFrom::Written(out.into_bytes())
        };
        Some(CombinedFile {
            name: theirs.name.to_owned(),
            role: theirs.role.to_owned(),
            from,
        })
    }

    /// One value: the side that changed it, or a choice when both did.
    fn value(
        &mut self,
        place: &[&str],
        title: &str,
        screens: &[String],
        was: Option<&str>,
        yours: Option<&str>,
        theirs: Option<&str>,
    ) -> Option<String> {
        let parsed =
            |text: Option<&str>| text.and_then(|text| serde_json::from_str::<Value>(text).ok());
        let (s, y, t) = (parsed(was), parsed(yours), parsed(theirs));
        if y == t || y == s {
            return theirs.map(str::to_owned);
        }
        if t == s {
            return yours.map(str::to_owned);
        }
        let key = place.last().copied().unwrap_or_default();
        if ID_LISTS.contains(&key)
            && let (Some(y), Some(t)) = (ids(y.as_ref()), ids(t.as_ref()))
        {
            let s = ids(s.as_ref()).unwrap_or_default();
            let keep: Vec<&str> = ordered(&s, &y, &t)
                .into_iter()
                .filter(|id| {
                    let (in_s, in_y, in_t) = (s.contains(id), y.contains(id), t.contains(id));
                    if in_s { in_y && in_t } else { in_y || in_t }
                })
                .collect();
            return serde_json::to_string(&keep).ok();
        }
        let said = |value: &Option<Value>| match value {
            None => "Removed".to_owned(),
            Some(Value::String(text)) => shortened(&collapsed(text)),
            Some(other) => shortened(&other.to_string()),
        };
        let mut parts = vec!["field"];
        parts.extend(place);
        parts.extend([yours.unwrap_or_default(), theirs.unwrap_or_default()]);
        let id = self.id(&parts);
        let side = self.choose(CombineChoice {
            id,
            screens: screens.to_vec(),
            title: title.to_owned(),
            subject: key.to_owned(),
            yours: said(&y),
            theirs: said(&t),
            can_yours: true,
            can_theirs: true,
            chosen: None,
        });
        match side {
            CombineSide::Yours => yours,
            CombineSide::Theirs => theirs,
        }
        .map(str::to_owned)
    }

    /// One list of entries, matched by ID. Answers with the text of the whole array.
    fn list(
        &mut self,
        key: &str,
        was: Option<&str>,
        yours: Option<&str>,
        theirs: Option<&str>,
    ) -> String {
        let read = |array: Option<&'_ str>| -> (Vec<(String, String)>, Vec<String>) {
            let mut named = Vec::new();
            let mut others = Vec::new();
            for entry in array.and_then(list::entries).unwrap_or_default() {
                let id = serde_json::from_str::<Value>(entry)
                    .ok()
                    .and_then(|entry| entry.get("id")?.as_str().map(str::to_owned));
                match id {
                    Some(id) if !named.iter().any(|(at, _)| *at == id) => {
                        named.push((id, entry.to_owned()));
                    }
                    _ => others.push(entry.to_owned()),
                }
            }
            (named, others)
        };
        let ((s, s_other), (y, y_other), (t, t_other)) = (read(was), read(yours), read(theirs));
        fn of<'e>(side: &'e [(String, String)], id: &str) -> Option<&'e str> {
            side.iter()
                .find(|(at, _)| at == id)
                .map(|(_, entry)| entry.as_str())
        }
        fn keys(side: &[(String, String)]) -> Vec<&str> {
            side.iter().map(|(id, _)| id.as_str()).collect()
        }
        let order = ordered(&keys(&s), &keys(&y), &keys(&t));
        let mut merged = Vec::new();
        for id in order {
            let (was, yours, theirs) = (of(&s, id), of(&y, id), of(&t, id));
            let screens = match key {
                "screens" => vec![id.to_owned()],
                "states" => [theirs, yours]
                    .iter()
                    .flatten()
                    .find_map(|entry| {
                        let entry: Value = serde_json::from_str(entry).ok()?;
                        Some(vec![entry.get("screen")?.as_str()?.to_owned()])
                    })
                    .unwrap_or_default(),
                _ => Vec::new(),
            };
            let title = [theirs, yours]
                .iter()
                .flatten()
                .find_map(|entry| {
                    let entry: Value = serde_json::from_str(entry).ok()?;
                    Some(entry.get("title")?.as_str()?.to_owned())
                })
                .unwrap_or_else(|| id.to_owned());
            match (yours, theirs) {
                (Some(yours), Some(theirs)) => {
                    merged.push(self.entry(&[key, id], &title, &screens, was, yours, theirs));
                }
                (None, None) => {}
                (yours, theirs) => {
                    let Some(there) = yours.or(theirs) else {
                        continue;
                    };
                    let Some(was) = was else {
                        merged.push(there.to_owned());
                        continue;
                    };
                    let mine = yours.is_some();
                    let own = if key == "screens" {
                        self.own_files(id)
                    } else {
                        Vec::new()
                    };
                    let side = if mine { &self.yours } else { &self.theirs };
                    let changed = !equal(was, there)
                        || own
                            .iter()
                            .any(|name| !same(self.start.get(name), side.get(name)));
                    if !changed {
                        continue;
                    }
                    let choice =
                        self.id(&["gone", key, id, yours.unwrap_or(""), theirs.unwrap_or("")]);
                    let said = |kept: bool| if kept { "Keep it" } else { "Remove it" }.to_owned();
                    let side = self.choose(CombineChoice {
                        id: choice,
                        screens,
                        title,
                        subject: key.strip_suffix('s').unwrap_or(key).to_owned(),
                        yours: said(mine),
                        theirs: said(!mine),
                        can_yours: true,
                        can_theirs: true,
                        chosen: None,
                    });
                    for name in own {
                        self.settled.insert(name, side);
                    }
                    let kept = match side {
                        CombineSide::Yours => yours,
                        CombineSide::Theirs => theirs,
                    };
                    merged.extend(kept.map(str::to_owned));
                }
            }
        }
        merged.extend(t_other.iter().cloned());
        merged.extend(
            y_other
                .into_iter()
                .filter(|entry| !s_other.contains(entry) && !t_other.contains(entry)),
        );
        let merged: Vec<&str> = merged.iter().map(String::as_str).collect();
        list::with_entries(theirs.or(yours).unwrap_or("[]"), &merged)
    }

    /// The pages only this screen shows.
    fn own_files(&self, id: &str) -> Vec<String> {
        let Some(screen) = self.screens.iter().find(|screen| screen.id == id) else {
            return Vec::new();
        };
        screen
            .files
            .iter()
            .filter(|file| {
                !self
                    .screens
                    .iter()
                    .any(|other| other.id != id && other.files.contains(*file))
            })
            .cloned()
            .collect()
    }

    /// One entry that both sides have, field by field.
    fn entry(
        &mut self,
        place: &[&str],
        title: &str,
        screens: &[String],
        was: Option<&str>,
        yours: &str,
        theirs: &str,
    ) -> String {
        if equal(yours, theirs) {
            return theirs.to_owned();
        }
        let start = was.and_then(object).unwrap_or_default();
        let (Some(mine), Some(other)) = (object(yours), object(theirs)) else {
            return theirs.to_owned();
        };
        let mut out = theirs.to_owned();
        for key in union(&other, &mine, &start) {
            let get = |side: &[(String, &str)]| {
                side.iter()
                    .find(|(name, _)| name == key)
                    .map(|(_, value)| (*value).to_owned())
            };
            let (s, y, t) = (get(&start), get(&mine), get(&other));
            let mut at = place.to_vec();
            at.push(key);
            let merged = self.value(
                &at,
                title,
                screens,
                s.as_deref(),
                y.as_deref(),
                t.as_deref(),
            );
            if merged != t {
                out = list::with_field(&out, key, merged.as_deref());
            }
        }
        out
    }
}

fn object(text: &str) -> Option<Vec<(String, &str)>> {
    list::members(text)
}

/// Every key of the three, in the order of the first that has it.
fn union<'a>(
    first: &'a [(String, &str)],
    second: &'a [(String, &str)],
    third: &'a [(String, &str)],
) -> Vec<&'a String> {
    let mut seen = HashSet::new();
    first
        .iter()
        .chain(second)
        .chain(third)
        .map(|(key, _)| key)
        .filter(|key| seen.insert(*key))
        .collect()
}

fn equal(a: &str, b: &str) -> bool {
    a == b || serde_json::from_str::<Value>(a).ok() == serde_json::from_str::<Value>(b).ok()
}

fn ids(value: Option<&Value>) -> Option<Vec<&str>> {
    let ids: Vec<&str> = value?
        .as_array()?
        .iter()
        .map(Value::as_str)
        .collect::<Option<_>>()?;
    // A walk may show a screen twice; then the order is part of the meaning.
    let once: HashSet<&&str> = ids.iter().collect();
    (once.len() == ids.len()).then_some(ids)
}

/// Every ID of either side once. The order is theirs, unless only yours was reordered;
/// what the other side added stands after what it followed there.
fn ordered<'a>(was: &[&'a str], yours: &[&'a str], theirs: &[&'a str]) -> Vec<&'a str> {
    let common = |side: &[&'a str]| -> Vec<&'a str> {
        side.iter()
            .copied()
            .filter(|id| was.contains(id) && yours.contains(id) && theirs.contains(id))
            .collect()
    };
    let (base, other) = if common(theirs) == common(was) {
        (yours, theirs)
    } else {
        (theirs, yours)
    };
    let mut order = base.to_vec();
    let mut after: Option<&str> = None;
    for &id in other {
        if !order.contains(&id) {
            let at = after
                .and_then(|after| order.iter().position(|each| *each == after))
                .map_or(0, |at| at + 1);
            order.insert(at, id);
        }
        after = Some(id);
    }
    order
}

/// For each line of `was`, the line of `side` it is, in a longest common run of lines.
fn matched(was: &[&str], side: &[&str]) -> Option<Vec<Option<usize>>> {
    let mut found = vec![None; was.len()];
    let head = was.iter().zip(side).take_while(|(a, b)| a == b).count();
    let tail = was[head..]
        .iter()
        .rev()
        .zip(side[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    for (line, found) in found.iter_mut().take(head).enumerate() {
        *found = Some(line);
    }
    for back in 1..=tail {
        found[was.len() - back] = Some(side.len() - back);
    }
    let (rows, columns) = (&was[head..was.len() - tail], &side[head..side.len() - tail]);
    let (n, m) = (rows.len(), columns.len());
    if n == 0 || m == 0 {
        return Some(found);
    }
    if n.saturating_mul(m) > MOST_PAIRS {
        return None;
    }
    let width = m + 1;
    let mut length = vec![0u32; (n + 1) * width];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            length[i * width + j] = if rows[i] == columns[j] {
                length[(i + 1) * width + j + 1] + 1
            } else {
                length[(i + 1) * width + j].max(length[i * width + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if rows[i] == columns[j] {
            found[head + i] = Some(head + j);
            (i, j) = (i + 1, j + 1);
        } else if length[(i + 1) * width + j] >= length[i * width + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    Some(found)
}

fn collapsed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn shortened(text: &str) -> String {
    if text.chars().count() <= MOST_WORDS {
        return text.to_owned();
    }
    let cut: String = text.chars().take(MOST_WORDS).collect();
    format!("{cut}…")
}

fn plain(text: &str) -> String {
    let words = collapsed(text);
    if words.is_empty() {
        "Nothing".to_owned()
    } else {
        shortened(&words)
    }
}

/// The words a person reads in a piece of a page: what is outside its tags.
fn visible(text: &str) -> String {
    let mut words = String::new();
    let mut tag = false;
    for c in text.chars() {
        match c {
            '<' => {
                tag = true;
                words.push(' ');
            }
            '>' if tag => tag = false,
            _ if !tag => words.push(c),
            _ => {}
        }
    }
    collapsed(&words)
}

/// Words, runs of space, and every other character on its own.
fn tokens(text: &str) -> Vec<&str> {
    let kind = |c: char| match c {
        c if c.is_alphanumeric() => Some(false),
        c if c.is_whitespace() => Some(true),
        _ => None,
    };
    let mut found = Vec::new();
    let (mut from, mut last) = (0, None);
    for (at, c) in text.char_indices() {
        let this = kind(c);
        if at > from && (this.is_none() || this != last) {
            found.push(&text[from..at]);
            from = at;
        }
        last = this;
    }
    if from < text.len() {
        found.push(&text[from..]);
    }
    found
}

/// Whether `at` is inside a tag of `text`.
fn in_tag(text: &str, at: usize) -> bool {
    text[..at].rfind('<') > text[..at].rfind('>')
}

/// Whether `at` is inside the contents of that element, whose text no person reads.
fn inside(element: &str, text: &str, at: usize) -> bool {
    let before = text[..at].to_ascii_lowercase();
    before.rfind(&format!("<{element}")) > before.rfind(&format!("</{element}"))
}

/// The bytes that both texts have in common at the start and at the end, by whole words.
fn common(a: &str, b: &str) -> (usize, usize) {
    let (a, b) = (tokens(a), tokens(b));
    let head = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let bytes = |tokens: &[&str]| tokens.iter().map(|token| token.len()).sum();
    (bytes(&a[..head]), bytes(&a[a.len() - tail..]))
}

/// What two differing pieces of a text are, and what each says there. A page is cut to
/// what differs: words between tags are shown as the words of their part, and anything
/// else as it is written, with "…" for what both sides have around it.
fn difference(extension: &str, yours: &str, theirs: &str) -> (&'static str, String, String) {
    let page = matches!(extension, "html" | "htm");
    let (mut head, mut tail) = common(yours, theirs);
    let style = extension == "css" || (page && inside("style", yours, head));
    let raw = style || (page && inside("script", yours, head));
    // A change within a tag is the whole tag.
    if page && !raw && in_tag(yours, head) {
        head = yours[..head].rfind('<').unwrap_or(head);
    }
    let rest = |text: &str, tail: usize| text[head..text.len() - tail].to_owned();
    if page && !raw {
        for text in [yours, theirs] {
            let end = text.len() - tail;
            if in_tag(text, end)
                && let Some(close) = text[end..].find('>')
            {
                tail = tail.min(text.len() - end - close - 1);
            }
        }
        let between = |text: &str| !rest(text, tail).contains(['<', '>']) && !in_tag(text, head);
        if between(yours) && between(theirs) {
            let from = yours[..head].rfind('>').map_or(0, |at| at + 1);
            let after = yours[yours.len() - tail..].find('<').unwrap_or(tail);
            let whole = |text: &str| plain(&text[from..text.len() - tail + after]);
            let (a, b) = (whole(yours), whole(theirs));
            if a != b {
                let open = yours[..from].rfind('<').map_or("", |at| &yours[at..from]);
                return (
                    if is_button(open) {
                        "button text"
                    } else {
                        "text"
                    },
                    a,
                    b,
                );
            }
        }
    }
    let cut = |words: String| {
        let before = if yours[..head].trim().is_empty() {
            ""
        } else {
            "…"
        };
        let after = if yours[yours.len() - tail..].trim().is_empty() {
            ""
        } else {
            "…"
        };
        match words.as_str() {
            "" => "Nothing".to_owned(),
            _ => format!("{before}{}{after}", shortened(&words)),
        }
    };
    let (a, b) = (rest(yours, tail), rest(theirs, tail));
    if page && !raw {
        let (a, b) = (visible(&a), visible(&b));
        if shortened(&a) != shortened(&b) {
            return ("text", cut(a), cut(b));
        }
    }
    let subject = if style {
        "style"
    } else if page {
        "code"
    } else {
        "text"
    };
    (subject, cut(collapsed(&a)), cut(collapsed(&b)))
}

/// Whether a start tag is a button's, by its name or what it is called.
fn is_button(tag: &str) -> bool {
    let tag = tag.to_ascii_lowercase();
    tag.starts_with("<button") || tag.contains("btn") || tag.contains("button")
}

#[cfg(test)]
mod tests;
