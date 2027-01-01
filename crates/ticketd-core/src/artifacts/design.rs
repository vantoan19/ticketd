//! The named screens, states and flows of a Design version (ADR 0066).
//!
//! A version declares them in one member, `ticketd-design.json`. Nothing is guessed from
//! the HTML, and an entry that does not check out is left out and named (ADR 0066).

mod changes;
pub(crate) mod claude;
pub(crate) mod combine;
mod controls;
pub(crate) mod draft;
mod hand_carry;
mod hand_files;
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

use std::{
    collections::{HashMap, HashSet},
    io::Read,
    sync::{Arc, Mutex},
};

use serde::{Deserialize, Serialize};

use super::{Artifact, ArtifactVersion};
use crate::{Error, Workspace};

/// The member name that declares a Design's destinations.
pub const ARTIFACT_DESIGN_MEMBER: &str = "ticketd-design.json";

/// The role of a Design's list of screens.
pub(super) const DESIGN_ROLE: &str = "design";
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
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    /// Set for an imported canvas: what its screens ask for and do not get. Never
    /// read from or written into the list itself.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing: Option<Vec<DesignMissing>>,
}

/// What one screen of an imported canvas asks for and does not get.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignMissing {
    /// The screen's ID.
    pub screen: String,
    /// As the screen names them.
    pub files: Vec<String>,
    /// Components of a design system that cannot be drawn.
    pub components: Vec<String>,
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
            return self.canvas_design(version);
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
            let mut design = parse(&bytes, Some(&self.version_pages(version)?), &removed)?;
            design.missing = self.converted_lacks(&version.members, &design);
            Ok(design)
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

impl Workspace {
    /// The list of a Claude Design ZIP, read from its `canvas.json`. Opening it writes
    /// nothing. A ZIP that is no canvas declares no list.
    fn canvas_design(&self, version: &ArtifactVersion) -> ArtifactDesignStatus {
        let Ok(Some(zip)) = self.claude_zip(version) else {
            return ArtifactDesignStatus::None;
        };
        let Some(canvas) = zip.canvas() else {
            return ArtifactDesignStatus::None;
        };
        let list = canvas.list(|board| Some(board.to_owned()));
        let pages: Vec<String> = canvas.boards().to_vec();
        match parse(&list, Some(&pages), &HashSet::new()) {
            Ok(mut design) => {
                design.missing =
                    missing(Some(canvas), &design, &|path| zip.has(path), &mut |path| {
                        zip.read(path)
                    });
                ArtifactDesignStatus::Ready { design }
            }
            Err(error) => ArtifactDesignStatus::Invalid {
                problem: error.to_string(),
            },
        }
    }

    /// Turn a Claude Design ZIP into the files of an ordinary Design: one page for each
    /// screen, what they use, ticketd's script and the list. None for any other version.
    /// Every first change goes through here; the ZIP stays in the version it came in.
    pub(crate) fn converted_canvas(
        &self,
        version: &ArtifactVersion,
    ) -> Result<Option<Arc<claude::Converted>>, Error> {
        if version
            .members
            .iter()
            .any(|member| member.name == ARTIFACT_DESIGN_MEMBER)
        {
            return Ok(None);
        }
        let Some(of_zip) = self.claude_zip_digest(version)? else {
            return Ok(None);
        };
        let limit = self.attachment_upload_limit()?;
        let key = (of_zip, limit);
        if let Ok(kept) = CONVERTED.lock()
            && let Some((_, converted)) = kept.iter().find(|(other, _)| *other == key)
        {
            return Ok(Some(converted.clone()));
        }
        let Some(zip) = self.claude_zip(version)? else {
            return Ok(None);
        };
        let converted = zip.canvas().map(|canvas| {
            Arc::new(claude::convert(
                canvas,
                &zip.names(),
                limit,
                &mut |path| zip.read(path),
                ARTIFACT_DESIGN_MEMBER,
            ))
        });
        if let (Some(converted), Ok(mut kept)) = (&converted, CONVERTED.lock()) {
            kept.insert(0, (key, converted.clone()));
            kept.truncate(CONVERSIONS_KEPT);
        }
        Ok(converted)
    }
}

impl Workspace {
    /// What the screens of a converted canvas lack, from the Files that hold it. Only a
    /// converted canvas carries ticketd's script. A screen whose page is not among the
    /// Files is still to be written and lacks nothing yet.
    pub(super) fn converted_lacks(
        &self,
        members: &[super::ArtifactMember],
        design: &ArtifactDesign,
    ) -> Option<Vec<DesignMissing>> {
        let member = |path: &str| members.iter().find(|member| member.name == path);
        member(claude::RUNTIME_NAME)?;
        let mut written = design.clone();
        written
            .screens
            .retain(|screen| member(&screen.destination.file).is_some());
        missing(
            None,
            &written,
            &|path| member(path).is_some(),
            &mut |path| {
                let mut bytes = Vec::new();
                self.open_attempt_member(member(path)?)
                    .ok()?
                    .read_to_end(&mut bytes)
                    .ok()?;
                Some(bytes)
            },
        )
    }
}

/// Where a version's list of screens comes from. A Design of one page needs none of
/// its own: it is the one screen the canvas shows it as, and its first change writes
/// that down, as an imported canvas is converted by its first change (ADR 0066).
pub(crate) enum VersionList {
    Own(String),
    Canvas(Arc<claude::Converted>),
    Page(String),
}

impl VersionList {
    pub(crate) fn bytes(&self) -> &[u8] {
        match self {
            Self::Own(text) | Self::Page(text) => text.as_bytes(),
            Self::Canvas(canvas) => &canvas.list,
        }
    }
}

/// The ID of the one screen of a page without a list: the window's comments carry it.
const PAGE_SCREEN: &str = "page";

impl Workspace {
    /// The list of screens of a Design's version; none where it has several pages, or
    /// none at all, and no list. Every reader of a version's list asks here.
    pub(crate) fn version_list(
        &self,
        version: &ArtifactVersion,
    ) -> Result<Option<VersionList>, Error> {
        if let Some(member) = version
            .members
            .iter()
            .find(|member| member.name == ARTIFACT_DESIGN_MEMBER)
        {
            if member.size_bytes > MANIFEST_BYTES {
                return Err(problem("is larger than 256 KiB"));
            }
            let mut bytes = Vec::new();
            self.open_member(member)?
                .take(MANIFEST_BYTES)
                .read_to_end(&mut bytes)?;
            let text = String::from_utf8(bytes).map_err(|_| problem("is not UTF-8 text"))?;
            return Ok(Some(VersionList::Own(text)));
        }
        if let Some(canvas) = self.converted_canvas(version)? {
            return Ok(Some(VersionList::Canvas(canvas)));
        }
        self.page_list(version)
    }

    fn page_list(&self, version: &ArtifactVersion) -> Result<Option<VersionList>, Error> {
        let mut pages = version
            .members
            .iter()
            .filter(|member| crate::attachment_previews::is_html_name(&member.name));
        let (Some(page), None) = (pages.next(), pages.next()) else {
            return Ok(None);
        };
        let title: String = self
            .connection
            .prepare_cached(
                "SELECT a.title FROM artifacts a
                 JOIN artifact_versions v ON v.artifact_id = a.id WHERE v.id = ?1",
            )?
            .query_row([&version.id], |row| row.get(0))?;
        let list = serde_json::json!({ "screens": [{
            "id": PAGE_SCREEN,
            "title": title.chars().take(read::TITLE_LIMIT).collect::<String>().trim(),
            "size": { "width": 1280, "height": 800 },
            "file": page.name,
        }] });
        Ok(Some(VersionList::Page(serde_json::to_string_pretty(
            &list,
        )?)))
    }

    /// The design of a version as the canvas draws it, that of a single page too.
    pub(crate) fn design_or_page(&self, version: &ArtifactVersion) -> ArtifactDesignStatus {
        match self.version_design(version) {
            ArtifactDesignStatus::None => match self.page_list(version) {
                Ok(Some(list)) => parse(list.bytes(), None, &Default::default())
                    .map_or(ArtifactDesignStatus::None, |design| {
                        ArtifactDesignStatus::Ready { design }
                    }),
                _ => ArtifactDesignStatus::None,
            },
            status => status,
        }
    }
}

/// Converting reads a whole ZIP, and a draft of edits by hand is read at every step, so
/// the last conversions are kept: by the ZIP's contents and the upload limit.
static CONVERTED: Mutex<Vec<Conversion>> = Mutex::new(Vec::new());
type Conversion = ((String, u64), Arc<claude::Converted>);
const CONVERSIONS_KEPT: usize = 2;

/// What each screen lacks, reading each file once.
fn missing(
    canvas: Option<&claude::Canvas>,
    design: &ArtifactDesign,
    has: &dyn Fn(&str) -> bool,
    read: &mut claude::Reader<'_>,
) -> Option<Vec<DesignMissing>> {
    let mut known: HashMap<String, Option<Vec<u8>>> = HashMap::new();
    let mut read_once = |path: &str| {
        known
            .entry(path.to_owned())
            .or_insert_with(|| read(path))
            .clone()
    };
    let found: Vec<DesignMissing> = design
        .screens
        .iter()
        .filter_map(|screen| {
            let lacks = claude::lacks(canvas, &screen.destination.file, has, &mut read_once);
            (lacks != claude::Lacks::default()).then(|| DesignMissing {
                screen: screen.id.clone(),
                files: lacks.files,
                components: lacks.components,
            })
        })
        .collect();
    (!found.is_empty()).then_some(found)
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
