//! Projects Turn evidence already admitted to the Chat. Recorded paths are labels.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use ticketd_chat_host::{
    FileTargets, RunAction, StepAction, StepOutcomeOverride, ToolEvidence, read_tool_patches,
    read_tool_steps,
};
use ticketd_core::{Chat, ChatFileDiff, ChatPatch, ChatTool, ChatToolState, recorded_diffs};

use super::{FILES_RECORD_NAME, FilesRecord, absolute, records};

#[derive(Debug, Serialize)]
pub struct TurnChangesView {
    files: Vec<TurnChangeFile>,
    commands: Vec<Option<String>>,
    incomplete: bool,
}

#[derive(Debug, Default, Serialize)]
struct TurnChangeFile {
    path: String,
    paths: Vec<String>,
    from: Option<String>,
    incomplete: bool,
    diffs: Vec<ChatFileDiff>,
}

#[derive(Default)]
struct FileHistory {
    file: TurnChangeFile,
    edits: Vec<Option<ChatPatch>>,
}

fn path_key(folder: &str, path: &str) -> String {
    let absolute = absolute(path, folder);
    #[cfg(windows)]
    let absolute = absolute
        .strip_prefix(r"\\?\")
        .unwrap_or(&absolute)
        .replace('\\', "/");
    // Resolve dot components lexically, including outside paths, with no filesystem probes.
    let mut clean = Vec::new();
    for component in absolute.split('/') {
        match component {
            "." => {}
            ".." if clean.last().is_some_and(|part| !matches!(*part, "" | "..")) => {
                clean.pop();
            }
            component => clean.push(component),
        }
    }
    clean.join("/")
}

fn file_index(
    files: &mut Vec<FileHistory>,
    by_path: &mut BTreeMap<String, usize>,
    folder: &str,
    path: &str,
) -> usize {
    let key = path_key(folder, path);
    let index = *by_path.entry(key).or_insert_with(|| {
        let index = files.len();
        files.push(FileHistory {
            file: TurnChangeFile {
                path: path.to_owned(),
                ..Default::default()
            },
            ..Default::default()
        });
        index
    });
    let aliases = &mut files[index].file.paths;
    if !aliases.iter().any(|alias| alias == path) {
        aliases.push(path.to_owned());
    }
    let open_path = absolute(path, folder);
    if !aliases.contains(&open_path) {
        aliases.push(open_path);
    }
    index
}

pub fn turn_changes(chat: &Chat, steps: &[ChatTool]) -> TurnChangesView {
    let folder = &chat.execution_folder;
    let mut files = Vec::new();
    let mut by_path = BTreeMap::new();
    let mut commands = BTreeSet::new();
    let mut incomplete = false;
    let mut report = None;
    for tool in steps {
        if let Some(files) =
            records::read::<FilesRecord>(&tool.name, FILES_RECORD_NAME, &tool.input)
        {
            report = Some(files);
            continue;
        }
        let mut patched = BTreeSet::new();
        for patch in read_tool_patches(&chat.harness, tool) {
            let index = file_index(&mut files, &mut by_path, folder, &patch.path);
            if let ChatPatch::Renamed { to, .. } = &patch.change {
                let old_key = path_key(folder, &patch.path);
                let new_key = path_key(folder, to);
                if new_key != old_key {
                    if let Some(other) = by_path.remove(&new_key) {
                        files[other].edits.push(None);
                        incomplete = true;
                    }
                    by_path.remove(&old_key);
                    by_path.insert(new_key, index);
                    file_index(&mut files, &mut by_path, folder, to);
                    let file = &mut files[index].file;
                    file.from.get_or_insert_with(|| file.path.clone());
                    file.path.clone_from(to);
                }
                patched.insert(path_key(folder, to));
            }
            patched.insert(path_key(folder, &patch.path));
            files[index].edits.push(Some(patch.change));
        }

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
                        commands.insert(Some(command.display));
                    }
                    continue;
                }
                if matches!(
                    step.action,
                    StepAction::Run(RunAction::CommandUnavailable { .. })
                ) {
                    commands.insert(None);
                }
            }
            if tool.state != ChatToolState::Completed {
                continue;
            }
            incomplete |= step.omitted_files.is_some();
            let targets = match step.action {
                StepAction::Edit { targets, .. } | StepAction::Create { targets, .. } => {
                    match targets {
                        FileTargets::Paths(paths) => paths,
                        FileTargets::Plan { .. } => continue,
                    }
                }
                StepAction::Delete { paths, .. } => paths,
                _ => continue,
            };
            for path in targets {
                if !patched.contains(&path_key(folder, &path)) {
                    let index = file_index(&mut files, &mut by_path, folder, &path);
                    files[index].edits.push(None);
                }
            }
        }
    }
    if let Some(report) = report {
        for file in report.files {
            let index = file_index(&mut files, &mut by_path, folder, &file.path);
            if !file.confirmed {
                files[index].edits.push(None);
            }
        }
    }

    TurnChangesView {
        files: files
            .into_iter()
            .map(|mut history| {
                history.file.incomplete |= history.edits.is_empty();
                history.file.incomplete |= history.edits.iter().any(Option::is_none);
                let mut group = Vec::new();
                for edit in history.edits.into_iter().chain([None]) {
                    if let Some(edit) = edit {
                        group.push(edit);
                        continue;
                    }
                    if !group.is_empty() {
                        let (diffs, incomplete) = recorded_diffs(&history.file.path, &group);
                        history.file.diffs.extend(diffs);
                        history.file.incomplete |= incomplete;
                        group.clear();
                    }
                }
                history.file
            })
            .collect(),
        commands: commands.into_iter().collect(),
        incomplete,
    }
}
