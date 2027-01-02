//! The drafts of the template builder. Each change is saved as the draft's whole file;
//! core reads it and says what is still missing.

use serde::{Deserialize, Serialize};
use ticketd_core::{
    SavedTemplate, Template, TemplateFrom, TemplateMissing, TemplateSource, Workspace,
};

use crate::{BridgeFailure, open_workspace};

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub(crate) struct TemplateDraft {
    id: String,
    revision: i64,
    file: String,
    missing: Vec<TemplateMissing>,
    /// The Chat that builds this draft.
    chat_id: Option<String>,
    /// The draft before the changes its Chat made and nobody decided on.
    before: Option<String>,
}

impl TemplateDraft {
    fn new(workspace: &Workspace, saved: SavedTemplate) -> Result<Self, BridgeFailure> {
        // Only a builder's Chat is shown beside a draft: another Chat that made one is
        // not limited to it. A deleted Chat leaves room for a new one.
        let mut chat_id = saved.chat_id;
        if let Some(chat) = &chat_id
            && (workspace.chat(chat).is_err()
                || !workspace
                    .is_template_builder_chat(chat)
                    .map_err(BridgeFailure::from)?)
        {
            chat_id = None;
        }
        Ok(Self {
            file: saved.template.write().map_err(refused)?,
            before: saved
                .before
                .map(|before| before.write().map_err(refused))
                .transpose()?,
            chat_id,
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

/// A deleted draft, as `delete_template_draft` answered it.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Deserialize)]
pub(crate) struct RemovedDraft {
    id: String,
    revision: i64,
    chat_id: Option<String>,
    file: String,
    before: Option<String>,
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

fn drafts(workspace: &Workspace) -> Result<Vec<TemplateDraft>, BridgeFailure> {
    workspace
        .saved_templates()
        .map_err(BridgeFailure::from)?
        .into_iter()
        .filter(|saved| saved.draft)
        .map(|saved| TemplateDraft::new(workspace, saved))
        .collect()
}

fn save_draft(
    workspace: &mut Workspace,
    draft: Option<DraftRevision>,
    file: &str,
    before: Option<&str>,
) -> Result<TemplateDraftSave, BridgeFailure> {
    let template = Template::read_draft(file.as_bytes()).map_err(refused)?;
    let before = before
        .map(|before| Template::read_draft(before.as_bytes()).map_err(refused))
        .transpose()?;
    let saved = match &draft {
        Some(draft) => {
            workspace.review_template_draft((&draft.id, draft.revision), &template, before.as_ref())
        }
        None => workspace.save_template_draft(None, None, &template),
    };
    match saved {
        Ok(saved) => Ok(TemplateDraftSave::Saved {
            draft: TemplateDraft::new(workspace, saved)?,
        }),
        Err(error) => {
            // Refused for its revision: the draft is there, and somebody saved it since.
            let newer = draft.and_then(|read| {
                let current = workspace.saved_template(&read.id).ok()?;
                (current.draft && current.revision != read.revision).then_some(current)
            });
            match newer {
                Some(current) => Ok(TemplateDraftSave::Changed {
                    draft: TemplateDraft::new(workspace, current)?,
                }),
                None => Err(BridgeFailure::from(error)),
            }
        }
    }
}

/// Answers the draft it removed, with its Chat as it was kept, for Undo.
fn delete_draft(
    workspace: &mut Workspace,
    id: &str,
) -> Result<Option<TemplateDraft>, BridgeFailure> {
    let Some(removed) = workspace
        .delete_saved_template(id)
        .map_err(BridgeFailure::from)?
    else {
        return Ok(None);
    };
    let chat_id = removed.chat_id.clone();
    let mut draft = TemplateDraft::new(workspace, removed)?;
    draft.chat_id = chat_id;
    Ok(Some(draft))
}

fn restore_draft(workspace: &mut Workspace, draft: &RemovedDraft) -> Result<(), BridgeFailure> {
    let read = |file: &str| Template::read_draft(file.as_bytes()).map_err(refused);
    let before = draft.before.as_deref().map(read).transpose()?;
    workspace
        .restore_template_draft(
            &draft.id,
            draft.revision,
            draft.chat_id.as_deref(),
            &read(&draft.file)?,
            before.as_ref(),
        )
        .map_err(BridgeFailure::from)
}

fn draft_source(
    workspace: &Workspace,
    source: DraftSource,
    name: String,
) -> Result<String, BridgeFailure> {
    let source = match source {
        DraftSource::Everything => TemplateSource::Everything,
        DraftSource::Type { name } => TemplateSource::Type(name),
    };
    workspace
        .template_from(&TemplateFrom {
            source,
            name,
            audience: None,
            author: "Not given".into(),
        })
        .map_err(BridgeFailure::from)?
        .write()
        .map_err(refused)
}

#[tauri::command]
fn template_drafts() -> Result<Vec<TemplateDraft>, BridgeFailure> {
    drafts(&*open_workspace().map_err(BridgeFailure::from)?)
}

#[tauri::command]
fn save_template_draft(
    draft: Option<DraftRevision>,
    file: String,
    before: Option<String>,
) -> Result<TemplateDraftSave, BridgeFailure> {
    save_draft(
        &mut *open_workspace().map_err(BridgeFailure::from)?,
        draft,
        &file,
        before.as_deref(),
    )
}

#[tauri::command]
fn delete_template_draft(id: String) -> Result<Option<TemplateDraft>, BridgeFailure> {
    delete_draft(&mut *open_workspace().map_err(BridgeFailure::from)?, &id)
}

#[tauri::command]
fn restore_template_draft(draft: RemovedDraft) -> Result<(), BridgeFailure> {
    restore_draft(&mut *open_workspace().map_err(BridgeFailure::from)?, &draft)
}

/// A copy of what you set up, as the file a new draft starts from. It stays on this
/// computer; private texts are looked for when it is saved or shared.
#[tauri::command]
fn template_draft_source(source: DraftSource, name: String) -> Result<String, BridgeFailure> {
    draft_source(
        &*open_workspace().map_err(BridgeFailure::from)?,
        source,
        name,
    )
}

command_family![
    template_drafts: blocking,
    save_template_draft: blocking,
    delete_template_draft: blocking,
    restore_template_draft: blocking,
    template_draft_source: blocking,
];

#[cfg(test)]
mod tests {
    use super::*;

    fn revision(draft: &TemplateDraft) -> Option<DraftRevision> {
        Some(DraftRevision {
            id: draft.id.clone(),
            revision: draft.revision,
        })
    }

    #[test]
    fn a_draft_is_saved_read_back_guarded_and_deleted() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3"))?;
        let file = draft_source(&workspace, DraftSource::Everything, "Mine".into())
            .map_err(|failure| format!("{failure:?}"))?;
        let text = |failure: BridgeFailure| format!("{failure:?}");

        let TemplateDraftSave::Saved { draft: first } =
            save_draft(&mut workspace, None, &file, None).map_err(text)?
        else {
            return Err("the first save was not taken".into());
        };
        let listed = drafts(&workspace).map_err(text)?;
        assert_eq!(listed.len(), 1);
        assert_eq!((&listed[0].id, &listed[0].file), (&first.id, &first.file));

        let renamed = first.file.replace("\"Mine\"", "\"Ours\"");
        let TemplateDraftSave::Saved { draft: second } =
            save_draft(&mut workspace, revision(&first), &renamed, None).map_err(text)?
        else {
            return Err("the second save was not taken".into());
        };
        // The first revision is old now: nothing changes, and the newer draft answers.
        let TemplateDraftSave::Changed { draft: current } =
            save_draft(&mut workspace, revision(&first), &file, None).map_err(text)?
        else {
            return Err("a stale save was taken".into());
        };
        assert_eq!(
            (current.revision, &current.file),
            (second.revision, &second.file)
        );

        delete_draft(&mut workspace, &first.id).map_err(text)?;
        assert!(drafts(&workspace).map_err(text)?.is_empty());
        assert!(save_draft(&mut workspace, revision(&second), &renamed, None).is_err());
        Ok(())
    }
}
