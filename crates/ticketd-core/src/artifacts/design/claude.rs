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
static SOURCE_SETS: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r#"(?i)\s(?:image)?srcset\s*=\s*(?:"([^"]*)"|'([^']*)')"#));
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
    if html && let (Some(tags), Some(sets)) = (TAGS.as_ref(), SOURCE_SETS.as_ref()) {
        for tag in tags.find_iter(&markup) {
            for captures in sets.captures_iter(tag.as_str()) {
                if let Some(at) = value(&captures) {
                    let from = tag.start() + at.start();
                    found.extend(
                        candidates(at.as_str())
                            .into_iter()
                            .map(|url| from + url.start..from + url.end),
                    );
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

/// Where each address of a `srcset` stands. One ends at a space, so that the commas of
/// a `data:` address are its own.
fn candidates(set: &str) -> Vec<Range<usize>> {
    let space = |c: char| c.is_ascii_whitespace();
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(start) = set[at..].find(|c: char| !space(c) && c != ',') {
        let start = at + start;
        let url = &set[start..];
        let url = &url[..url.find(space).unwrap_or(url.len())];
        let bare = url.trim_end_matches(',');
        found.push(start..start + bare.len());
        at = start + url.len();
        // What follows is its width or density, up to the next comma.
        if bare.len() == url.len() {
            at += set[at..].find(',').unwrap_or(set.len() - at);
        }
    }
    found
}

/// A path written in quotes, looked for no further than this.
const QUOTED_BYTES: usize = 512;

/// What stands in quotes in `text[within]`, up to its query or anchor: how a script
/// names a file. Every quote is tried, so an apostrophe in a comment hides nothing.
fn quoted(text: &str, within: Range<usize>) -> impl Iterator<Item = Range<usize>> {
    let bytes = text.as_bytes();
    within.filter_map(move |at| {
        let quote = bytes[at];
        if !matches!(quote, b'"' | b'\'' | b'`') {
            return None;
        }
        let from = at + 1;
        let length = bytes[from..]
            .iter()
            .take(QUOTED_BYTES)
            .position(|&b| b == quote || matches!(b, b'?' | b'#' | b'\n'))?;
        (length > 0 && bytes[from + length] != b'\n').then_some(from..from + length)
    })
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
    /// The new name of every screen's page, by its path among the files.
    pub names: BTreeMap<String, String>,
    /// The page that opens first: the first screen's.
    pub first: Option<String>,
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

/// The most files a Design's working copy holds, its script and list of screens aside.
const FILE_LIMIT: usize = 1_998;

/// The names a canvas's files are called by when they are its files no more.
struct Renaming<'a> {
    canvas: &'a Canvas,
    /// Every file that goes along, by its path, with its new name.
    names: BTreeMap<String, String>,
    taken: HashSet<String>,
    /// The paths of `names`, in the order they were taken.
    queue: Vec<String>,
}

impl Renaming<'_> {
    fn take(&mut self, path: &str, wanted: &str) {
        let usable = crate::attachments::valid_filename(wanted)
            && !wanted.chars().any(char::is_control)
            && self.queue.len() < FILE_LIMIT;
        if usable && !self.names.contains_key(path) {
            let name = free_name(wanted, &mut self.taken);
            self.names.insert(path.to_owned(), name);
            self.queue.push(path.to_owned());
        }
    }

    /// `Some(true)` for a page, `Some(false)` for a stylesheet.
    fn kind(&self, path: &str) -> Option<bool> {
        if self.canvas.is_board(path) {
            Some(true)
        } else {
            kind(path)
        }
    }

    /// Where `text`, the file at `path`, writes the name of another file, with the
    /// path of that file and what follows its name. `has` says whether one is there.
    fn mentions(
        &self,
        path: &str,
        text: &str,
        has: &dyn Fn(&str) -> bool,
    ) -> Vec<(Range<usize>, String, String)> {
        let mut found = Vec::new();
        let html = self.kind(path);
        if let Some(html) = html {
            for range in references(text, html) {
                if let Named::File(to, after) =
                    named(path, &text[range.clone()], &self.canvas.blobs)
                    && has(&to)
                {
                    found.push((range, to, after.to_owned()));
                }
            }
        }
        let extension = path.rsplit_once('.').map_or("", |(_, extension)| extension);
        // In a script any file may be named; in a page's own markup, another screen.
        let scripts: Vec<Range<usize>> = match html {
            Some(true) => SCRIPTS.as_ref().map_or_else(Vec::new, |scripts| {
                scripts.find_iter(text).map(|found| found.range()).collect()
            }),
            None if matches!(extension, "js" | "mjs" | "json") => {
                std::iter::once(0..text.len()).collect()
            }
            _ => Vec::new(),
        };
        let markup = (html == Some(true)).then_some(0..text.len());
        let in_scripts = scripts
            .iter()
            .flat_map(|within| quoted(text, within.clone()));
        let links = markup.into_iter().flat_map(|within| {
            quoted(text, within).filter(|range| {
                let written = &text[range.clone()];
                written.ends_with(SCREEN)
            })
        });
        for range in in_scripts.chain(links) {
            let overlaps = found
                .iter()
                .any(|(other, ..): &(Range<usize>, String, String)| {
                    other.start < range.end && range.start < other.end
                });
            if overlaps {
                continue;
            }
            let written = &text[range.clone()];
            let decoded = percent_decode_str(written).decode_utf8_lossy();
            let to = [folder_of(path), &self.canvas.folder]
                .into_iter()
                .filter_map(|from| join(from, &decoded))
                .find(|to| has(to) && !self.canvas.serves_runtime(to));
            if let Some(to) = to {
                found.push((range, to, String::new()));
            }
        }
        found.sort_by_key(|(range, ..)| range.start);
        found
    }

    /// The file at `path` with each file it names called by its new name.
    fn rewritten(&self, path: &str, text: &str, has: &dyn Fn(&str) -> bool) -> String {
        let mut out = String::with_capacity(text.len());
        let mut done = 0;
        for (range, to, after) in self.mentions(path, text, has) {
            let Some(name) = self.names.get(&to) else {
                continue;
            };
            if range.start < done {
                continue;
            }
            let written = &text[range.clone()];
            out.push_str(&text[done..range.start]);
            // A module is imported by a path that starts with a dot.
            if self.kind(path).is_none() && written.starts_with('.') {
                out.push_str("./");
            }
            out.push_str(name);
            out.push_str(&after);
            done = range.end;
        }
        out.push_str(&text[done..]);
        for (id, to) in &self.canvas.blobs {
            if let Some(name) = self.names.get(to) {
                out = replace_blob(&out, id, name);
            }
        }
        out
    }
}

/// `all` are the paths of every file there is; a file larger than `limit` stays behind.
pub(crate) fn convert(
    canvas: &Canvas,
    all: &[String],
    limit: u64,
    read: &mut Reader<'_>,
    list_name: &str,
) -> Converted {
    let there: HashSet<&str> = all.iter().map(String::as_str).collect();
    let has = |path: &str| there.contains(path);
    let mut renaming = Renaming {
        canvas,
        names: BTreeMap::new(),
        taken: [RUNTIME_NAME.to_owned(), list_name.to_lowercase()].into(),
        queue: Vec::new(),
    };
    for board in canvas.boards() {
        let file = name_of(board);
        let stem = &file[..file.len() - SCREEN.len()];
        renaming.take(board, &format!("{stem}.html"));
    }
    // The canvas's own descriptions and Claude Design's script are not the Design's.
    let mut rest = all.iter().filter(|path| {
        path.strip_prefix(&canvas.folder).is_some_and(|within| {
            !matches!(within, CANVAS | ASSETS | RUNTIME_NAME) && !canvas.serves_runtime(path)
        })
    });
    let mut texts: BTreeMap<String, String> = BTreeMap::new();
    let mut at = 0;
    loop {
        // What is named comes first; then everything else under the canvas, one by one.
        let Some(path) = renaming.queue.get(at).cloned() else {
            let Some(next) = rest.find(|path| !renaming.names.contains_key(*path)) else {
                break;
            };
            renaming.take(next, name_of(next));
            continue;
        };
        at += 1;
        let extension = path.rsplit_once('.').map_or("", |(_, extension)| extension);
        if renaming.kind(&path).is_none() && !matches!(extension, "js" | "mjs" | "json" | "svg") {
            continue;
        }
        let bytes = match read(&path) {
            Some(bytes) => bytes,
            None => canvas.placeholder(&path),
        };
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        let blobs = canvas
            .blobs
            .iter()
            .filter(|(id, _)| replace_blob(&text, id, "") != text)
            .map(|(_, to)| to.clone())
            .filter(|to| has(to));
        let mentioned = renaming.mentions(&path, &text, &has);
        let more: Vec<String> = blobs
            .chain(mentioned.into_iter().map(|(_, to, _)| to))
            .collect();
        for to in more {
            renaming.take(&to, name_of(&to));
        }
        texts.insert(path, text);
    }

    let names: BTreeMap<String, String> = canvas
        .boards()
        .iter()
        .filter_map(|board| Some((board.clone(), renaming.names.get(board)?.clone())))
        .collect();
    let first = canvas.boards().first().and_then(|board| names.get(board));
    let first = first.cloned();
    let files = renaming
        .names
        .iter()
        .filter_map(|(path, name)| {
            let board = canvas.is_board(path);
            let bytes = match texts.get(path) {
                Some(text) => renaming.rewritten(path, text, &has).into_bytes(),
                None => match read(path) {
                    // As it is: a screen that is not UTF-8 is still the person's page.
                    Some(bytes) if board || bytes.len() as u64 <= limit => bytes,
                    None if board => canvas.placeholder(path),
                    _ => return None,
                },
            };
            let role = if board { "page" } else { "asset" };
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
        names,
        first,
    }
}
