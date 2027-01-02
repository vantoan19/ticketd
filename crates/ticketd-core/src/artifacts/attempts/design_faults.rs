//! What is wrong with a drawn page of a Design, said in one plain sentence each.
//!
//! The page's own report is data from a page nobody trusts: it has a fixed shape, and
//! only so much of it is passed on, as plain text that names nothing outside the Design.

use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use url::Url;

const FAULTS: usize = 20;
const SENTENCE: usize = 200;
/// The script errors of one page that are worth naming.
const ERRORS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DesignFaultKind {
    Blank,
    PageError,
    MissingFile,
    CutOff,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignFault {
    pub kind: DesignFaultKind,
    pub say: String,
}

/// One drawn page, as the window and the preview server saw it.
#[derive(Debug, Clone, Copy)]
pub struct DrawnPage<'a> {
    /// The page's file in the Design.
    pub page: &'a str,
    pub width: u32,
    /// The address every file of the Design starts with, ending in `/`.
    pub base: &'a str,
    /// What the page said about itself, as JSON.
    pub report: &'a str,
    /// The picture is one color all over.
    pub one_color: bool,
    /// The files the preview server was asked for and does not have.
    pub not_found: &'a [String],
    /// Of those, the Files of the Design whose bytes are not on this computer yet.
    pub awaited: &'a [String],
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Report {
    blank: bool,
    errors: Vec<String>,
    missing: Vec<String>,
    fonts: Vec<String>,
    wide: Option<u32>,
    cut: Vec<String>,
}

/// Plain text on one line, with no address of the preview in it.
fn plain(text: &str, base: &str, limit: usize) -> String {
    let text = if base.is_empty() {
        text.to_owned()
    } else {
        text.replace(base, "")
    };
    let text: String = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    match text.char_indices().nth(limit) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text,
    }
}

/// What a page asked for and did not get, as the Agent should read it.
enum Wanted {
    Design(String),
    Internet(String),
}

fn wanted(address: &str, base: &str) -> Option<Wanted> {
    let url = Url::parse(address).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let mine = Url::parse(base).ok()?;
    if url.origin() != mine.origin() {
        let host = url.host_str()?;
        return Some(Wanted::Internet(format!(
            "{}{host}",
            &url[..url::Position::BeforeUsername]
        )));
    }
    let path = url.path();
    let name = path.strip_prefix(mine.path()).unwrap_or(path);
    let name = percent_decode_str(name).decode_utf8_lossy().into_owned();
    // The browser asks for this by itself.
    (name != "/favicon.ico").then_some(Wanted::Design(name))
}

pub fn design_faults(seen: DrawnPage<'_>) -> Vec<DesignFault> {
    use DesignFaultKind::{Blank, CutOff, MissingFile, PageError};
    let report: Report = serde_json::from_str(seen.report).unwrap_or_default();
    let page = seen.page;
    let text = |value: &str| plain(value, seen.base, 80);
    let mut faults: Vec<DesignFault> = Vec::new();
    let mut add = |kind, say: String| {
        let say = plain(&say, seen.base, SENTENCE - 1);
        if faults.len() < FAULTS && !faults.iter().any(|fault| fault.say == say) {
            faults.push(DesignFault { kind, say });
        }
    };
    if report.blank && seen.one_color {
        add(
            Blank,
            format!("{page} shows nothing: no text, picture or color of its own."),
        );
    }
    for error in report.errors.iter().take(ERRORS) {
        add(
            PageError,
            format!("{page} has a script error: {}", text(error)),
        );
    }
    let asked = report
        .missing
        .iter()
        .filter_map(|address| wanted(address, seen.base))
        .chain(seen.not_found.iter().cloned().map(Wanted::Design));
    for asked in asked {
        add(
            MissingFile,
            match asked {
                Wanted::Design(name) if seen.awaited.contains(&name) => format!(
                    "{page} asks for {}, which has not arrived on this computer yet.",
                    text(&name)
                ),
                Wanted::Design(name) => format!(
                    "{page} asks for {}, which is not in the Design.",
                    text(&name)
                ),
                Wanted::Internet(name) => format!(
                    "{page} asks for {}, which cannot be loaded: a Design works offline.",
                    text(&name)
                ),
            },
        );
    }
    for font in &report.fonts {
        add(
            MissingFile,
            format!(
                "{page} names the font {}, which could not be loaded.",
                text(font)
            ),
        );
    }
    if let Some(wide) = report.wide.filter(|wide| *wide > seen.width) {
        add(
            CutOff,
            format!(
                "{page} is {wide} pixels wide, wider than its screen of {}.",
                seen.width
            ),
        );
    }
    for cut in &report.cut {
        add(
            CutOff,
            format!("\"{}\" in {page} is cut off at the side.", text(cut)),
        );
    }
    faults
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const BASE: &str = "http://127.0.0.1:5000/p/secret/";

    fn seen(report: &str, one_color: bool, not_found: &[&str]) -> Vec<(DesignFaultKind, String)> {
        let not_found: Vec<String> = not_found.iter().map(|name| (*name).to_owned()).collect();
        design_faults(DrawnPage {
            page: "pay.html",
            width: 390,
            base: BASE,
            report,
            one_color,
            not_found: &not_found,
            awaited: &[],
        })
        .into_iter()
        .map(|fault| (fault.kind, fault.say))
        .collect()
    }

    #[test]
    fn a_file_on_its_way_is_not_said_to_be_missing_from_the_design() {
        let not_found = ["look.css".to_owned()];
        let faults = design_faults(DrawnPage {
            page: "pay.html",
            width: 390,
            base: BASE,
            report: r#"{"missing":["http://127.0.0.1:5000/p/secret/look.css"]}"#,
            one_color: false,
            not_found: &not_found,
            awaited: &not_found,
        });

        let said: Vec<&str> = faults.iter().map(|fault| fault.say.as_str()).collect();
        assert_eq!(
            said,
            ["pay.html asks for look.css, which has not arrived on this computer yet."]
        );
    }

    #[test]
    fn each_kind_of_fault_is_one_plain_sentence_that_names_the_page() {
        use DesignFaultKind::*;
        let say = |kind, text: &str| (kind, text.to_owned());
        assert_eq!(seen("{}", false, &[]), vec![]);
        assert_eq!(
            seen(r#"{"blank":true}"#, true, &[]),
            vec![say(
                Blank,
                "pay.html shows nothing: no text, picture or color of its own."
            )]
        );
        // The picture has the last word.
        assert_eq!(seen(r#"{"blank":true}"#, false, &[]), vec![]);
        assert_eq!(
            seen(
                r#"{"errors":["total is not defined at http://127.0.0.1:5000/p/secret/pay.js"]}"#,
                false,
                &[]
            ),
            vec![say(
                PageError,
                "pay.html has a script error: total is not defined at pay.js"
            )]
        );
        assert_eq!(
            seen(
                r#"{"missing":["http://127.0.0.1:5000/p/secret/print%20me.png",
                    "http://127.0.0.1:5000/img/logo.png",
                    "https://fonts.example.com/css?family=Inter&key=private",
                    "data:image/png;base64,AAAA"],"fonts":["Inter"]}"#,
                false,
                &["print me.png", "look.css"]
            ),
            vec![
                say(
                    MissingFile,
                    "pay.html asks for print me.png, which is not in the Design."
                ),
                say(
                    MissingFile,
                    "pay.html asks for /img/logo.png, which is not in the Design."
                ),
                say(
                    MissingFile,
                    "pay.html asks for https://fonts.example.com, which cannot be loaded: a Design works offline."
                ),
                say(
                    MissingFile,
                    "pay.html asks for look.css, which is not in the Design."
                ),
                say(
                    MissingFile,
                    "pay.html names the font Inter, which could not be loaded."
                ),
            ]
        );
        assert_eq!(
            seen(r#"{"wide":520,"cut":["Pay  12.00\nnow"]}"#, false, &[]),
            vec![
                say(
                    CutOff,
                    "pay.html is 520 pixels wide, wider than its screen of 390."
                ),
                say(
                    CutOff,
                    "\"Pay 12.00 now\" in pay.html is cut off at the side."
                ),
            ]
        );
    }

    #[test]
    fn a_page_cannot_flood_the_answer() {
        let long = "x".repeat(5_000);
        let report = serde_json::json!({
            "errors": [&long, "two", "three", "four"],
            "cut": (0..100).map(|n| format!("line {n}")).collect::<Vec<_>>(),
        });
        let faults = seen(&report.to_string(), false, &[]);
        assert_eq!(faults.len(), 20);
        assert_eq!(
            faults
                .iter()
                .filter(|(kind, _)| *kind == DesignFaultKind::PageError)
                .count(),
            3
        );
        assert!(faults.iter().all(|(_, say)| say.chars().count() <= 200));
        // What is no report says nothing.
        assert_eq!(seen("\"<script>\"", true, &[]), vec![]);
    }
}
