use std::path::{Path, PathBuf};

use serde::Serialize;
use ticketd_core::{
    ChatGuidePreview, ChatInstructionProject, ChatLink, Document, EffectiveGuideSource,
    EffectiveWorkflowGuide, InstructionMode, InstructionTopic, ProjectInstructions,
    ProjectInstructionsSummary, ProjectWorkflowGuideChoice, Workspace, WorkspaceInstructions,
    WriteRequest, WriteResult,
};
use uuid::Uuid;

use crate::{BridgeFailure, open_workspace};

#[tauri::command]
fn create_topic_instructions(
    topic: ticketd_core::InstructionTopic,
    request_id: String,
) -> Result<Document, BridgeFailure> {
    match open_workspace().and_then(|mut w| {
        w.write(
            Some(&request_id),
            WriteRequest::CreateTopicInstructions { topic },
        )
    })? {
        WriteResult::Document(document) => Ok(document),
        _ => Err("Unexpected topic instructions result".into()),
    }
}

#[tauri::command]
fn workspace_instructions() -> Result<WorkspaceInstructions, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.instructions())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn create_workflow_guide(request_id: String) -> Result<Document, BridgeFailure> {
    match open_workspace()
        .and_then(|mut w| w.write(Some(&request_id), WriteRequest::CreateWorkflowGuide))?
    {
        WriteResult::Document(document) => Ok(document),
        _ => Err("Unexpected workflow guide result".into()),
    }
}

#[tauri::command]
fn choose_workflow_guide(id: Option<String>, request_id: String) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.write(Some(&request_id), WriteRequest::ChooseWorkflowGuide { id }))
        .map(|_| ())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn stop_workflow_guide(id: String, request_id: String) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.write(Some(&request_id), WriteRequest::StopWorkflowGuide { id }))
        .map(|_| ())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn duplicate_workflow_guide(id: String, request_id: String) -> Result<Document, BridgeFailure> {
    match open_workspace().and_then(|mut w| {
        w.write(
            Some(&request_id),
            WriteRequest::DuplicateWorkflowGuide { id },
        )
    })? {
        WriteResult::Document(document) => Ok(document),
        _ => Err("Unexpected workflow guide result".into()),
    }
}

#[derive(serde::Serialize)]
struct TrashedWorkflowGuide {
    was_active: bool,
    project_ids: Vec<String>,
}

#[tauri::command]
fn trash_workflow_guide(
    id: String,
    request_id: String,
) -> Result<TrashedWorkflowGuide, BridgeFailure> {
    match open_workspace()
        .and_then(|mut w| w.write(Some(&request_id), WriteRequest::TrashWorkflowGuide { id }))?
    {
        WriteResult::WorkflowGuideTrashed {
            was_active,
            project_ids,
        } => Ok(TrashedWorkflowGuide {
            was_active,
            project_ids,
        }),
        _ => Err("Unexpected workflow guide Trash result".into()),
    }
}

#[tauri::command]
fn undo_trash_workflow_guide(
    id: String,
    was_active: bool,
    project_ids: Vec<String>,
    request_id: String,
) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.write(
                Some(&request_id),
                WriteRequest::UndoTrashWorkflowGuide {
                    id,
                    was_active,
                    project_ids,
                },
            )
        })
        .map(|_| ())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
pub(crate) fn project_instructions(
    project_id: String,
) -> Result<ProjectInstructions, BridgeFailure> {
    Ok(open_workspace()?.project_instructions(&project_id)?)
}

#[tauri::command]
pub(crate) fn project_instructions_summaries(
    include_archived: bool,
) -> Result<Vec<ProjectInstructionsSummary>, BridgeFailure> {
    Ok(open_workspace()?.project_instructions_summaries(include_archived)?)
}

#[tauri::command]
pub(crate) fn create_project_topic_instructions(
    project_id: String,
    topic: InstructionTopic,
    body: Option<String>,
    mode: Option<InstructionMode>,
    request_id: String,
) -> Result<Document, BridgeFailure> {
    write_topic(
        &request_id,
        WriteRequest::CreateProjectTopicInstructions {
            project_id,
            topic,
            body: body.unwrap_or_default(),
            mode: mode.unwrap_or_default(),
        },
    )
}

#[tauri::command]
pub(crate) fn set_project_topic_mode(
    project_id: String,
    topic: InstructionTopic,
    document_id: String,
    mode: InstructionMode,
    request_id: String,
) -> Result<Document, BridgeFailure> {
    write_topic(
        &request_id,
        WriteRequest::SetProjectTopicMode {
            project_id,
            topic,
            mode,
            expected_document_id: Some(document_id),
        },
    )
}

fn write_topic(request_id: &str, request: WriteRequest) -> Result<Document, BridgeFailure> {
    match open_workspace()?.write(Some(request_id), request)? {
        WriteResult::Document(document) => Ok(document),
        _ => Err("Unexpected Project topic instructions result".into()),
    }
}

#[tauri::command]
pub(crate) fn choose_project_workflow_guide(
    project_id: String,
    choice: ProjectWorkflowGuideChoice,
    request_id: String,
) -> Result<(), BridgeFailure> {
    open_workspace()?.write(
        Some(&request_id),
        WriteRequest::ChooseProjectWorkflowGuide { project_id, choice },
    )?;
    Ok(())
}

#[derive(Serialize)]
struct GuideLabel {
    id: String,
    title: String,
}

#[derive(Serialize)]
pub(crate) struct ChatWorkflowGuidePreview {
    guide: Option<GuideLabel>,
    source: EffectiveGuideSource,
    workspace_guide_title: Option<String>,
    project: Option<ChatInstructionProject>,
}

#[tauri::command]
pub(crate) fn preview_chat_workflow_guide(
    folder: Option<PathBuf>,
    worktree_id: Option<Uuid>,
    new_worktree: bool,
    links: Vec<ChatLink>,
) -> Result<ChatWorkflowGuidePreview, BridgeFailure> {
    let workspace = open_workspace()?;
    preview(
        &workspace,
        folder.as_deref(),
        worktree_id,
        new_worktree,
        &links,
    )
}

fn preview(
    workspace: &Workspace,
    folder: Option<&Path>,
    worktree_id: Option<Uuid>,
    new_worktree: bool,
    links: &[ChatLink],
) -> Result<ChatWorkflowGuidePreview, BridgeFailure> {
    // A Scratch Chat runs beside the Workspace file. Its location can itself
    // be inside a registered checkout.
    let scratch = (folder.is_none() && worktree_id.is_none())
        .then(|| crate::chats::managed_chat_folders(workspace))
        .transpose()?;
    let folder = folder.or(scratch.as_deref());
    let preview =
        workspace.preview_chat_workflow_guide(folder, worktree_id, new_worktree, links)?;
    let guide_title = preview.effective.guide_title();
    let ChatGuidePreview {
        effective:
            EffectiveWorkflowGuide {
                guide,
                source,
                workspace_guide_title,
            },
        project,
    } = preview;
    Ok(ChatWorkflowGuidePreview {
        guide: guide.zip(guide_title).map(|(document, title)| GuideLabel {
            id: document.id,
            title,
        }),
        source,
        workspace_guide_title,
        project,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{json, to_value};
    use ticketd_core::{ChatLinkKind, DocumentPatch, NewManagedWorktree};

    use super::*;
    use crate::worktree_git;

    #[test]
    fn the_draft_preview_sends_a_worktrees_guide_source_and_keeps_markdown_in_core() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let other_folder = dir.path().join("umbrella");
        let repository = other_folder.join("billing");
        std::fs::create_dir_all(&repository).unwrap();
        worktree_git::git(&repository, &["init", "-b", "main"]);
        worktree_git::git(
            &repository,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.test",
                "commit",
                "--allow-empty",
                "--no-gpg-sign",
                "-m",
                "first",
            ],
        );
        let project = workspace
            .create_project("Billing", repository.to_str().unwrap())
            .unwrap();
        let checkout = workspace
            .create_managed_worktree(
                Uuid::new_v4(),
                &repository,
                None,
                &NewManagedWorktree {
                    base_ref: "refs/heads/main".into(),
                    branch: "ticketd/billing".into(),
                },
            )
            .unwrap();
        let other = workspace
            .create_project("Accounting", other_folder.to_str().unwrap())
            .unwrap();

        let make_guide = |workspace: &mut Workspace, title: &str| {
            let WriteResult::Document(document) = workspace
                .write(None, WriteRequest::CreateWorkflowGuide)
                .unwrap()
            else {
                unreachable!("creating a guide returns its Document");
            };
            workspace
                .change_document(
                    &document.id,
                    DocumentPatch {
                        title: Some(Some(title.into())),
                        body: Some("Saved guidance".into()),
                        ..Default::default()
                    },
                )
                .unwrap()
        };
        let default = make_guide(&mut workspace, "Workspace workflow");
        let guide = make_guide(&mut workspace, "Billing workflow");
        workspace
            .choose_project_workflow_guide(
                &project.id,
                &ProjectWorkflowGuideChoice::Guide(guide.id.clone()),
            )
            .unwrap();
        let links = [ChatLink {
            kind: ChatLinkKind::Project,
            id: other.id.clone(),
        }];
        let draft = |workspace: &Workspace| {
            to_value(
                preview(
                    workspace,
                    Some(&checkout.path),
                    Some(checkout.id),
                    false,
                    &links,
                )
                .unwrap(),
            )
            .unwrap()
        };
        assert_eq!(
            draft(&workspace),
            json!({
                "guide": { "id": guide.id, "title": "Billing workflow" },
                "source": {
                    "kind": "project",
                    "project_id": project.id,
                    "project_name": "Billing",
                },
                "workspace_guide_title": "Workspace workflow",
                "project": { "id": project.id, "name": "Billing", "matched_by": "worktree" },
            })
        );
        let planned = preview(&workspace, Some(&repository), None, true, &links).unwrap();
        assert_eq!(to_value(planned).unwrap(), draft(&workspace));
        let ordinary = preview(&workspace, Some(&repository), None, false, &links).unwrap();
        assert_eq!(ordinary.project.unwrap().id, other.id);
        let path_only = preview(&workspace, Some(&checkout.path), None, false, &links).unwrap();
        assert_eq!(to_value(path_only).unwrap(), draft(&workspace));
        workspace
            .choose_project_workflow_guide(&project.id, &ProjectWorkflowGuideChoice::None)
            .unwrap();
        assert_eq!(
            draft(&workspace),
            json!({
                "guide": null,
                "source": {
                    "kind": "project_none",
                    "project_id": project.id,
                    "project_name": "Billing",
                },
                "workspace_guide_title": "Workspace workflow",
                "project": { "id": project.id, "name": "Billing", "matched_by": "worktree" },
            })
        );
        workspace.set_project_archived(&project.id, true).unwrap();
        assert_eq!(
            draft(&workspace),
            json!({
                "guide": { "id": default.id, "title": "Workspace workflow" },
                "source": { "kind": "workspace" },
                "workspace_guide_title": "Workspace workflow",
                "project": { "id": other.id, "name": other.name, "matched_by": "linked_project" },
            })
        );
    }

    #[test]
    fn the_draft_and_saved_scratch_folder_have_the_same_project_scope() {
        use ticketd_core::NewChat;

        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let checkout = workspace
            .create_project("Local project", dir.path().to_str().unwrap())
            .unwrap();
        workspace
            .choose_project_workflow_guide(&checkout.id, &ProjectWorkflowGuideChoice::None)
            .unwrap();
        let draft = preview(&workspace, None, None, false, &[]).unwrap();
        let scratch = crate::chats::managed_chat_folders(&workspace)
            .unwrap()
            .join(Uuid::new_v4().to_string());
        std::fs::create_dir_all(&scratch).unwrap();
        let chat = workspace
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: scratch.to_str().unwrap().into(),
                    folder_managed: true,
                    links: Vec::new(),
                },
            )
            .unwrap();

        let on_disk = workspace.resolve_chat_project(&chat.id).unwrap().unwrap();
        assert_eq!(
            draft.source,
            EffectiveGuideSource::ProjectNone {
                project_id: on_disk.id,
                project_name: "Local project".into(),
            }
        );
    }
}

command_family![
    create_topic_instructions: blocking,
    workspace_instructions: blocking,
    project_instructions: blocking,
    project_instructions_summaries: blocking,
    create_project_topic_instructions: blocking,
    set_project_topic_mode: blocking,
    choose_project_workflow_guide: blocking,
    preview_chat_workflow_guide: blocking,
    create_workflow_guide: blocking,
    choose_workflow_guide: blocking,
    stop_workflow_guide: blocking,
    duplicate_workflow_guide: blocking,
    trash_workflow_guide: blocking,
    undo_trash_workflow_guide: blocking,
];
