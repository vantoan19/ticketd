//! Reading a Claude Design canvas: files with a `canvas.json` that places `.dc.html`
//! screens (ADR 0066 amendment). Claude Design's own script is never part of them; ticketd
//! puts its own in that place.
//!
//! Nothing here touches the Workspace. A caller says which files there are and how to
//! read one, so a ZIP, its preview and a converted version are read the same way.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    ops::Range,
    sync::LazyLock,
};

use percent_encoding::percent_decode_str;
use regex::Regex;
use serde_json::{Map, Value, json};

/// ticketd's script for a screen: it fills the holes of the markup and draws again.
pub(crate) const RUNTIME: &str = include_str!("claude/dc-runtime.js");
/// The name screens ask for their script by.
pub(crate) const RUNTIME_NAME: &str = "support.js";
const CANVAS: &str = "canvas.json";
const ASSETS: &str = "assets.json";
const SCREEN: &str = ".dc.html";
const BLOB: &str = "/_blob/";
/// The most of `canvas.json` or `assets.json` that is read.
pub(crate) const CANVAS_BYTES: usize = 2 * 1024 * 1024;
const ID_LIMIT: usize = 64;
const TITLE_LIMIT: usize = 120;
const FARTHEST: f64 = 100_000.0;

/// Reads one of the files by its path, if it is there and can be read.
pub(crate) type Reader<'a> = dyn FnMut(&str) -> Option<Vec<u8>> + 'a;

/// What one screen asks for and does not get.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Lacks {
    /// As the pages write them, relative to the canvas.
    pub files: Vec<String>,
    /// Components of a design system, whose code is not drawn here.
    pub components: Vec<String>,
}

#[derive(Debug)]
pub(crate) struct Canvas {
    /// The folder `canvas.json` lies in: empty, or ending in '/'.
    folder: String,
    /// The path of every screen's page, whether the file is there or not.
    boards: Vec<String>,
    /// Where each uploaded file that the pages name as `/_blob/<id>` lies.
    blobs: BTreeMap<String, String>,
    /// The list of screens in ticketd's words, its `file`s being board paths.
    list: Value,
}

fn folder_of(path: &str) -> &str {
    path.rfind('/').map_or("", |at| &path[..=at])
}

fn name_of(path: &str) -> &str {
    &path[folder_of(path).len()..]
}

fn ends_with_ignoring_case(path: &str, end: &str) -> bool {
    path.len() >= end.len()
        && path.as_bytes()[path.len() - end.len()..].eq_ignore_ascii_case(end.as_bytes())
}

pub(crate) fn is_screen_file(path: &str) -> bool {
    ends_with_ignoring_case(path, SCREEN)
}

/// `path` written from `folder`, with `.` and `..` worked out. None when it is absolute
/// or leads out of the files.
fn join(folder: &str, path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    if path.starts_with('/') || path.contains(':') || path.chars().any(char::is_control) {
        return None;
    }
    let mut parts: Vec<&str> = folder.split('/').filter(|part| !part.is_empty()).collect();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// The way from a file in `folder` to the file `to`.
fn relative(folder: &str, to: &str) -> String {
    let from: Vec<&str> = folder.split('/').filter(|part| !part.is_empty()).collect();
    let target: Vec<&str> = to.split('/').collect();
    let shared = from
        .iter()
        .zip(&target[..target.len().saturating_sub(1)])
        .take_while(|(a, b)| a == b)
        .count();
    let mut path = "../".repeat(from.len() - shared);
    path.push_str(&target[shared..].join("/"));
    path
}

fn line(text: &str) -> String {
    text.trim()
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(TITLE_LIMIT)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// A usable ID out of any text, one that `taken` does not hold yet.
fn id_from(text: &str, taken: &mut HashSet<String>) -> String {
    let mut base: String = text
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(ID_LIMIT - 4)
        .collect();
    if base.trim_matches('-').is_empty() {
        base = "screen".into();
    }
    let mut id = base.clone();
    let mut number = 1;
    while !taken.insert(id.to_ascii_lowercase()) {
        number += 1;
        id = format!("{base}-{number}");
    }
    id
}

fn position(entry: &Value) -> Option<Value> {
    let along = |key: &str| {
        entry
            .get(key)
            .and_then(Value::as_f64)
            .map(|at| at.round().clamp(-FARTHEST, FARTHEST) as i64)
    };
    Some(json!({ "x": along("x")?, "y": along("y")? }))
}

fn side(entry: &Value, key: &str) -> Value {
    entry
        .get(key)
        .and_then(Value::as_f64)
        .map_or(Value::Null, |side| {
            json!(side.round().clamp(100.0, 4000.0) as u32)
        })
}

fn object(bytes: &[u8]) -> Option<Map<String, Value>> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    serde_json::from_slice(bytes).ok()
}

impl Canvas {
    /// The canvas these files hold, if they hold one.
    pub(crate) fn find<'n>(
        names: impl Iterator<Item = &'n str>,
        read: &mut Reader<'_>,
    ) -> Option<Self> {
        let mut found: Vec<&str> = names.filter(|path| name_of(path) == CANVAS).collect();
        found.sort_by_key(|path| (path.matches('/').count(), *path));
        found.into_iter().find_map(|path| {
            let canvas = object(&read(path)?)?;
            let boards = canvas.get("boards")?.as_object()?;
            boards
                .keys()
                .any(|name| is_screen_file(name))
                .then(|| Self::read_canvas(folder_of(path), &canvas, boards, read))
        })
    }

    fn read_canvas(
        folder: &str,
        canvas: &Map<String, Value>,
        boards: &Map<String, Value>,
        read: &mut Reader<'_>,
    ) -> Self {
        let entries = |key: &str| canvas.get(key).and_then(Value::as_array);
        let mut page_ids = HashMap::new();
        let mut taken = HashSet::new();
        let pages: Vec<Value> = entries("pages")
            .into_iter()
            .flatten()
            .filter_map(|page| {
                let own = page.get("id").and_then(Value::as_str)?;
                let id = id_from(own, &mut taken);
                page_ids.insert(own.to_owned(), id.clone());
                let title = line(page.get("name").and_then(Value::as_str).unwrap_or_default());
                let title = if title.is_empty() { id.clone() } else { title };
                Some(json!({ "id": id, "title": title }))
            })
            .collect();
        let page_of = |entry: &Value| {
            entry
                .get("page")
                .and_then(Value::as_str)
                .and_then(|page| page_ids.get(page).cloned())
        };

        // The canvas's own order first, then whatever it does not name.
        let mut listed = HashSet::new();
        let ordered: Vec<&String> = entries("order")
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter_map(|name| boards.get_key_value(name).map(|(name, _)| name))
            .chain(boards.keys())
            .filter(|name| is_screen_file(name) && listed.insert(name.as_str()))
            .collect();
        let mut ids = HashSet::new();
        let mut paths = Vec::new();
        let screens: Vec<Value> = ordered
            .into_iter()
            .map(|name| {
                let board = &boards[name];
                // A board that leads out keeps its own words, so that the list says so.
                let path = join(folder, name);
                if let Some(path) = &path {
                    paths.push(path.clone());
                }
                let file = name_of(name.trim_end_matches('/'));
                let stem = &file[..file.len().saturating_sub(SCREEN.len())];
                let id = id_from(stem, &mut ids);
                let title = line(
                    board
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or_default(),
                );
                let mut screen = json!({
                    "id": id,
                    "title": if title.is_empty() { id.clone() } else { title },
                    "size": { "width": side(board, "w"), "height": side(board, "h") },
                    "file": path.unwrap_or_else(|| name.clone()),
                });
                if let Some(page) = page_of(board) {
                    screen["page"] = page.into();
                }
                if let Some(position) = position(board) {
                    screen["position"] = position;
                }
                screen
            })
            .collect();

        let mut sections = Vec::new();
        let mut notes = Vec::new();
        let mut note_ids = HashSet::new();
        let mut section_ids = HashSet::new();
        let written: Vec<(String, &Value)> = match canvas.get("notes") {
            Some(Value::Object(notes)) => notes.iter().map(|(id, n)| (id.clone(), n)).collect(),
            Some(Value::Array(notes)) => notes
                .iter()
                .enumerate()
                .map(|(at, n)| (format!("note-{}", at + 1), n))
                .collect(),
            _ => Vec::new(),
        };
        for (own, entry) in written {
            let Some(text) = entry.get("text").and_then(Value::as_str) else {
                continue;
            };
            let kind = entry.get("kind").and_then(Value::as_str);
            let mut made = match kind {
                Some("title1") => {
                    let title = line(text);
                    if title.is_empty() {
                        continue;
                    }
                    json!({ "id": id_from(&own, &mut section_ids), "title": title })
                }
                None => {
                    let mut note = json!({ "id": id_from(&own, &mut note_ids), "text": text });
                    if let Some(width) = entry.get("w").and_then(Value::as_f64) {
                        note["width"] = json!(width.round().clamp(160.0, 800.0) as u32);
                    }
                    note
                }
                // Links and kinds ticketd does not know are not carried over.
                Some(_) => continue,
            };
            if let Some(page) = page_of(entry) {
                made["page"] = page.into();
            }
            if let Some(position) = position(entry) {
                made["position"] = position;
            }
            if kind.is_some() {
                sections.push(made);
            } else {
                notes.push(made);
            }
        }

        let blobs = blobs(folder, read);
        Self {
            folder: folder.to_owned(),
            boards: paths,
            blobs,
            list: json!({
                "pages": pages,
                "sections": sections,
                "screens": screens,
                "notes": notes,
            }),
        }
    }

    pub(crate) fn boards(&self) -> &[String] {
        &self.boards
    }

    pub(crate) fn is_board(&self, path: &str) -> bool {
        self.boards.iter().any(|board| board == path)
    }

    /// The list of screens, each naming its page by `file`; one that gives none is
    /// not listed.
    pub(crate) fn list(&self, file: impl Fn(&str) -> Option<String>) -> Vec<u8> {
        let mut list = self.list.clone();
        if let Some(screens) = list["screens"].as_array_mut() {
            screens.retain_mut(|screen| {
                let renamed = screen["file"].as_str().and_then(&file);
                renamed
                    .map(|renamed| screen["file"] = renamed.into())
                    .is_some()
            });
        }
        serde_json::to_vec_pretty(&list).unwrap_or_default()
    }

    /// Whether a page asks here for its script, which ticketd answers with its own.
    pub(crate) fn serves_runtime(&self, path: &str) -> bool {
        name_of(path) == RUNTIME_NAME
            && self
                .boards
                .iter()
                .any(|board| folder_of(board) == folder_of(path))
    }

    /// A path as a person reads it: from the canvas's folder.
    fn shown<'p>(&self, path: &'p str) -> &'p str {
        path.strip_prefix(&self.folder).unwrap_or(path)
    }

    /// The page that stands in for a screen whose file is not there.
    pub(crate) fn placeholder(&self, board: &str) -> Vec<u8> {
        let title = serde_json::from_slice::<Value>(&self.list(|file| Some(file.to_owned())))
            .ok()
            .and_then(|list| {
                let screen = list["screens"]
                    .as_array()?
                    .iter()
                    .find(|screen| screen["file"].as_str() == Some(board))?;
                screen["title"].as_str().map(str::to_owned)
            });
        placeholder(title.as_deref().unwrap_or("This screen"), self.shown(board))
    }

    /// The text of the file at `path`, with each uploaded file named by its path here.
    pub(crate) fn point_blobs(&self, path: &str, text: &str) -> String {
        let mut text = text.to_owned();
        for (id, to) in &self.blobs {
            text = replace_blob(&text, id, &relative(folder_of(path), to));
        }
        text
    }
}

fn placeholder(title: &str, file: &str) -> Vec<u8> {
    let text = |value: &str| {
        value
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let (title, file) = (text(title), text(file));
    format!(
        "<!doctype html>\n<meta charset=\"utf-8\">\n<title>This screen is missing</title>\n\
         <body style=\"margin:0;min-height:100vh;display:flex;flex-direction:column;\
         justify-content:center;gap:12px;padding:24px;box-sizing:border-box;\
         font:16px/1.5 system-ui,sans-serif;color:#45554e;background:#fff\">\n\
         <strong style=\"font-size:20px;color:#1d2a26\">{title} couldn’t open</strong>\n\
         <span>The ZIP is missing <b style=\"overflow-wrap:anywhere\">{file}</b>.</span>\n\
         <span>Include the file when you export the Design again.</span>\n</body>\n"
    )
    .into_bytes()
}

/// Every `assets.json` from the canvas's folder up to the top says where uploads lie.
fn blobs(folder: &str, read: &mut Reader<'_>) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let mut at = folder;
    loop {
        if let Some(map) = read(&format!("{at}{ASSETS}")).and_then(|bytes| object(&bytes)) {
            for (id, path) in map {
                let usable = !id.is_empty()
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
                if let Some(path) = path.as_str().and_then(|path| join(at, path))
                    && usable
                {
                    found.entry(id).or_insert(path);
                }
            }
        }
        if at.is_empty() {
            return found;
        }
        at = folder_of(&at[..at.len() - 1]);
    }
}

/// Replace `/_blob/<id>` where exactly that ID stands.
fn replace_blob(text: &str, id: &str, with: &str) -> String {
    let named = format!("{BLOB}{id}");
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(&named) {
        let after = &rest[at + named.len()..];
        out.push_str(&rest[..at]);
        let longer = after
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
        out.push_str(if longer { &named } else { with });
        rest = after;
    }
    out.push_str(rest);
    out
}

fn pattern(source: &str) -> Option<Regex> {
    Regex::new(source).ok()
}

static SCRIPTS: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r#"(?is)<script\b(?:"[^"]*"|'[^']*'|[^>"'])*>(.*?)</script\s*>"#));
static TAGS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r#"(?is)<(?:link|script|img|source|video|audio|track|input|image|use|embed)\b(?:"[^"]*"|'[^']*'|[^>"'])*>"#,
    )
});
static ATTRIBUTES: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(r#"(?i)\s(?:src|href|poster|xlink:href)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>"']+))"#)
});
static STYLES: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r#"(?i)(?:url\(\s*|@import\s+)(?:"([^"]*)"|'([^']*)'|([^\s)"';]+))"#));
static COMPONENTS: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r#"(?i)\scomponent-from-global-scope\s*=\s*"([^"{}]+)""#));

fn value<'t>(captures: &regex::Captures<'t>) -> Option<regex::Match<'t>> {
    captures
        .get(1)
        .or_else(|| captures.get(2))
        .or_else(|| captures.get(3))
}

/// Where a page or a stylesheet names another file, and how it writes it.
fn references(text: &str, html: bool) -> Vec<Range<usize>> {
    // What a script writes is not markup: blank it, keeping every place where it was.
    let mut markup = text.as_bytes().to_vec();
    if html && let Some(scripts) = SCRIPTS.as_ref() {
        for body in scripts.captures_iter(text).filter_map(|found| found.get(1)) {
            markup[body.range()].fill(b' ');
        }
    }
    let markup = String::from_utf8(markup).unwrap_or_default();
    let mut found = Vec::new();
    if html && let (Some(tags), Some(attributes)) = (TAGS.as_ref(), ATTRIBUTES.as_ref()) {
        for tag in tags.find_iter(&markup) {
            for captures in attributes.captures_iter(tag.as_str()) {
                if let Some(at) = value(&captures) {
                    found.push(tag.start() + at.start()..tag.start() + at.end());
                }
            }
        }
    }
    if let Some(styles) = STYLES.as_ref() {
        for captures in styles.captures_iter(&markup) {
            if let Some(at) = value(&captures) {
                found.push(at.range());
            }
        }
    }
    found.sort_by_key(|range| range.start);
    found.dedup();
    found
}

/// What one reference asks for.
enum Named<'a> {
    /// Nothing outside the page itself: data, an anchor, a hole, the runtime.
    Nothing,
    /// A file among these, and what follows its name: a query or an anchor.
    File(String, &'a str),
    /// Something that can never be among them.
    Outside,
}

fn named<'a>(from: &str, value: &'a str, blobs: &BTreeMap<String, String>) -> Named<'a> {
    let value = value.trim();
    let lower = value.to_ascii_lowercase();
    if value.is_empty()
        || value.starts_with('#')
        || value.contains("{{")
        || ["data:", "blob:", "mailto:", "tel:", "javascript:", "about:"]
            .iter()
            .any(|scheme| lower.starts_with(scheme))
    {
        return Named::Nothing;
    }
    let end = value.find(['?', '#']).unwrap_or(value.len());
    let (path, after) = value.split_at(end);
    if let Some(id) = path.strip_prefix(BLOB) {
        return blobs
            .get(id)
            .map_or(Named::Outside, |to| Named::File(to.clone(), after));
    }
    if lower.starts_with("//") {
        return Named::Outside;
    }
    let decoded = percent_decode_str(path).decode_utf8_lossy();
    match join(folder_of(from), &decoded) {
        Some(to) if name_of(&to) == RUNTIME_NAME && folder_of(&to) == folder_of(from) => {
            Named::Nothing
        }
        Some(to) => Named::File(to, after),
        None => Named::Outside,
    }
}

fn kind(path: &str) -> Option<bool> {
    let extension = path.rsplit_once('.')?.1.to_ascii_lowercase();
    match extension.as_str() {
        "html" | "htm" => Some(true),
        "css" => Some(false),
        _ => None,
    }
}

/// What the screen at `page` asks for and does not get, from its own markup and the
/// stylesheets it loads. `has` says whether a file is there.
pub(crate) fn lacks(
    canvas: Option<&Canvas>,
    page: &str,
    has: &dyn Fn(&str) -> bool,
    read: &mut Reader<'_>,
) -> Lacks {
    let mut found = Lacks::default();
    let empty = BTreeMap::new();
    let blobs = canvas.map_or(&empty, |canvas| &canvas.blobs);
    let shown = |path: &str| canvas.map_or(path, |canvas| canvas.shown(path)).to_owned();
    if !has(page) {
        found.files.push(shown(page));
        return found;
    }
    let mut queue = vec![page.to_owned()];
    let mut seen: BTreeSet<String> = queue.iter().cloned().collect();
    let mut at = 0;
    while let Some(path) = queue.get(at).cloned() {
        at += 1;
        let Some(html) = kind(&path) else { continue };
        let Some(bytes) = read(&path) else { continue };
        let text = String::from_utf8_lossy(&bytes);
        if html && let Some(components) = COMPONENTS.as_ref() {
            for captures in components.captures_iter(&text) {
                let component = captures[1].trim().to_owned();
                if !found.components.contains(&component) {
                    found.components.push(component);
                }
            }
        }
        for range in references(&text, html) {
            let value = &text[range];
            let missing = match named(&path, value, blobs) {
                Named::Nothing => continue,
                Named::File(to, _) if has(&to) => {
                    if seen.insert(to.clone()) {
                        queue.push(to);
                    }
                    continue;
                }
                Named::File(to, _) if !value.starts_with(BLOB) => shown(&to),
                Named::File(..) | Named::Outside => value.to_owned(),
            };
            if !found.files.contains(&missing) {
                found.files.push(missing);
            }
        }
    }
    found
}

/// The canvas as the files of an ordinary Design: one page for each screen, what they
/// use beside them, ticketd's script and the list of screens.
pub(crate) struct Converted {
    /// Name, role and contents, the list of screens aside.
    pub files: Vec<(String, &'static str, Vec<u8>)>,
    pub list: Vec<u8>,
}

/// A plain name for `path` that no other file of the version took.
fn free_name(wanted: &str, taken: &mut HashSet<String>) -> String {
    let (stem, extension) = match wanted.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (wanted, String::new()),
    };
    let mut name = wanted.to_owned();
    let mut number = 1;
    while !taken.insert(name.to_lowercase()) {
        number += 1;
        name = format!("{stem}-{number}{extension}");
    }
    name
}

pub(crate) fn convert(
    canvas: &Canvas,
    has: &dyn Fn(&str) -> bool,
    read: &mut Reader<'_>,
    list_name: &str,
) -> Converted {
    let mut taken: HashSet<String> = [RUNTIME_NAME.to_owned(), list_name.to_lowercase()].into();
    // Every file that goes along, by its path, with its new name.
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    let mut queue = Vec::new();
    for board in canvas.boards() {
        let file = name_of(board);
        let stem = &file[..file.len() - SCREEN.len()];
        names.insert(
            board.clone(),
            free_name(&format!("{stem}.html"), &mut taken),
        );
        queue.push(board.clone());
    }
    let mut texts: BTreeMap<String, String> = BTreeMap::new();
    let mut at = 0;
    while let Some(path) = queue.get(at).cloned() {
        at += 1;
        let html = if canvas.is_board(&path) {
            Some(true)
        } else {
            kind(&path)
        };
        let extension = path.rsplit_once('.').map_or("", |(_, extension)| extension);
        if html.is_none() && !matches!(extension, "js" | "mjs" | "json" | "svg") {
            continue;
        }
        let bytes = match read(&path) {
            Some(bytes) => bytes,
            None => canvas.placeholder(&path),
        };
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        let mut more: Vec<String> = canvas
            .blobs
            .iter()
            .filter(|(id, _)| replace_blob(&text, id, "") != text)
            .map(|(_, to)| to.clone())
            .collect();
        if let Some(html) = html {
            for range in references(&text, html) {
                if let Named::File(to, _) = named(&path, &text[range], &canvas.blobs) {
                    more.push(to);
                }
            }
        }
        for to in more {
            if !names.contains_key(&to) && has(&to) {
                names.insert(to.clone(), free_name(name_of(&to), &mut taken));
                queue.push(to);
            }
        }
        texts.insert(path, text);
    }

    let files = names
        .iter()
        .filter_map(|(path, name)| {
            let bytes = match texts.get(path) {
                Some(text) => {
                    let mut text = match canvas.is_board(path).then_some(true).or(kind(path)) {
                        Some(html) => renamed(canvas, path, text, html, &names),
                        None => text.clone(),
                    };
                    for (id, to) in &canvas.blobs {
                        if let Some(name) = names.get(to) {
                            text = replace_blob(&text, id, name);
                        }
                    }
                    // Links from one screen to another.
                    if canvas.is_board(path) {
                        for board in canvas.boards() {
                            text = text.replace(
                                &format!("\"{}\"", name_of(board)),
                                &format!("\"{}\"", names[board]),
                            );
                        }
                    }
                    text.into_bytes()
                }
                None => match read(path) {
                    // As it is: a screen that is not UTF-8 is still the person's page.
                    Some(bytes) => bytes,
                    None if canvas.is_board(path) => canvas.placeholder(path),
                    None => return None,
                },
            };
            let role = if canvas.is_board(path) {
                "page"
            } else {
                "asset"
            };
            Some((name.clone(), role, bytes))
        })
        .chain([(
            RUNTIME_NAME.to_owned(),
            "script",
            RUNTIME.as_bytes().to_vec(),
        )])
        .collect();
    Converted {
        files,
        list: canvas.list(|board| names.get(board).cloned()),
    }
}

/// The text with each file it names called by its new name.
fn renamed(
    canvas: &Canvas,
    path: &str,
    text: &str,
    html: bool,
    names: &BTreeMap<String, String>,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for range in references(text, html) {
        if range.start < done {
            continue;
        }
        if let Named::File(to, after) = named(path, &text[range.clone()], &canvas.blobs)
            && let Some(name) = names.get(&to)
        {
            out.push_str(&text[done..range.start]);
            out.push_str(name);
            out.push_str(after);
            done = range.end;
        }
    }
    out.push_str(&text[done..]);
    out
}
