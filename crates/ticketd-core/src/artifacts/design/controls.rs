//! The few controls an Agent offers for a screen, and a person turns (ADR 0066). Each
//! changes one CSS custom property that the screen's own page defines exactly once, so
//! the value in the file is the whole truth and the page works without the controls.

use std::ops::Range;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Number, Value};

use super::words::Page;
use crate::{Error, Workspace};

/// For one screen, and for a whole Design.
pub(super) const MAX_PER_SCREEN: usize = 6;
pub(super) const MAX_CONTROLS: usize = 60;
const UNITS: [&str; 8] = ["px", "rem", "em", "%", "vh", "vw", "ch", "pt"];

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesignControlKind {
    /// A number with its unit, as the file writes it.
    Length,
    Number,
    Color,
    Choice,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignControlChoice {
    pub value: String,
    /// What a person calls it; the value itself when the list gives no name.
    pub title: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignControl {
    pub id: String,
    pub title: String,
    /// The screen or state it belongs to.
    pub screen: String,
    /// What a person calls the part it changes, such as "Pay button".
    pub part: String,
    /// The custom property of the screen's page, such as `--pay-height`.
    pub variable: String,
    pub kind: DesignControlKind,
    /// The limits of a length or a number.
    #[cfg_attr(feature = "desktop-bindings", ts(type = "number | null"))]
    pub min: Option<Number>,
    #[cfg_attr(feature = "desktop-bindings", ts(type = "number | null"))]
    pub max: Option<Number>,
    #[cfg_attr(feature = "desktop-bindings", ts(type = "number | null"))]
    pub step: Option<Number>,
    /// The colors or words to choose from.
    pub choices: Vec<DesignControlChoice>,
}

/// What one control finds in its screen's page.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignControlValue {
    pub id: String,
    /// The page of the screen.
    pub file: String,
    /// Of that page as the version has it.
    pub digest: String,
    /// As the file writes it; absent when the property is not there to change.
    pub value: Option<String>,
}

fn unsigned(text: &str) -> bool {
    let digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    match text.split_once('.') {
        Some((whole, part)) => digits(whole) && !part.is_empty() && digits(part),
        None => !text.is_empty() && digits(text),
    }
}

fn number(text: &str) -> Option<f64> {
    unsigned(text.strip_prefix('-').unwrap_or(text))
        .then(|| text.parse().ok())
        .flatten()
}

fn length(text: &str) -> Option<f64> {
    UNITS
        .iter()
        .find_map(|unit| text.strip_suffix(unit))
        .and_then(number)
}

fn color(text: &str) -> bool {
    if let Some(hex) = text.strip_prefix('#') {
        return matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    ["rgb(", "rgba(", "hsl(", "hsla(", "oklch("]
        .iter()
        .find_map(|start| text.strip_prefix(start))
        .and_then(|rest| rest.strip_suffix(')'))
        .is_some_and(|inside| {
            inside
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b" .,%/+-".contains(&b))
        })
}

fn word(text: &str) -> bool {
    text.len() <= 40
        && text.starts_with(|c: char| c.is_ascii_alphabetic())
        && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// A value this may write into a page at all.
pub(super) fn plain(value: &str) -> bool {
    value.len() <= 64
        && (number(value).is_some() || length(value).is_some() || color(value) || word(value))
}

impl DesignControl {
    /// Is `value` of this control's kind, whatever its limits?
    fn reads(&self, value: &str) -> bool {
        value.len() <= 64
            && match self.kind {
                DesignControlKind::Length => length(value).is_some(),
                DesignControlKind::Number => number(value).is_some(),
                DesignControlKind::Color => color(value),
                DesignControlKind::Choice => self.choices.iter().any(|c| c.value == value),
            }
    }

    /// May a person set it to `value`?
    pub(super) fn takes(&self, value: &str) -> bool {
        if !self.reads(value) {
            return false;
        }
        let within = |at: Option<f64>| {
            let limit = |limit: &Option<Number>| limit.as_ref().and_then(Number::as_f64);
            at.is_some_and(|at| {
                limit(&self.min).is_some_and(|min| at >= min)
                    && limit(&self.max).is_some_and(|max| at <= max)
            })
        };
        match self.kind {
            DesignControlKind::Length => within(length(value)),
            DesignControlKind::Number => within(number(value)),
            DesignControlKind::Color => self.choices.iter().any(|c| c.value == value),
            DesignControlKind::Choice => true,
        }
    }
}

/// What is wrong with an entry and what to do about it.
type Fault = (String, String);

fn fault(problem: &str, fix: &str) -> Fault {
    (problem.to_owned(), fix.to_owned())
}

fn one_line(text: &str) -> Option<&str> {
    let text = text.trim();
    (!text.is_empty() && text.chars().count() <= 120 && !text.chars().any(char::is_control))
        .then_some(text)
}

/// The limits or choices of an entry whose names are checked already.
pub(super) fn read(
    fields: &Map<String, Value>,
    id: String,
    title: String,
    screen: String,
) -> Result<DesignControl, Fault> {
    let text = |key: &str| fields.get(key).and_then(Value::as_str);
    let part = text("part").and_then(one_line).ok_or_else(|| {
        fault(
            "names no part.",
            "Give it a \"part\", such as \"Pay button\".",
        )
    })?;
    let variable = text("variable")
        .filter(|name| {
            name.len() <= 64
                && name.len() > 2
                && name.starts_with("--")
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        })
        .ok_or_else(|| {
            fault(
                "names no CSS custom property.",
                "Give \"variable\" a name such as \"--pay-height\".",
            )
        })?;
    let kind = match text("kind") {
        Some("length") => DesignControlKind::Length,
        Some("number") => DesignControlKind::Number,
        Some("color") => DesignControlKind::Color,
        Some("choice") => DesignControlKind::Choice,
        _ => {
            return Err(fault(
                "has no known kind.",
                "Write \"kind\" as \"length\", \"number\", \"color\" or \"choice\".",
            ));
        }
    };
    let mut control = DesignControl {
        id,
        title,
        screen,
        part: part.to_owned(),
        variable: variable.to_owned(),
        kind,
        min: None,
        max: None,
        step: None,
        choices: Vec::new(),
    };
    match kind {
        DesignControlKind::Length | DesignControlKind::Number => {
            let limit = |key: &str| match fields.get(key) {
                Some(Value::Number(number)) => Some(number.clone()),
                _ => None,
            };
            (control.min, control.max, control.step) = (limit("min"), limit("max"), limit("step"));
            let as_f64 = |limit: &Option<Number>| limit.as_ref().and_then(Number::as_f64);
            let usable = match (
                as_f64(&control.min),
                as_f64(&control.max),
                as_f64(&control.step),
            ) {
                (Some(min), Some(max), Some(step)) => min < max && step > 0.0,
                _ => false,
            };
            if !usable {
                return Err(fault(
                    "has no usable limits.",
                    "Give it numbers as \"min\", \"max\" and \"step\", with min below max.",
                ));
            }
        }
        DesignControlKind::Color | DesignControlKind::Choice => {
            let listed = fields.get("choices").and_then(Value::as_array);
            let choices: Option<Vec<DesignControlChoice>> = listed.and_then(|listed| {
                listed
                    .iter()
                    .map(|choice| {
                        let (value, title) = match choice {
                            Value::String(value) if kind == DesignControlKind::Color => {
                                (value.as_str(), value.as_str())
                            }
                            choice => (
                                choice.get("value")?.as_str()?,
                                one_line(choice.get("title")?.as_str()?)?,
                            ),
                        };
                        let fits = match kind {
                            DesignControlKind::Color => value.len() <= 64 && color(value),
                            DesignControlKind::Length
                            | DesignControlKind::Number
                            | DesignControlKind::Choice => plain(value),
                        };
                        fits.then(|| DesignControlChoice {
                            value: value.to_owned(),
                            title: title.to_owned(),
                        })
                    })
                    .collect()
            });
            let most = if kind == DesignControlKind::Color {
                8
            } else {
                6
            };
            control.choices = choices
                .filter(|choices| (2..=most).contains(&choices.len()))
                .ok_or_else(|| {
                    if kind == DesignControlKind::Color {
                        fault(
                            "has no usable colors.",
                            "Give \"choices\" 2 to 8 hex, rgb(), hsl() or oklch() colors.",
                        )
                    } else {
                        fault(
                            "has no usable choices.",
                            "Give \"choices\" 2 to 6 entries, each with a \"value\" and a \"title\".",
                        )
                    }
                })?;
        }
    }
    Ok(control)
}

/// One declaration of the property somewhere in a style.
struct Found {
    value: Range<usize>,
    /// It holds for the whole page: a plain rule of `:root` or `html`.
    of_the_page: bool,
}

/// The declarations of `name` in one style sheet, `offset` bytes into the page.
fn declarations(sheet: &str, offset: usize, name: &str, found: &mut Vec<Found>) {
    let bytes = sheet.as_bytes();
    // The preludes of the blocks around, and where the present piece starts.
    let mut blocks: Vec<String> = Vec::new();
    let mut piece = 0;
    // The piece with its comments blanked, so that positions stay.
    let mut clean = bytes.to_vec();
    let mut at = 0;
    let mut parens = 0usize;
    let mut declare = |blocks: &[String], clean: &[u8], from: usize, to: usize| {
        let Some(text) = std::str::from_utf8(&clean[from..to]).ok() else {
            return;
        };
        let Some((property, value)) = text.split_once(':') else {
            return;
        };
        if property.trim() != name {
            return;
        }
        let start = from + property.len() + 1 + (value.len() - value.trim_start().len());
        let value = value.trim();
        let root = |prelude: &str| {
            prelude
                .split(',')
                .all(|selector| matches!(selector.trim(), ":root" | "html"))
        };
        // A comment inside the value would be lost.
        let commented = sheet[start..start + value.len()] != *value;
        found.push(Found {
            value: offset + start..offset + start + value.len(),
            of_the_page: blocks.len() == 1
                && root(&blocks[0])
                && !commented
                && !value.contains('!'),
        });
    };
    while at < bytes.len() {
        match bytes[at] {
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                let end = sheet[at + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |end| at + 2 + end + 2);
                clean[at..end].fill(b' ');
                at = end;
                continue;
            }
            quote @ (b'"' | b'\'') => {
                at += 1;
                while at < bytes.len() && bytes[at] != quote {
                    at += 1 + usize::from(bytes[at] == b'\\');
                }
            }
            b'\\' => at += 1,
            b'(' => parens += 1,
            b')' => parens = parens.saturating_sub(1),
            b'{' if parens == 0 => {
                let prelude = String::from_utf8_lossy(&clean[piece..at]);
                blocks.push(prelude.trim().to_owned());
                piece = at + 1;
            }
            b';' if parens == 0 => {
                declare(&blocks, &clean, piece, at);
                piece = at + 1;
            }
            b'}' if parens == 0 => {
                declare(&blocks, &clean, piece, at);
                blocks.pop();
                piece = at + 1;
            }
            _ => {}
        }
        at += 1;
    }
    if piece < bytes.len() {
        declare(&blocks, &clean, piece, bytes.len());
    }
}

/// The bytes of the value of `name`, where the page defines it exactly once, for the
/// whole page.
pub(super) fn find_property(page: &[u8], name: &str) -> Option<Range<usize>> {
    let text = std::str::from_utf8(page).ok()?;
    let read = Page::read(text);
    if read.other_encoding {
        return None;
    }
    let declared = format!("{name}:");
    if read
        .style_attributes
        .iter()
        .any(|style| style.replace(char::is_whitespace, "").contains(&declared))
    {
        return None;
    }
    let mut found = Vec::new();
    for (sheet, conditional) in &read.styles {
        let before = found.len();
        declarations(&text[sheet.clone()], sheet.start, name, &mut found);
        if *conditional {
            for each in &mut found[before..] {
                each.of_the_page = false;
            }
        }
    }
    match found.as_slice() {
        [one] if one.of_the_page && !one.value.is_empty() => Some(one.value.clone()),
        _ => None,
    }
}

impl Workspace {
    /// What the controls of one screen find in its page, as the version has it. The
    /// draft's changes are not in these values.
    pub fn design_controls(
        &self,
        artifact_id: &str,
        version_id: &str,
        screen: &str,
    ) -> Result<Vec<DesignControlValue>, Error> {
        let super::ArtifactDesignStatus::Ready { design } =
            self.artifact_design(artifact_id, Some(version_id))?
        else {
            return Ok(Vec::new());
        };
        let Some(destination) = design
            .screens
            .iter()
            .map(|s| (&s.id, &s.destination))
            .chain(design.states.iter().map(|s| (&s.id, &s.destination)))
            .find_map(|(id, destination)| (id == screen).then_some(destination))
        else {
            return Ok(Vec::new());
        };
        let members = self
            .artifact(artifact_id, Some(version_id))?
            .version
            .members;
        let Some(member) = members.iter().find(|m| m.name == destination.file) else {
            return Ok(Vec::new());
        };
        let controls: Vec<_> = design
            .controls
            .iter()
            .filter(|control| control.screen == screen)
            .collect();
        if controls.is_empty() {
            return Ok(Vec::new());
        }
        let page = self.page_bytes(member)?;
        Ok(controls
            .into_iter()
            .map(|control| DesignControlValue {
                id: control.id.clone(),
                file: member.name.clone(),
                digest: member.sha256.clone(),
                value: find_property(&page, &control.variable)
                    .and_then(|at| std::str::from_utf8(&page[at]).ok())
                    .filter(|value| control.reads(value))
                    .map(str::to_owned),
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::find_property;

    fn value(page: &str) -> Option<&str> {
        find_property(page.as_bytes(), "--h").map(|at| &page[at])
    }

    #[test]
    fn a_property_is_found_only_where_it_stands_once_for_the_whole_page() {
        for (page, found) in [
            (
                "<style>:root { --h: 40px; color: red }</style>",
                Some("40px"),
            ),
            (
                "<style>/* --h: 1px */\nhtml,:root{--h:#fff}</style>",
                Some("#fff"),
            ),
            (
                "<style>:root{a:url(\";}\");--h : 2rem }</style>",
                Some("2rem"),
            ),
            (
                "<style>:root{--h:40px}</style><style>.b{--h:44px}</style>",
                None,
            ),
            ("<style>.b { --h: 40px }</style>", None),
            (
                "<style>@media (min-width: 1px) { :root { --h: 40px } }</style>",
                None,
            ),
            ("<style media=\"print\">:root { --h: 40px }</style>", None),
            ("<style>:root{--h:40px !important}</style>", None),
            (
                "<style>:root{--h: /* a */ 40px /* tall */}</style>",
                Some("40px"),
            ),
            ("<style>:root{--h:4/**/0px}</style>", None),
            ("<style>:root{--h:40px}</style><b style=\"--h: 2px\">", None),
            ("<p>:root { --h: 40px }</p>", None),
            (
                "<style>:root { --hh: 40px; height: var(--h) }</style>",
                None,
            ),
        ] {
            assert_eq!(value(page), found, "{page}");
        }
    }
}
