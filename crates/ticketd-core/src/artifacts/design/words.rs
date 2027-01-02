//! Changing a few words of a page by hand. The page is never written back from a parsed
//! tree: it is read for where each thing stands, and only the bytes of the words are
//! replaced. Words are changed only when they stand exactly once in the text of the
//! file and the place the live page showed them leads there.

use std::ops::Range;

/// Why words of a page cannot be changed in place.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WordsRefused {
    // The file is not UTF-8 text.
    NotText,
    // The file does not hold these words as one piece of text.
    NotFound,
    // They stand in the file more than once.
    Repeated,
    // The part the person pointed at is not certainly the one that holds them.
    Elsewhere,
}

/// The bytes of `words` in `page`. With an `address`, which is the selector the live
/// page gave (`body > div:nth-of-type(2) > button:nth-of-type(1)`, or from an ID), it
/// must lead to the element that holds them.
pub(crate) fn find_words(
    page: &[u8],
    words: &str,
    address: Option<&str>,
) -> Result<Range<usize>, WordsRefused> {
    let text = std::str::from_utf8(page).map_err(|_| WordsRefused::NotText)?;
    let read = Page::read(text);
    if read.other_encoding {
        return Err(WordsRefused::NotText);
    }
    let wanted = collapsed(words);
    if wanted.is_empty() {
        return Err(WordsRefused::NotFound);
    }
    let mut standing = read
        .runs
        .iter()
        .filter(|run| decoded(&text[run.at.clone()]).is_some_and(|run| collapsed(&run) == wanted));
    let run = standing.next().ok_or(WordsRefused::NotFound)?;
    if standing.next().is_some() {
        return Err(WordsRefused::Repeated);
    }
    if let Some(address) = address
        && (read.unsure_from.is_some_and(|from| from < run.at.start)
            || read.element(address) != Some(run.parent))
    {
        return Err(WordsRefused::Elsewhere);
    }
    let whole = &text[run.at.clone()];
    let start = run.at.start + whole.len() - whole.trim_start_matches(space).len();
    Ok(start..start + whole.trim_matches(space).len())
}

/// Where `words` stand exactly once in `page`, as a selector the live page would give.
pub(crate) fn address_of(page: &[u8], words: &str) -> Option<String> {
    let at = find_words(page, words, None).ok()?;
    let read = Page::read(std::str::from_utf8(page).ok()?);
    let run = read.runs.iter().find(|run| run.at.contains(&at.start))?;
    Some(read.selector(run.parent))
}

/// The one text of the element at `address`.
pub(crate) fn words_at(page: &[u8], address: &str) -> Option<String> {
    let text = std::str::from_utf8(page).ok()?;
    let read = Page::read(text);
    let element = read.element(address)?;
    let mut texts = read
        .runs
        .iter()
        .filter(|run| run.parent == element)
        .filter_map(|run| decoded(&text[run.at.clone()]))
        .map(|run| collapsed(&run))
        .filter(|run| !run.is_empty());
    let found = texts.next()?;
    texts.next().is_none().then_some(found)
}

/// `page` with the bytes `at` replaced by `words` as text of HTML.
pub(crate) fn with_words(page: &[u8], at: Range<usize>, words: &str) -> Vec<u8> {
    let words = words
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    [&page[..at.start], words.as_bytes(), &page[at.end..]].concat()
}

/// The space HTML collapses. A no-break space is a letter here.
fn space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c')
}

pub(super) fn collapsed(text: &str) -> String {
    text.split(space)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The text a browser shows for `source`; `None` when a reference in it is not one this
/// can be sure of.
fn decoded(source: &str) -> Option<String> {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let body = &rest[1..];
        let end = body
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '#'))
            .unwrap_or(body.len());
        let name = &body[..end];
        if name.is_empty() {
            out.push('&');
            rest = body;
            continue;
        }
        if body.as_bytes().get(end) != Some(&b';') {
            return None;
        }
        out.push_str(&reference(name)?);
        rest = &body[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

fn reference(name: &str) -> Option<String> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse().ok()?,
        };
        // A browser reads 128 to 159 as another alphabet.
        return char::from_u32(code)
            .filter(|c| *c != '\0' && !('\u{80}'..='\u{9f}').contains(c))
            .map(String::from);
    }
    // The Markdown reader holds HTML's table of names.
    let written = format!("&{name};");
    let read: String = pulldown_cmark::Parser::new(&written)
        .filter_map(|event| match event {
            pulldown_cmark::Event::Text(text) => Some(text.into_string()),
            _ => None,
        })
        .collect();
    (read != written).then_some(read)
}

/// One piece of text between two tags.
struct Run {
    at: Range<usize>,
    parent: usize,
}

struct Element {
    name: String,
    id: Option<String>,
    parent: usize,
}

/// The body of a page as far as its text goes. Element 0 is the body itself.
pub(super) struct Page {
    elements: Vec<Element>,
    runs: Vec<Run>,
    /// From here on, the browser may have built another tree than the tags say.
    unsure_from: Option<usize>,
    pub(super) other_encoding: bool,
    /// The contents of each `<style>`, and whether it only holds for some media.
    pub(super) styles: Vec<(Range<usize>, bool)>,
    pub(super) style_attributes: Vec<String>,
}

const VOID: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "keygen", "link", "meta", "param",
    "source", "track",
];
/// Elements whose contents are not text of the page.
const RAW: [&str; 8] = [
    "script", "style", "textarea", "title", "noscript", "xmp", "iframe", "noembed",
];
/// A start tag of these ends an open paragraph.
const ENDS_PARAGRAPH: [&str; 29] = [
    "address",
    "article",
    "aside",
    "blockquote",
    "details",
    "dialog",
    "div",
    "dl",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "main",
    "menu",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "ul",
];
/// Elements a page may leave without an end tag.
const MAY_STAY_OPEN: [&str; 10] = [
    "p", "li", "dt", "dd", "tr", "td", "th", "tbody", "option", "optgroup",
];

struct Tag<'a> {
    name: String,
    closing: bool,
    self_closing: bool,
    attributes: Vec<(String, &'a str)>,
    end: usize,
}

/// The tag that starts at `from`, which is a `<`.
fn tag(text: &str, from: usize) -> Option<Tag<'_>> {
    let bytes = text.as_bytes();
    let closing = bytes.get(from + 1) == Some(&b'/');
    let mut at = from + 1 + usize::from(closing);
    if !bytes.get(at)?.is_ascii_alphabetic() {
        return None;
    }
    let name_at = at;
    let ends_name = |b: u8| b.is_ascii_whitespace() || b == b'/' || b == b'>';
    while bytes.get(at).is_some_and(|b| !ends_name(*b)) {
        at += 1;
    }
    let name = text[name_at..at].to_ascii_lowercase();
    let mut attributes = Vec::new();
    let mut self_closing = false;
    loop {
        while bytes.get(at).is_some_and(|b| b.is_ascii_whitespace()) {
            at += 1;
        }
        match bytes.get(at) {
            None => break,
            Some(b'>') => {
                at += 1;
                break;
            }
            Some(b'/') => {
                at += 1;
                self_closing = bytes.get(at) == Some(&b'>');
                continue;
            }
            Some(_) => {}
        }
        let key_at = at;
        at += 1;
        while bytes.get(at).is_some_and(|b| !ends_name(*b) && *b != b'=') {
            at += 1;
        }
        let key = text.get(key_at..at)?.to_ascii_lowercase();
        while bytes.get(at).is_some_and(|b| b.is_ascii_whitespace()) {
            at += 1;
        }
        let mut value = "";
        if bytes.get(at) == Some(&b'=') {
            at += 1;
            while bytes.get(at).is_some_and(|b| b.is_ascii_whitespace()) {
                at += 1;
            }
            match bytes.get(at) {
                Some(quote @ (b'"' | b'\'')) => {
                    let start = at + 1;
                    let length = bytes[start..].iter().position(|b| b == quote);
                    let stop = length.map_or(bytes.len(), |length| start + length);
                    value = &text[start..stop];
                    at = (stop + 1).min(bytes.len());
                }
                _ => {
                    let start = at;
                    while bytes
                        .get(at)
                        .is_some_and(|b| !b.is_ascii_whitespace() && *b != b'>')
                    {
                        at += 1;
                    }
                    value = &text[start..at];
                }
            }
        }
        attributes.push((key, value));
    }
    Some(Tag {
        name,
        closing,
        self_closing,
        attributes,
        end: at,
    })
}

/// Where the end tag of a raw element starts.
fn raw_end(text: &str, from: usize, name: &str) -> usize {
    let bytes = text.as_bytes();
    let mut at = from;
    while let Some(found) = text[at..].find("</") {
        at += found;
        let after = at + 2 + name.len();
        if bytes
            .get(at + 2..after)
            .is_some_and(|b| b.eq_ignore_ascii_case(name.as_bytes()))
        {
            return at;
        }
        at += 2;
    }
    text.len()
}

fn past(text: &str, from: usize, end: &str) -> usize {
    text[from..]
        .find(end)
        .map_or(text.len(), |at| from + at + end.len())
}

impl Page {
    pub(super) fn read(text: &str) -> Page {
        let mut page = Page {
            elements: vec![Element {
                name: "body".into(),
                id: None,
                parent: 0,
            }],
            runs: Vec::new(),
            unsure_from: None,
            other_encoding: false,
            styles: Vec::new(),
            style_attributes: Vec::new(),
        };
        let mut open: Vec<usize> = Vec::new();
        // Inside a template, which holds no text of the page.
        let mut templates = 0usize;
        // Inside a drawing or a formula, where `<a/>` closes itself.
        let mut foreign = 0usize;
        let mut text_from = 0;
        let mut at = 0;
        while let Some(found) = text[at..].find('<') {
            let start = at + found;
            let rest = &text[start..];
            let (end, read) = if rest.starts_with("<!--") {
                (past(text, start + 2, "-->"), None)
            } else if rest.starts_with("<![CDATA[") {
                (past(text, start, "]]>"), None)
            } else if rest.starts_with("<!") || rest.starts_with("<?") {
                (past(text, start, ">"), None)
            } else if let Some(read) = tag(text, start) {
                (read.end, Some(read))
            } else {
                // A `<` that starts nothing is a letter of the text.
                at = start + 1;
                continue;
            };
            if templates == 0 && start > text_from {
                page.runs.push(Run {
                    at: text_from..start,
                    parent: open.last().copied().unwrap_or(0),
                });
            }
            at = end;
            text_from = end;
            let Some(read) = read else { continue };
            let name = read.name.as_str();
            if matches!(name, "html" | "head" | "body") {
                continue;
            }
            if read.closing {
                if name == "template" {
                    templates = templates.saturating_sub(1);
                }
                if matches!(name, "svg" | "math") {
                    foreign = foreign.saturating_sub(1);
                }
                page.close(&mut open, name, start);
                continue;
            }
            page.note_encoding(&read);
            let attribute = |wanted: &str| {
                let mut all = read.attributes.iter();
                all.find(|(key, _)| key == wanted).map(|(_, value)| *value)
            };
            if templates == 0
                && let Some(style) = attribute("style")
            {
                page.style_attributes.push(style.to_owned());
            }
            page.close_implied(&mut open, name);
            let parent = open.last().copied().unwrap_or(0);
            page.elements.push(Element {
                name: name.into(),
                id: read
                    .attributes
                    .iter()
                    .find(|(key, _)| key == "id")
                    .map(|(_, value)| (*value).into()),
                parent,
            });
            if RAW.contains(&name) && foreign == 0 {
                let stop = raw_end(text, end, name);
                if name == "style" && templates == 0 {
                    let conditional = attribute("media")
                        .is_some_and(|media| !matches!(media.trim(), "" | "all" | "screen"));
                    page.styles.push((end..stop, conditional));
                }
                at = tag(text, stop).map_or(text.len(), |tag| tag.end);
                text_from = at;
                continue;
            }
            if VOID.contains(&name) || name == "wbr" || (foreign > 0 && read.self_closing) {
                continue;
            }
            if matches!(name, "svg" | "math") {
                if read.self_closing {
                    continue;
                }
                foreign += 1;
            }
            if name == "template" {
                templates += 1;
            }
            open.push(page.elements.len() - 1);
        }
        if templates == 0 && text.len() > text_from {
            page.runs.push(Run {
                at: text_from..text.len(),
                parent: open.last().copied().unwrap_or(0),
            });
        }
        page
    }

    fn name_of(&self, element: Option<&usize>) -> &str {
        element.map_or("", |element| &self.elements[*element].name)
    }

    /// The end tags a browser adds before a start tag.
    fn close_implied(&mut self, open: &mut Vec<usize>, name: &str) {
        let ends: &[&str] = match name {
            "li" => &["p", "li"],
            "dt" | "dd" => &["p", "dt", "dd"],
            "tr" => &["td", "th", "tr"],
            "td" | "th" => &["td", "th"],
            "thead" | "tbody" | "tfoot" => &["td", "th", "tr", "thead", "tbody"],
            "option" => &["option"],
            "optgroup" => &["option", "optgroup"],
            _ if ENDS_PARAGRAPH.contains(&name) => &["p"],
            _ => &[],
        };
        while ends.contains(&self.name_of(open.last())) {
            open.pop();
        }
        if name == "tr" && self.name_of(open.last()) == "table" {
            self.elements.push(Element {
                name: "tbody".into(),
                id: None,
                parent: open.last().copied().unwrap_or(0),
            });
            open.push(self.elements.len() - 1);
        }
    }

    fn close(&mut self, open: &mut Vec<usize>, name: &str, at: usize) {
        let found = open.iter().rposition(|e| self.elements[*e].name == name);
        let sure = found.is_some_and(|found| {
            open[found + 1..]
                .iter()
                .all(|e| MAY_STAY_OPEN.contains(&self.elements[*e].name.as_str()))
        });
        if let Some(found) = found {
            open.truncate(found);
        }
        // A void element has no end tag to miss.
        if !sure && !VOID.contains(&name) {
            self.unsure_from.get_or_insert(at);
        }
    }

    fn note_encoding(&mut self, tag: &Tag<'_>) {
        if tag.name != "meta" {
            return;
        }
        for (key, value) in &tag.attributes {
            let value = value.to_ascii_lowercase();
            let declared = match key.as_str() {
                "charset" => Some(value.as_str()),
                "content" => value.split_once("charset=").map(|(_, charset)| charset),
                _ => None,
            };
            if declared.is_some_and(|d| !matches!(d.trim(), "utf-8" | "utf8" | "us-ascii")) {
                self.other_encoding = true;
            }
        }
    }

    /// The inverse of `element`.
    fn selector(&self, mut element: usize) -> String {
        let mut steps = Vec::new();
        while element != 0 {
            let Element { name, parent, .. } = &self.elements[element];
            let name = live(name);
            let place = (1..=element)
                .filter(|e| {
                    let e = &self.elements[*e];
                    e.parent == *parent && live(&e.name) == name
                })
                .count();
            steps.push(format!("{name}:nth-of-type({place})"));
            element = *parent;
        }
        steps.push("body".into());
        steps.reverse();
        steps.join(" > ")
    }

    /// The element a selector of the live page names.
    fn element(&self, address: &str) -> Option<usize> {
        let mut steps = address.split(" > ");
        let first = steps.next()?;
        let mut element = match first.strip_prefix('#') {
            Some(id) => {
                let mut named = (0..self.elements.len())
                    .filter(|e| self.elements[*e].id.as_deref() == Some(id));
                let found = named.next()?;
                named.next().is_none().then_some(found)?
            }
            None => (first == "body").then_some(0)?,
        };
        for step in steps {
            let (name, place) = step.strip_suffix(')')?.split_once(":nth-of-type(")?;
            let place: usize = place.parse().ok()?;
            element = (1..self.elements.len())
                .filter(|e| {
                    let e = &self.elements[*e];
                    e.parent == element && live(&e.name).eq_ignore_ascii_case(name)
                })
                .nth(place.checked_sub(1)?)?;
        }
        Some(element)
    }
}

/// What the live page calls an element: ticketd's script puts a `div` in the place of a
/// canvas's `x-dc` (`claude/dc-runtime.js`).
fn live(name: &str) -> &str {
    if name == "x-dc" { "div" } else { name }
}

#[cfg(test)]
mod tests;
