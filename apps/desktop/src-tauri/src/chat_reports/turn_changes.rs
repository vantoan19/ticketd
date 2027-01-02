//! Normalize Harness and host report evidence without looking at the working tree.

use ticketd_chat_host::{
    FileTargets, RunAction, StepAction, StepOutcomeOverride, ToolEvidence, read_tool_patches,
    read_tool_steps,
};
use ticketd_core::chat_changes::{self, StepChanges};
pub use ticketd_core::chat_changes::{TurnChangesView, from_git};
use ticketd_core::{Chat, ChatFileDiffKind, ChatTool, ChatToolState, Error};

use super::{FILES_RECORD_NAME, FilesRecord, records};

pub fn comparison(
    chat: &Chat,
    steps: &[ChatTool],
    tool_id: Option<&str>,
    scope: Option<&str>,
) -> Result<TurnChangesView, Error> {
    chat_changes::comparison(chat, steps, tool_id, scope, |tool| evidence(chat, tool))
}

fn evidence(chat: &Chat, tool: &ChatTool) -> StepChanges {
    if let Some(report) = records::read::<FilesRecord>(&tool.name, FILES_RECORD_NAME, &tool.input) {
        return StepChanges {
            reports: report
                .files
                .into_iter()
                .map(|file| (file.path, file.confirmed))
                .collect(),
            ..Default::default()
        };
    }
    let folder = &chat.execution_folder;
    let mut evidence = StepChanges {
        patches: read_tool_patches(&chat.harness, tool),
        ..Default::default()
    };
    for step in read_tool_steps(
        &chat.harness,
        ToolEvidence {
            name: &tool.name,
            input: &tool.input,
            output: tool.output.as_deref(),
            state: tool.state,
            working_directory: folder,
        },
    ) {
        if step.outcome == Some(StepOutcomeOverride::Declined) {
            continue;
        }
        if tool.state != ChatToolState::Running
            && !matches!(step.action, StepAction::Read(_) | StepAction::Search { .. })
        {
            if let Some(command) = step.command {
                if command.ticketd_calls.is_none() {
                    evidence.commands.push(Some(command.display));
                }
                continue;
            }
            if matches!(
                step.action,
                StepAction::Run(RunAction::CommandUnavailable { .. })
            ) {
                evidence.commands.push(None);
            }
        }
        if tool.state != ChatToolState::Completed {
            continue;
        }
        evidence.incomplete |= step.omitted_files.is_some();
        let (targets, change) = match step.action {
            StepAction::Edit {
                targets: FileTargets::Paths(paths),
                ..
            } => (paths, None),
            StepAction::Create {
                targets: FileTargets::Paths(paths),
                ..
            } => (paths, Some(ChatFileDiffKind::Added)),
            StepAction::Delete { paths, .. } => (paths, Some(ChatFileDiffKind::Deleted)),
            _ => continue,
        };
        evidence
            .targets
            .extend(targets.into_iter().map(|path| (path, change)));
    }
    evidence
}
