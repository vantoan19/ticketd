//! The named screens, states and flows of a Design version (ADR 0061).
//!
//! A version declares them in one member, `ticketd-design.json`. Nothing is guessed from
//! the HTML, and a list that does not check out is not used at all.

use std::{collections::HashSet, io::Read};

use serde::{Deserialize, Serialize};

use super::{Artifact, ArtifactVersion};
use crate::{Error, Workspace};

/// The member name that declares a Design's destinations.
pub const ARTIFACT_DESIGN_MEMBER: &str = "ticketd-design.json";

pub(super) const MANIFEST_BYTES: u64 = 256 * 1024;
const MAX_SCREENS: usize = 200;
const MAX_STATES: usize = 200;
const MAX_FLOWS: usize = 50;
const MAX_STEPS: usize = 100;
const ID_LIMIT: usize = 64;
const TITLE_LIMIT: usize = 120;
const LOCATION_LIMIT: usize = 512;
const SIZES: std::ops::RangeInclusive<u32> = 100..=4000;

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
}

/// One condition of a screen, such as a declined card. It has its screen's size.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignState {
    pub id: String,
    pub title: String,
    pub screen: String,
    pub destination: DesignDestination,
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
pub struct ArtifactDesign {
    pub screens: Vec<DesignScreen>,
    pub states: Vec<DesignState>,
    pub flows: Vec<DesignFlow>,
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

#[derive(Deserialize)]
struct Manifest {
    screens: Vec<ManifestScreen>,
    #[serde(default)]
    states: Vec<ManifestState>,
    #[serde(default)]
    flows: Vec<DesignFlow>,
}

#[derive(Deserialize)]
struct ManifestScreen {
    id: String,
    title: String,
    size: ManifestSize,
    file: String,
    #[serde(default)]
    query: String,
    #[serde(default)]
    hash: String,
}

#[derive(Deserialize)]
struct ManifestSize {
    width: u32,
    height: u32,
}

#[derive(Deserialize)]
struct ManifestState {
    id: String,
    title: String,
    screen: String,
    file: Option<String>,
    #[serde(default)]
    query: String,
    #[serde(default)]
    hash: String,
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

    /// The problem with a Design's list of destinations, for the Agent that just saved
    /// it. Other types and versions without a list have none.
    pub fn artifact_design_problem(&self, artifact: &Artifact) -> Option<String> {
        if artifact.artifact_type != super::ArtifactType::Design {
            return None;
        }
        match self.version_design(&artifact.version) {
            ArtifactDesignStatus::Invalid { problem } => Some(problem),
            ArtifactDesignStatus::None | ArtifactDesignStatus::Ready { .. } => None,
        }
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
            parse(&bytes, Some(&self.version_pages(version)?))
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

/// Check the list and complete the parts it may leave out. A version that is still being
/// written has no `pages` to check against.
pub(super) fn parse(bytes: &[u8], pages: Option<&[String]>) -> Result<ArtifactDesign, Error> {
    let manifest: Manifest = serde_json::from_slice(bytes)
        .map_err(|error| problem(format_args!("is not a list of screens: {error}")))?;
    if manifest.screens.is_empty() {
        return Err(problem("names no screen"));
    }
    for (count, limit, what) in [
        (manifest.screens.len(), MAX_SCREENS, "screens"),
        (manifest.states.len(), MAX_STATES, "states"),
        (manifest.flows.len(), MAX_FLOWS, "flows"),
    ] {
        if count > limit {
            return Err(problem(format_args!("names more than {limit} {what}")));
        }
    }
    let destination = |owner: &str, file: String, query: String, hash: String| {
        if pages.is_some_and(|pages| !pages.contains(&file)) {
            return Err(problem(format_args!(
                "sends '{owner}' to '{file}', which is not a page of this version"
            )));
        }
        let location = |value: String, lead: char| {
            let value = value.strip_prefix(lead).unwrap_or(&value).to_owned();
            if value.len() > LOCATION_LIMIT
                || value.chars().any(|c| c.is_control() || c.is_whitespace())
                || (lead == '?' && value.contains('#'))
            {
                return Err(problem(format_args!(
                    "gives '{owner}' a query or hash that is not part of an address"
                )));
            }
            Ok(value)
        };
        Ok(DesignDestination {
            file,
            query: location(query, '?')?,
            hash: location(hash, '#')?,
        })
    };

    let mut ids = HashSet::new();
    let mut screens = Vec::with_capacity(manifest.screens.len());
    for screen in manifest.screens {
        let id = checked_id(screen.id, &mut ids)?;
        let ManifestSize { width, height } = screen.size;
        if !SIZES.contains(&width) || !SIZES.contains(&height) {
            return Err(problem(format_args!(
                "gives '{id}' a size outside 100 to 4000 pixels"
            )));
        }
        screens.push(DesignScreen {
            title: checked_title(screen.title, &id)?,
            width,
            height,
            destination: destination(&id, screen.file, screen.query, screen.hash)?,
            id,
        });
    }
    let mut states = Vec::with_capacity(manifest.states.len());
    for state in manifest.states {
        let id = checked_id(state.id, &mut ids)?;
        let Some(screen) = screens.iter().find(|screen| screen.id == state.screen) else {
            return Err(problem(format_args!(
                "puts state '{id}' on '{}', which is not a screen",
                state.screen
            )));
        };
        let file = state
            .file
            .unwrap_or_else(|| screen.destination.file.clone());
        states.push(DesignState {
            title: checked_title(state.title, &id)?,
            screen: state.screen,
            destination: destination(&id, file, state.query, state.hash)?,
            id,
        });
    }
    let mut flow_ids = HashSet::new();
    let mut flows = Vec::with_capacity(manifest.flows.len());
    for flow in manifest.flows {
        let id = checked_id(flow.id, &mut flow_ids)?;
        if flow.steps.is_empty() || flow.steps.len() > MAX_STEPS {
            return Err(problem(format_args!(
                "needs 1 to {MAX_STEPS} steps in flow '{id}'"
            )));
        }
        if let Some(unknown) = flow.steps.iter().find(|step| !ids.contains(*step)) {
            return Err(problem(format_args!(
                "has a step '{unknown}' in flow '{id}' that is no screen or state"
            )));
        }
        flows.push(DesignFlow {
            title: checked_title(flow.title, &id)?,
            steps: flow.steps,
            id,
        });
    }
    Ok(ArtifactDesign {
        screens,
        states,
        flows,
    })
}

fn checked_id(id: String, seen: &mut HashSet<String>) -> Result<String, Error> {
    if id.is_empty()
        || id.len() > ID_LIMIT
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(problem(format_args!(
            "needs IDs of letters, digits, '-' and '_'; '{id}' is not one"
        )));
    }
    if !seen.insert(id.clone()) {
        return Err(problem(format_args!("uses the ID '{id}' twice")));
    }
    Ok(id)
}

fn checked_title(title: String, id: &str) -> Result<String, Error> {
    let title = title.trim();
    if title.is_empty()
        || title.chars().count() > TITLE_LIMIT
        || title.chars().any(char::is_control)
    {
        return Err(problem(format_args!(
            "needs a one-line title of at most {TITLE_LIMIT} characters for '{id}'"
        )));
    }
    Ok(title.to_owned())
}
