//! Preview and apply a template through the ordinary Workspace setup operations.
mod agents;
mod allow;
mod apply;
mod builder;
mod draft;
mod file;
mod library;
mod plan;
mod private;
mod save;
mod topics;

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{Error, SetupPreview, Workspace, workflows::outcomes};

pub use agents::{TemplateNeed, TemplateNeedKind};
pub use allow::{AgentMayDo, AgentsAllowed, AgentsQuestion};
pub(crate) use builder::limit_builder_chat;
pub use draft::TemplateMissing;
pub use file::{MAX_TEMPLATE_BYTES, Template, TemplateError};
pub(crate) use library::STORAGE;
pub use library::SavedTemplate;
pub use private::{PrivateKind, PrivateText};
pub use save::{TemplateFrom, TemplateSource};

/// The templates that ship with ticketd, each as the text of its file, so the
/// app and the command line read them the same way as any other file.
const BUILT_IN: &[&str] = &[
    include_str!("templates/built-in/software-development.ticketd.json"),
    include_str!("templates/built-in/product-manager.ticketd.json"),
    include_str!("templates/built-in/ui-designer.ticketd.json"),
    include_str!("templates/built-in/copywriter.ticketd.json"),
];

pub fn built_in_templates() -> &'static [&'static str] {
    BUILT_IN
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TemplatePart {
    Types,
    Workflows,
    Fields,
    Tags,
    Instructions,
    Agents,
    // Agents starting by themselves. Left out, every step is started by hand.
    Automations,
    Examples,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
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
    /// Where tickets of a type that takes a Workflow go: a mapping key from
    /// the preview to one of the statuses it offers. Others keep the closest.
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub moves: BTreeMap<String, String>,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct TemplateWriter<'a> {
    pub agent: Option<&'a str>,
    pub chat: Option<&'a str>,
    pub run: Option<&'a str>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TemplateEntry {
    pub part: TemplatePart,
    pub name: String,
    #[cfg_attr(feature = "desktop-bindings", ts(type = "unknown"))]
    pub detail: serde_json::Value,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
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
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<String>,
    pub setup: Option<SetupPreview>,
    // What the template's Agents use that may not be ready here.
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<TemplateNeed>,
    #[cfg_attr(feature = "desktop-bindings", ts(type = "Array<unknown>"))]
    pub examples: Vec<serde_json::Value>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TemplateApply {
    Applied(UsedTemplate),
    Review(TemplatePreview),
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsedTemplate {
    pub id: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    // The new Workflows, whose Agents can be asked about.
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workflows: Vec<String>,
    pub preview: TemplatePreview,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TemplateUndone {
    pub undone: String,
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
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
