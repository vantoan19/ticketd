//! A place inside one version of a file: the one optional fragment of a pinned link.
//!
//! `#slide=<number>&id=<the deck's own slide ID>`, `#sheet=<percent encoded name>&range=<A1
//! or A1:B2>` or `#screen=<percent encoded ID of a Design's screen or state>`. The slide ID
//! keeps a slide's identity beside its number.

use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use serde::Serialize;

use crate::Error;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ArtifactPlace {
    Range {
        sheet: String,
        range: String,
    },
    /// A screen or state of a Design.
    Screen {
        id: String,
    },
    Slide {
        number: u32,
        id: u32,
    },
}

/// One cell such as `D2`.
fn cell(text: &str) -> bool {
    let letters = text.bytes().take_while(u8::is_ascii_uppercase).count();
    let digits = &text[letters..];
    (1..=3).contains(&letters)
        && (1..=7).contains(&digits.len())
        && digits.bytes().all(|b| b.is_ascii_digit())
        && !digits.starts_with('0')
}

pub(crate) fn range(text: &str) -> bool {
    match text.split_once(':') {
        Some((from, to)) => cell(from) && cell(to),
        None => cell(text),
    }
}

impl ArtifactPlace {
    pub(super) fn parse(fragment: &str) -> Option<Self> {
        if let Some(id) = fragment.strip_prefix("screen=") {
            let id = percent_decode_str(id).decode_utf8().ok()?.into_owned();
            return (!id.is_empty()).then_some(Self::Screen { id });
        }
        let (first, second) = fragment.split_once('&')?;
        if let Some(number) = first.strip_prefix("slide=") {
            let number = number.parse().ok().filter(|number| *number > 0)?;
            let id = second.strip_prefix("id=")?.parse().ok()?;
            return Some(Self::Slide { number, id });
        }
        let sheet = percent_decode_str(first.strip_prefix("sheet=")?)
            .decode_utf8()
            .ok()?
            .into_owned();
        let cells = second.strip_prefix("range=")?;
        range(cells).then(|| Self::Range {
            sheet,
            range: cells.to_owned(),
        })
    }

    pub(super) fn fragment(&self) -> Result<String, Error> {
        let fragment = match self {
            Self::Screen { id } => {
                format!("screen={}", utf8_percent_encode(id, NON_ALPHANUMERIC))
            }
            Self::Slide { number, id } => format!("slide={number}&id={id}"),
            Self::Range { sheet, range } => format!(
                "sheet={}&range={range}",
                utf8_percent_encode(sheet, NON_ALPHANUMERIC)
            ),
        };
        if Self::parse(&fragment).as_ref() == Some(self) {
            Ok(fragment)
        } else {
            Err(Error::Artifact("this is not a place in a file".into()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ArtifactPlace;

    #[test]
    fn a_place_survives_its_link_and_a_malformed_one_is_refused() {
        for place in [
            ArtifactPlace::Slide { number: 3, id: 258 },
            ArtifactPlace::Screen {
                id: "Card declined (2) #1".into(),
            },
            ArtifactPlace::Range {
                sheet: "Q4 (net) & #1".into(),
                range: "D2:D4".into(),
            },
        ] {
            let fragment = place.fragment().expect("a place has a fragment");
            assert!(!fragment.contains([' ', '(', ')', '#']), "{fragment}");
            assert_eq!(ArtifactPlace::parse(&fragment), Some(place));
        }
        for fragment in [
            "slide=0&id=256",
            "slide=2",
            "sheet=Orders&range=d2",
            "sheet=Orders&range=D0",
            "page=2&id=1",
            "screen=",
        ] {
            assert_eq!(ArtifactPlace::parse(fragment), None, "{fragment}");
        }
    }
}
