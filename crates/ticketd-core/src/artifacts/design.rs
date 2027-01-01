//! The named screens, states and flows of a Design version (ADR 0066).
//!
//! A version declares them in one member, `ticketd-design.json`. Nothing is guessed from
//! the HTML, and an entry that does not check out is left out and named (ADR 0066).

mod changes;
pub(crate) mod combine;
mod controls;
pub(crate) mod draft;
mod hand_carry;
mod hand_words;
pub(crate) mod list;
mod read;
pub(crate) mod words;

pub use changes::{DesignGoneScreen, DesignVersionChanges};
pub use combine::{CombineChoice, CombineSide};
pub use controls::{DesignControl, DesignControlChoice, DesignControlKind, DesignControlValue};
pub use draft::{DesignEdit, DesignHand, DesignHandSave, DesignThing};
pub use hand_words::DesignWords;
pub use words::WordsRefused;

use std::{collections::HashSet, io::Read};

use serde::{Deserialize, Serialize};

use super::{Artifact, ArtifactVersion};
use crate::{Error, Workspace};

/// The member name that declares a Design's destinations.
pub const ARTIFACT_DESIGN_MEMBER: &str = "ticketd-design.json";

pub(super) const MANIFEST_BYTES: u64 = 256 * 1024;

/// Where a preview goes to show a screen or a state. `file` is a page of the version,
/// `query` and `hash` are written without their leading `?` and `#`.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignDestination {
    pub file: String,
    pub query: String,
    pub hash: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignScreen {
    pub id: String,
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub destination: DesignDestination,
    /// The page it stands on; empty when the Design has no pages.
    #[serde(default)]
    pub page: String,
    #[serde(default)]
    pub position: Option<DesignPosition>,
}

/// The top left corner of something on its page, in CSS pixels at 100 %.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignPosition {
    pub x: i32,
    pub y: i32,
}

/// One condition of a screen, such as a declined card. It has its screen's size.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignState {
    pub id: String,
    pub title: String,
    pub screen: String,
    pub destination: DesignDestination,
    #[serde(default)]
    pub page: String,
    #[serde(default)]
    pub position: Option<DesignPosition>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignFlow {
    pub id: String,
    pub title: String,
    /// Screen and state IDs in the order a person walks them.
    pub steps: Vec<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignPage {
    pub id: String,
    pub title: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignSection {
    pub id: String,
    pub title: String,
    /// Screen and state IDs in reading order.
    pub screens: Vec<String>,
    pub page: String,
    pub position: Option<DesignPosition>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignNote {
    pub id: String,
    /// Plain text with line breaks, never HTML or Markdown.
    pub text: String,
    pub width: Option<u32>,
    pub page: String,
    pub section: Option<String>,
    pub position: Option<DesignPosition>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesignList {
    Screens,
    States,
    Flows,
    Pages,
    Sections,
    Notes,
    Controls,
}

/// What of the list is not used, and how to fix it.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignOmission {
    pub list: DesignList,
    /// The entry's ID, or else its place, such as "Screen 7".
    pub entry: String,
    /// Counted from 1; 0 when it is the list itself.
    pub place: u32,
    /// What a person calls the entry: its title, or else `entry`.
    pub name: String,
    /// The line of the list it starts on.
    pub line: u32,
    /// One sentence on what is wrong.
    pub problem: String,
    /// One sentence on what to do; empty when nothing in the list can fix it.
    pub fix: String,
    /// False when the entry is used and only one of its fields is not.
    pub left_out: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactDesign {
    pub screens: Vec<DesignScreen>,
    pub states: Vec<DesignState>,
    pub flows: Vec<DesignFlow>,
    #[serde(default)]
    pub pages: Vec<DesignPage>,
    #[serde(default)]
    pub sections: Vec<DesignSection>,
    #[serde(default)]
    pub notes: Vec<DesignNote>,
    #[serde(default)]
    pub controls: Vec<DesignControl>,
    #[serde(default)]
    pub omitted: Vec<DesignOmission>,
}

/// Whether a version has a usable list of destinations.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ArtifactDesignStatus {
    /// The version declares none. It opens as an ordinary preview.
    None,
    /// The declared list cannot be used; `problem` says what to fix.
    Invalid {
        problem: String,
    },
    Ready {
        design: ArtifactDesign,
    },
}

impl Workspace {
    /// The destinations a version declares, checked against the pages it holds.
    pub fn artifact_design(
        &self,
        id: &str,
        version: Option<&str>,
    ) -> Result<ArtifactDesignStatus, Error> {
        let artifact = self.artifact(id, version)?;
        Ok(self.version_design(&artifact.version))
    }

    /// What the Agent that just saved a Design should hear about its list of
    /// destinations. Other types have nothing to say.
    pub fn artifact_design_check(&self, artifact: &Artifact) -> ArtifactDesignStatus {
        if artifact.artifact_type != super::ArtifactType::Design {
            return ArtifactDesignStatus::None;
        }
        self.version_design(&artifact.version)
    }

    fn version_design(&self, version: &ArtifactVersion) -> ArtifactDesignStatus {
        let Some(member) = version
            .members
            .iter()
            .find(|member| member.name == ARTIFACT_DESIGN_MEMBER)
        else {
            return ArtifactDesignStatus::None;
        };
        let checked = || -> Result<ArtifactDesign, Error> {
            if member.size_bytes > MANIFEST_BYTES {
                return Err(problem("is larger than 256 KiB"));
            }
            let mut bytes = Vec::new();
            self.open_member(member)?
                .take(MANIFEST_BYTES)
                .read_to_end(&mut bytes)?;
            let removed: HashSet<&str> = version
                .members
                .iter()
                .filter(|member| self.file_removed(&member.file_id))
                .map(|member| member.name.as_str())
                .collect();
            parse(&bytes, Some(&self.version_pages(version)?), &removed)
        };
        match checked() {
            Ok(design) => ArtifactDesignStatus::Ready { design },
            Err(error) => ArtifactDesignStatus::Invalid {
                problem: match error {
                    Error::Artifact(message) => message,
                    other => other.to_string(),
                },
            },
        }
    }
}

fn problem(what: impl std::fmt::Display) -> Error {
    Error::Artifact(format!("{ARTIFACT_DESIGN_MEMBER} {what}"))
}

/// Read the list, leaving out what does not check out, and complete the parts it may
/// leave out. A version that is still being written has no `pages` to check against.
/// `removed` names the members whose File was removed.
pub(super) fn parse(
    bytes: &[u8],
    pages: Option<&[String]>,
    removed: &HashSet<&str>,
) -> Result<ArtifactDesign, Error> {
    read::read(bytes, pages, removed)
}
