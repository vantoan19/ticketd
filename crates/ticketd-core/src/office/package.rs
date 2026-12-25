//! The zip package of an Office file, and its XML, both bounded.

use std::{
    collections::HashMap,
    io::{Cursor, Read},
};

use quick_xml::{Reader, escape::unescape, events::Event};

use super::Unreadable;

const ENTRIES: usize = 5_000;
/// One XML part, uncompressed.
pub(super) const PART_BYTES: u64 = 32 * 1024 * 1024;
/// Everything read from one file, uncompressed: the guard against a zip bomb.
const TOTAL_BYTES: u64 = 128 * 1024 * 1024;
const DEPTH: usize = 64;
const NODES: usize = 400_000;

pub(super) const DAMAGED: Unreadable =
    Unreadable("This file is damaged, password protected or not the format its name says.");
pub(super) const TOO_LARGE: Unreadable = Unreadable("This file is too large to show here.");

pub(super) struct Package {
    archive: zip::ZipArchive<Cursor<Vec<u8>>>,
    read: u64,
}

impl Package {
    pub(super) fn open(bytes: Vec<u8>) -> Result<Self, Unreadable> {
        let archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| DAMAGED)?;
        if archive.len() > ENTRIES {
            return Err(TOO_LARGE);
        }
        Ok(Self { archive, read: 0 })
    }

    /// One part by its name in the package; `None` when the package has no such part.
    pub(super) fn part(&mut self, name: &str, limit: u64) -> Result<Option<Vec<u8>>, Unreadable> {
        let entry = match self.archive.by_name(name) {
            Ok(entry) => entry,
            Err(zip::result::ZipError::FileNotFound) => return Ok(None),
            Err(_) => return Err(DAMAGED),
        };
        let mut bytes = Vec::new();
        entry
            .take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| DAMAGED)?;
        self.read += bytes.len() as u64;
        if bytes.len() as u64 > limit || self.read > TOTAL_BYTES {
            return Err(TOO_LARGE);
        }
        Ok(Some(bytes))
    }

    pub(super) fn xml(&mut self, name: &str) -> Result<Option<Node>, Unreadable> {
        self.part(name, PART_BYTES)?
            .map(|bytes| parse(&bytes))
            .transpose()
    }

    /// The relationships of a part, by ID, as names inside the package. External targets
    /// are left out: nothing outside the file is ever read.
    pub(super) fn relationships(
        &mut self,
        part: &str,
    ) -> Result<HashMap<String, Relationship>, Unreadable> {
        let (folder, file) = part.rsplit_once('/').unwrap_or(("", part));
        let name = if folder.is_empty() {
            format!("_rels/{file}.rels")
        } else {
            format!("{folder}/_rels/{file}.rels")
        };
        let Some(root) = self.xml(&name)? else {
            return Ok(HashMap::new());
        };
        Ok(root
            .children
            .iter()
            .filter(|node| node.attr("TargetMode") != Some("External"))
            .filter_map(|node| {
                Some((
                    node.attr("Id")?.to_owned(),
                    Relationship {
                        kind: node.attr("Type")?.rsplit('/').next()?.to_owned(),
                        target: resolve(folder, node.attr("Target")?)?,
                    },
                ))
            })
            .collect())
    }
}

pub(super) struct Relationship {
    /// The last segment of the type, such as `slide` or `image`.
    pub kind: String,
    pub target: String,
}

/// A relationship target as a package name; `None` when it climbs out of the package.
fn resolve(folder: &str, target: &str) -> Option<String> {
    let mut parts: Vec<&str> = if target.starts_with('/') {
        Vec::new()
    } else {
        folder.split('/').filter(|part| !part.is_empty()).collect()
    };
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// One XML element. Names are local: every namespace here is the format's own.
#[derive(Debug, Default, Clone)]
pub(super) struct Node {
    pub name: String,
    attributes: Vec<(String, String)>,
    pub children: Vec<Node>,
    pub text: String,
}

impl Node {
    pub(super) fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            ..Self::default()
        }
    }

    /// An attribute without a namespace prefix.
    pub(super) fn attr(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// A relationship attribute such as `r:id` or `r:embed`, whatever the prefix.
    pub(super) fn rel(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| {
                key.split_once(':')
                    .is_some_and(|(prefix, local)| prefix != "xmlns" && local == name)
            })
            .map(|(_, value)| value.as_str())
    }

    pub(super) fn number(&self, name: &str) -> Option<f64> {
        self.attr(name)?
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
    }

    pub(super) fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|child| child.name == name)
    }

    pub(super) fn path(&self, names: &[&str]) -> Option<&Node> {
        names.iter().try_fold(self, |node, name| node.child(name))
    }

    pub(super) fn set(&mut self, name: &str, value: &str) {
        self.attributes.push((name.to_owned(), value.to_owned()));
    }

    pub(super) fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.children.iter().filter(move |child| child.name == name)
    }
}

/// Events of one XML part, with the five predefined entities and character references
/// resolved. A document type declaration or any other entity makes the file unreadable.
pub(super) enum Item {
    Open { node: Node, empty: bool },
    Text(String),
    Close,
}

pub(super) fn walk(
    bytes: &[u8],
    mut visit: impl FnMut(Item) -> Result<(), Unreadable>,
) -> Result<(), Unreadable> {
    let text = std::str::from_utf8(bytes).map_err(|_| DAMAGED)?;
    let mut reader = Reader::from_str(text.trim_start_matches('\u{feff}'));
    let mut depth = 0_usize;
    loop {
        match reader.read_event().map_err(|_| DAMAGED)? {
            Event::Start(start) => {
                depth += 1;
                if depth > DEPTH {
                    return Err(TOO_LARGE);
                }
                let mut node = Node {
                    name: start.local_name().into_inner().to_owned(),
                    ..Node::default()
                };
                for attribute in start.attributes() {
                    let attribute = attribute.map_err(|_| DAMAGED)?;
                    node.attributes.push((
                        attribute.key.into_inner().to_owned(),
                        unescape(&attribute.value)
                            .map_err(|_| DAMAGED)?
                            .into_owned(),
                    ));
                }
                visit(Item::Open { node, empty: false })?;
            }
            Event::Empty(empty) => {
                let mut node = Node {
                    name: empty.local_name().into_inner().to_owned(),
                    ..Node::default()
                };
                for attribute in empty.attributes() {
                    let attribute = attribute.map_err(|_| DAMAGED)?;
                    node.attributes.push((
                        attribute.key.into_inner().to_owned(),
                        unescape(&attribute.value)
                            .map_err(|_| DAMAGED)?
                            .into_owned(),
                    ));
                }
                visit(Item::Open { node, empty: true })?;
            }
            Event::Text(text) => visit(Item::Text(text.xml10_content().into_owned()))?,
            Event::CData(data) => visit(Item::Text(data.xml10_content().into_owned()))?,
            Event::GeneralRef(reference) => {
                let character = match reference.resolve_char_ref().map_err(|_| DAMAGED)? {
                    Some(character) => character,
                    None => match &*reference {
                        "amp" => '&',
                        "lt" => '<',
                        "gt" => '>',
                        "quot" => '"',
                        "apos" => '\'',
                        _ => return Err(DAMAGED),
                    },
                };
                visit(Item::Text(character.to_string()))?;
            }
            Event::End(_) => {
                depth = depth.checked_sub(1).ok_or(DAMAGED)?;
                visit(Item::Close)?;
            }
            Event::DocType(_) => return Err(DAMAGED),
            Event::Eof => break,
            _ => {}
        }
    }
    if depth == 0 { Ok(()) } else { Err(DAMAGED) }
}

/// One XML part as a tree.
pub(super) fn parse(bytes: &[u8]) -> Result<Node, Unreadable> {
    let mut stack: Vec<Node> = Vec::new();
    let mut root = None;
    let mut count = 0_usize;
    walk(bytes, |item| {
        match item {
            Item::Open { node, empty } => {
                count += 1;
                if count > NODES {
                    return Err(TOO_LARGE);
                }
                if !empty {
                    stack.push(node);
                } else if let Some(parent) = stack.last_mut() {
                    parent.children.push(node);
                } else {
                    root = Some(node);
                }
            }
            Item::Text(text) => {
                if let Some(node) = stack.last_mut() {
                    node.text.push_str(&text);
                }
            }
            Item::Close => {
                let node = stack.pop().ok_or(DAMAGED)?;
                match stack.last_mut() {
                    Some(parent) => parent.children.push(node),
                    None => root = Some(node),
                }
            }
        }
        Ok(())
    })?;
    root.ok_or(DAMAGED)
}
