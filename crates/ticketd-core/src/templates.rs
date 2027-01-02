//! Preview and apply a template through the ordinary Workspace setup operations.
mod apply;
mod file;
mod library;
mod plan;
mod private;
mod save;

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{Error, SetupPreview, Workspace, workflows::outcomes};

pub use file::{MAX_TEMPLATE_BYTES, Template, TemplateError};
pub(crate) use library::STORAGE;
pub use library::SavedTemplate;
pub use private::{PrivateKind, PrivateText};
pub use save::{TemplateFrom, TemplateSource};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TemplatePart {
    Types,
    Workflows,
    Fields,
    Tags,
    Instructions,
    Agents,
    Examples,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateChoice {
    pub project: Option<String>,
    #[serde(default)]
    pub without: BTreeSet<TemplatePart>,
    #[serde(default)]
    pub take: BTreeSet<String>,
    #[serde(default)]
    pub rename_fields: BTreeMap<String, String>,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct TemplateWriter<'a> {
    pub agent: Option<&'a str>,
    pub chat: Option<&'a str>,
    pub run: Option<&'a str>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TemplateEntry {
    pub part: TemplatePart,
    pub name: String,
    pub detail: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TemplatePreview {
    pub name: String,
    pub basis: String,
    pub project: Option<String>,
    pub added: Vec<TemplateEntry>,
    pub existing: Vec<TemplateEntry>,
    pub unavailable: Vec<TemplateEntry>,
    pub conflicts: Vec<TemplateEntry>,
    pub omitted: BTreeSet<TemplatePart>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<String>,
    pub setup: Option<SetupPreview>,
    pub examples: Vec<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TemplateApply {
    Applied(UsedTemplate),
    Review(TemplatePreview),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsedTemplate {
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub preview: TemplatePreview,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TemplateUndone {
    pub undone: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<String>,
}

/// Ordinary tag appearance files describe a named tag without an absence marker.
const TAG_SYNC_NOTICE: &str = "Undo removes unused added tags here. If their appearances have synced, another Workspace can still show those tag names among Other tags.";

fn refusal(message: impl Into<String>) -> Error {
    Error::Template(message.into())
}

impl TemplateWriter<'_> {
    pub fn require_person(self) -> Result<(), Error> {
        if [self.agent, self.chat, self.run]
            .into_iter()
            .flatten()
            .any(|value| !value.trim().is_empty())
        {
            return Err(person_only());
        }
        Ok(())
    }
}

fn person_only() -> Error {
    refusal("A person adds or undoes a template. Ask them to review the preview.")
}

impl Workspace {
    pub fn check_template_writer(&self, writer: TemplateWriter<'_>) -> Result<(), Error> {
        writer.require_person()?;
        if !outcomes::person_decides(&self.connection, None)? {
            return Err(person_only());
        }
        Ok(())
    }

    pub fn preview_template(
        &self,
        template: &Template,
        choice: &TemplateChoice,
    ) -> Result<TemplatePreview, Error> {
        self.read(|workspace| Ok(plan::build(workspace, template, choice, None)?.preview))
    }

    pub fn use_template(
        &mut self,
        request_id: &str,
        template: &Template,
        choice: &TemplateChoice,
        basis: &str,
    ) -> Result<TemplateApply, Error> {
        self.use_template_as(
            request_id,
            template,
            choice,
            basis,
            TemplateWriter::default(),
        )
    }

    pub fn use_template_as(
        &mut self,
        request_id: &str,
        template: &Template,
        choice: &TemplateChoice,
        basis: &str,
        writer: TemplateWriter<'_>,
    ) -> Result<TemplateApply, Error> {
        self.check_template_writer(writer)?;
        apply::use_template(self, request_id, template, choice, basis)
    }

    pub fn undo_template(&mut self, request_id: &str, used: &str) -> Result<TemplateUndone, Error> {
        self.undo_template_as(request_id, used, TemplateWriter::default())
    }

    pub fn undo_template_as(
        &mut self,
        request_id: &str,
        used: &str,
        writer: TemplateWriter<'_>,
    ) -> Result<TemplateUndone, Error> {
        self.check_template_writer(writer)?;
        apply::undo_template(self, request_id, used)
    }
}
