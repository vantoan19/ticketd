//! The drafts of the template builder. Each change is saved as the draft's whole file;
//! core reads it and says what is still missing.

use serde::{Deserialize, Serialize};
use ticketd_core::{SavedTemplate, Template, TemplateFrom, TemplateMissing, TemplateSource};

use crate::{BridgeFailure, open_workspace};

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub(crate) struct TemplateDraft {
    id: String,
    revision: i64,
    file: String,
    missing: Vec<TemplateMissing>,
}

impl TemplateDraft {
    fn new(saved: SavedTemplate) -> Result<Self, BridgeFailure> {
        Ok(Self {
            file: saved.template.write().map_err(refused)?,
            id: saved.id,
            revision: saved.revision,
            missing: saved.missing,
        })
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Deserialize)]
pub(crate) struct DraftRevision {
    id: String,
    revision: i64,
}

/// Whether a save was taken. Somebody else, such as the draft's Chat, may have saved it
/// since the window read it: then nothing changes and the answer is the draft as it is.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum TemplateDraftSave {
    Saved { draft: TemplateDraft },
    Changed { draft: TemplateDraft },
}

/// What a draft copies from this Workspace.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum DraftSource {
    Everything,
    Type { name: String },
}

fn refused(error: impl std::fmt::Display) -> BridgeFailure {
    BridgeFailure::from(error.to_string())
}

#[tauri::command]
fn template_drafts() -> Result<Vec<TemplateDraft>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.saved_templates())
        .map_err(BridgeFailure::from)?
        .into_iter()
        .filter(|saved| saved.draft)
        .map(TemplateDraft::new)
        .collect()
}

#[tauri::command]
fn save_template_draft(
    draft: Option<DraftRevision>,
    file: String,
) -> Result<TemplateDraftSave, BridgeFailure> {
    let template = Template::read_draft(file.as_bytes()).map_err(refused)?;
    let mut workspace = open_workspace().map_err(BridgeFailure::from)?;
    let over = draft
        .as_ref()
        .map(|draft| (draft.id.as_str(), draft.revision));
    match workspace.save_template_draft(over, None, &template) {
        Ok(saved) => Ok(TemplateDraftSave::Saved {
            draft: TemplateDraft::new(saved)?,
        }),
        Err(error) => {
            // Refused for its revision: the draft is there, and somebody saved it since.
            let newer = draft.and_then(|read| {
                let current = workspace.saved_template(&read.id).ok()?;
                (current.draft && current.revision != read.revision).then_some(current)
            });
            match newer {
                Some(current) => Ok(TemplateDraftSave::Changed {
                    draft: TemplateDraft::new(current)?,
                }),
                None => Err(BridgeFailure::from(error)),
            }
        }
    }
}

#[tauri::command]
fn delete_template_draft(id: String) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.delete_saved_template(&id))
        .map_err(BridgeFailure::from)
}

/// A copy of what you set up, as the file a new draft starts from. It stays on this
/// computer; private texts are looked for when it is saved or shared.
#[tauri::command]
fn template_draft_source(source: DraftSource, name: String) -> Result<String, BridgeFailure> {
    let source = match source {
        DraftSource::Everything => TemplateSource::Everything,
        DraftSource::Type { name } => TemplateSource::Type(name),
    };
    open_workspace()
        .and_then(|workspace| {
            workspace.template_from(&TemplateFrom {
                source,
                name,
                audience: None,
                author: "Not given".into(),
            })
        })
        .map_err(BridgeFailure::from)?
        .write()
        .map_err(refused)
}

command_family![
    template_drafts: blocking,
    save_template_draft: blocking,
    delete_template_draft: blocking,
    template_draft_source: blocking,
];
