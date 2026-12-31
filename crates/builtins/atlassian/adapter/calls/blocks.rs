//! Finds a page's blocks in the HTML Atlassian returns. Each block carries its own ID.

use std::ops::Range;

/// Elements that never have a closing tag.
const VOID: &[&str] = &[
    "area", "br", "col", "embed", "hr", "img", "input", "source", "track", "wbr",
];

const ID_MARK: &str = " data-local-id=\"";

struct Element<'a> {
    name: &'a str,
    /// The opening tag, then the whole element.
    tag: Range<usize>,
    span: Range<usize>,
}

/// Every element of well-formed HTML. Anything unclosed or crossed gives nothing.
fn elements(html: &str) -> Option<Vec<Element<'_>>> {
    let mut found = Vec::new();
    let mut open: Vec<(&str, Range<usize>)> = Vec::new();
    let mut at = 0;
    while let Some(next) = html[at..].find('<') {
        let start = at + next;
        if html[start..].starts_with("<!--") {
            at = start + html[start..].find("-->")? + 3;
            continue;
        }
        let mut quote = None;
        let end = html[start..].char_indices().find_map(|(index, char)| {
            match (quote, char) {
                (Some(mark), _) if mark == char => quote = None,
                (None, '"' | '\'') => quote = Some(char),
                (None, '>') => return Some(start + index + 1),
                _ => {}
            }
            None
        })?;
        let tag = &html[start + 1..end - 1];
        let name = |tag: &'_ str| {
            tag.find(|char: char| char.is_whitespace() || char == '/')
                .unwrap_or(tag.len())
        };
        if let Some(closed) = tag.strip_prefix('/') {
            let (name, tag) = open.pop()?;
            if name != closed.trim_end() {
                return None;
            }
            let span = tag.start..end;
            found.push(Element { name, tag, span });
        } else {
            let name = &tag[..name(tag)];
            if name.is_empty() {
                return None;
            }
            if VOID.contains(&name) || tag.ends_with('/') {
                let span = start..end;
                found.push(Element {
                    name,
                    tag: span.clone(),
                    span,
                });
            } else {
                open.push((name, start..end));
            }
        }
        at = end;
    }
    open.is_empty().then_some(found)
}

pub(super) struct Page<'a> {
    html: &'a str,
    elements: Vec<Element<'a>>,
}

impl<'a> Page<'a> {
    pub(super) fn new(html: &'a str) -> Option<Self> {
        let elements = elements(html)?;
        Some(Self { html, elements })
    }

    /// Where the one block with this ID stands.
    pub(super) fn block(&self, id: &str) -> Option<Range<usize>> {
        let mark = format!("{ID_MARK}{id}\"");
        let mut matches = self
            .elements
            .iter()
            .filter(|element| self.html[element.tag.clone()].contains(&mark));
        let block = matches.next()?;
        matches.next().is_none().then(|| block.span.clone())
    }

    /// The text of the closest heading before this position.
    pub(super) fn heading_above(&self, position: usize) -> Option<String> {
        self.elements
            .iter()
            .filter(|element| {
                element.span.end <= position
                    && matches!(element.name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
            })
            .max_by_key(|element| element.span.end)
            .map(|element| text(&self.html[element.span.clone()]))
            .filter(|text| !text.is_empty())
    }
}

/// How the approval shows one block before and after. Both sides lose the block IDs,
/// and the tag around them when it stays the same.
pub(super) fn shown(before: &str, after: &str) -> (String, String) {
    let (before, after) = (without_ids(before), without_ids(after));
    let (old, new) = match (inside(&before), inside(&after)) {
        (Some((old_tag, old)), Some((new_tag, new))) if old_tag == new_tag => (old, new),
        (Some((_, old)), None) if after.is_empty() => (old, ""),
        _ => (before.as_str(), after.as_str()),
    };
    // Words without any markup read better without their escapes.
    if [old, new]
        .iter()
        .any(|html| ["<", "&lt;", "&gt;"].iter().any(|mark| html.contains(mark)))
    {
        (old.to_owned(), new.to_owned())
    } else {
        (unescape(old), unescape(new))
    }
}

/// The opening tag and content of HTML that is one element.
fn inside(html: &str) -> Option<(&str, &str)> {
    let elements = elements(html)?;
    let whole = elements
        .iter()
        .find(|element| element.span == (0..html.len()) && element.tag != element.span)?;
    let end = html.rfind("</")?;
    Some((&html[whole.tag.clone()], &html[whole.tag.end..end]))
}

/// Removes real block IDs from tags only, so nothing written to look like one is hidden.
fn without_ids(html: &str) -> String {
    let Some(mut elements) = elements(html) else {
        return html.to_owned();
    };
    elements.sort_by_key(|element| element.tag.start);
    let mut kept = String::with_capacity(html.len());
    let mut at = 0;
    for Element { tag, .. } in elements {
        let Some((before, rest)) = html[tag.clone()].split_once(ID_MARK) else {
            continue;
        };
        let Some((id, _)) = rest.split_once('"') else {
            continue;
        };
        if id.len() > 64 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            continue;
        }
        let start = tag.start + before.len();
        kept.push_str(&html[at..start]);
        at = start + ID_MARK.len() + id.len() + 1;
    }
    kept + &html[at..]
}

fn text(html: &str) -> String {
    let mut text = String::new();
    for part in html.split('<').skip(1) {
        text.push_str(part.split_once('>').map_or("", |(_, text)| text));
    }
    unescape(text.trim())
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const HTML: &str = concat!(
        r#"<h1 data-local-id="h">Plan &amp; dates</h1>"#,
        r#"<div data-local-id="panel" data-type="panel-info"><p data-local-id="a">Ship <strong>focus</strong> first.</p></div>"#,
        r#"<hr data-local-id="line"><p data-local-id="b" title="1 > 0">We&#39;ll release in June.</p>"#,
    );

    #[test]
    fn a_block_is_found_with_everything_inside_it() {
        let page = Page::new(HTML).unwrap();
        let block = |id| page.block(id).map(|span| &HTML[span]);
        assert_eq!(
            block("a"),
            Some(r#"<p data-local-id="a">Ship <strong>focus</strong> first.</p>"#)
        );
        assert!(block("panel").unwrap().ends_with("first.</p></div>"));
        assert_eq!(block("line"), Some(r#"<hr data-local-id="line">"#));
        assert!(block("b").unwrap().ends_with("June.</p>"));
        assert_eq!(block("missing"), None);
        assert_eq!(
            page.heading_above(page.block("b").unwrap().start),
            Some("Plan & dates".into())
        );
        assert_eq!(page.heading_above(0), None);
    }

    #[test]
    fn unclear_html_gives_no_block() {
        for html in [
            "<p>One",
            "<p><em>One</p></em>",
            "</p>",
            "<p data-x=\"1>One</p>",
        ] {
            assert!(Page::new(html).is_none(), "{html}");
        }
        let twice = r#"<p data-local-id="a">1</p><p data-local-id="a">2</p>"#;
        assert!(Page::new(twice).unwrap().block("a").is_none());
    }

    #[test]
    fn an_approval_shows_words_before_markup() {
        let shown = |before, after| {
            let (before, after) = super::shown(before, after);
            [before, after]
        };
        let june = r#"<p data-local-id="b">We&#39;ll release in June.</p>"#;
        assert_eq!(
            shown(june, "<p>We'll release in July.</p>"),
            ["We'll release in June.", "We'll release in July."]
        );
        assert_eq!(shown(june, ""), ["We'll release in June.", ""]);
        assert_eq!(
            shown(june, "<h2>Release</h2>"),
            ["<p>We&#39;ll release in June.</p>", "<h2>Release</h2>"]
        );
        // Words written like an ID must not disappear from the approval.
        assert_eq!(
            shown("<p>a</p>", r#"<p>a data-local-id="hidden"</p>"#)[1],
            r#"a data-local-id="hidden""#
        );
        assert!(
            shown("<p>a</p>", r#"<p data-local-id="hidden words">a</p>"#)[1]
                .contains("hidden words")
        );
        // Typed angle brackets must not look like markup, nor differ from the other side.
        assert_eq!(
            shown("<p>Q&amp;A</p>", "<p>Q&amp;A &lt;new&gt;</p>"),
            ["Q&amp;A", "Q&amp;A &lt;new&gt;"]
        );
    }
}
