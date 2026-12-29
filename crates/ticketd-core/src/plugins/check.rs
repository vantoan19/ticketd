use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// A folder path is resolved in the CLI; an installed plugin name is exact.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckTarget {
    Name(String),
    Folder(PathBuf),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CheckReport {
    pub plugin: String,
    pub findings: Vec<CheckFinding>,
}

impl CheckReport {
    pub fn passed(&self) -> bool {
        !self
            .findings
            .iter()
            .any(|finding| finding.state != CheckState::Passed)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CheckFinding {
    pub connector: String,
    pub tool: Option<String>,
    pub state: CheckState,
    pub message: String,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    Passed,
    Skipped,
    Fix,
}

pub const CHECK_PART: &str = "plugin_check";

impl CheckTarget {
    pub fn command(&self) -> Result<crate::app_channel::AppCommand, serde_json::Error> {
        Ok(crate::app_channel::AppCommand::new(
            CHECK_PART,
            vec![serde_json::to_string(self)?],
        ))
    }

    pub fn from_words(words: &[String]) -> Option<Self> {
        let [target] = words else {
            return None;
        };
        let target = serde_json::from_str(target).ok()?;
        match &target {
            Self::Name(name) if !name.trim().is_empty() => Some(target),
            Self::Folder(folder) if folder.is_absolute() => Some(target),
            _ => None,
        }
    }
}
