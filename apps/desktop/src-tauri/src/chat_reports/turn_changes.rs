//! Projects Turn evidence already admitted to the Chat. Recorded paths are labels.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde::Serialize;
use ticketd_chat_host::{
    FileTargets, RunAction, StepAction, StepOutcomeOverride, ToolEvidence, read_tool_patches,
    read_tool_steps,
};
use ticketd_core::{
    Chat, ChatFileDiff, ChatFileDiffKind, ChatGitComparison, ChatPatch, ChatTool, ChatToolState,
    Error, GitChanges, GitComparisonScope, recorded_diffs,
};

use super::{FILES_RECORD_NAME, FilesRecord, absolute, records};

#[derive(Debug, Serialize)]
pub struct TurnChangesView {
    files: Vec<TurnChangeFile>,
    commands: Vec<Option<String>>,
    incomplete: bool,
    choices: Vec<ComparisonChoice>,
    selected: String,
}

#[derive(Debug, Serialize)]
pub struct ComparisonChoice {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Default, Serialize)]
struct TurnChangeFile {
    path: String,
    paths: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    anchor: Option<String>,
    from: Option<String>,
    incomplete: bool,
    diffs: Vec<ChatFileDiff>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    changed_again: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    change: Option<ChatFileDiffKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fold_reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pictures: Option<TurnChangePictures>,
}

#[derive(Debug, Serialize)]
struct TurnChangePictures {
    before: String,
    after: String,
}

fn order_files(files: &mut [TurnChangeFile]) {
    for file in files.iter_mut() {
        let path = file.path.to_ascii_lowercase();
        let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
        let extension = name.rsplit_once('.').map(|(_, extension)| extension);
        file.fold_reason = if matches!(
            extension,
            Some("woff" | "woff2" | "otf" | "ttf" | "eot" | "ttc")
        ) {
            Some("font")
        } else if matches!(extension, Some("lock"))
            || matches!(
                name,
                "package-lock.json"
                    | "npm-shrinkwrap.json"
                    | "pnpm-lock.yaml"
                    | "packages.lock.json"
                    | "deno.lock"
            )
        {
            Some("lock_file")
        } else if path
            .split(['/', '\\'])
            .any(|part| matches!(part, "dist" | "generated" | "__generated__"))
            || [
                ".generated.ts",
                ".g.dart",
                ".pb.go",
                ".min.js",
                ".min.css",
                ".js.map",
                ".css.map",
            ]
            .iter()
            .any(|suffix| name.ends_with(suffix))
        {
            Some("generated")
        } else {
            None
        };
    }
    files.sort_by_key(|file| file.fold_reason.is_some());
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
    step: &str,
) -> usize {
    let key = path_key(folder, path);
    let index = *by_path.entry(key).or_insert_with(|| {
        let index = files.len();
        files.push(FileHistory {
            file: TurnChangeFile {
                path: path.to_owned(),
                anchor: Some(format!("{step}:{path}")),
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

fn turn_changes(chat: &Chat, steps: &[&ChatTool]) -> TurnChangesView {
    let folder = &chat.execution_folder;
    let mut files = Vec::new();
    let mut by_path = BTreeMap::new();
    let mut commands = BTreeSet::new();
    let mut incomplete = false;
    for tool in steps {
        if let Some(report) =
            records::read::<FilesRecord>(&tool.name, FILES_RECORD_NAME, &tool.input)
        {
            for file in report.files {
                let index = file_index(&mut files, &mut by_path, folder, &file.path, &tool.id);
                if !file.confirmed {
                    files[index].edits.push(None);
                }
            }
            continue;
        }
        let mut patched = BTreeSet::new();
        for patch in read_tool_patches(&chat.harness, tool) {
            let index = file_index(&mut files, &mut by_path, folder, &patch.path, &tool.id);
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
                    file_index(&mut files, &mut by_path, folder, to, &tool.id);
                    let file = &mut files[index].file;
                    file.from.get_or_insert_with(|| file.path.clone());
                    file.path.clone_from(to);
                }
                patched.insert(path_key(folder, to));
            }
            patched.insert(path_key(folder, &patch.path));
            files[index].file.change = None;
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
            for path in targets {
                if !patched.contains(&path_key(folder, &path)) {
                    let index = file_index(&mut files, &mut by_path, folder, &path, &tool.id);
                    files[index].edits.push(None);
                    files[index].file.change = change;
                }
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
        choices: Vec::new(),
        selected: String::new(),
    }
}

fn same_turn(left: &ChatTool, right: &ChatTool) -> bool {
    left.id == right.id || (left.turn_id.is_some() && left.turn_id == right.turn_id)
}

pub fn comparison(
    chat: &Chat,
    steps: &[ChatTool],
    tool_id: Option<&str>,
    scope: Option<&str>,
) -> Result<TurnChangesView, Error> {
    let source = tool_id
        .map(|id| {
            steps
                .iter()
                .find(|step| step.id == id)
                .ok_or_else(|| Error::Chat("This Step could not be found in the Chat.".into()))
        })
        .transpose()?;
    let mut turns: Vec<&ChatTool> = Vec::new();
    let mut seen = HashSet::new();
    for step in steps {
        if seen.insert((step.turn_id.as_deref().unwrap_or(&step.id), &step.owner)) {
            turns.push(step);
        }
    }
    let latest = turns.last().copied();
    let selected_turn = source
        .and_then(|step| {
            turns
                .iter()
                .copied()
                .find(|turn| same_turn(turn, step) && turn.owner == step.owner)
        })
        .or(latest);
    let default =
        selected_turn.map_or_else(|| "chat".to_owned(), |step| format!("turn:{}", step.id));
    let selected = scope.unwrap_or(&default);
    let mut choices: Vec<ComparisonChoice> = turns
        .iter()
        .enumerate()
        .rev()
        .map(|(index, step)| {
            let label = if chat
                .active_turn
                .as_ref()
                .is_some_and(|active| step.turn_id.as_deref() == Some(&active.id))
            {
                "This Turn".to_owned()
            } else if latest.is_some_and(|last| last.id == step.id) {
                "Last Turn".to_owned()
            } else {
                format!("Turn {}", index + 1)
            };
            ComparisonChoice {
                id: format!("turn:{}", step.id),
                label,
            }
        })
        .collect();
    choices.push(ComparisonChoice {
        id: "chat".into(),
        label: "Whole Chat".into(),
    });
    let git = ChatGitComparison::open(std::path::Path::new(&chat.execution_folder));
    if let Ok(Some(git)) = &git {
        choices.push(ComparisonChoice {
            id: "uncommitted".into(),
            label: "Not committed".into(),
        });
        if let Ok(Some(base)) = git.branch_base() {
            choices.push(ComparisonChoice {
                id: "branch".into(),
                label: format!("Branch · {}", base.label),
            });
        }
        for commit in git.commits().unwrap_or_default() {
            choices.push(ComparisonChoice {
                label: format!("{} · {}", &commit.id[..7], commit.subject),
                id: format!("commit:{}", commit.id),
            });
        }
    }

    let mut changes = if selected == "chat" {
        turn_changes(chat, &steps.iter().collect::<Vec<_>>())
    } else if let Some(id) = selected.strip_prefix("turn:") {
        let step = turns
            .iter()
            .copied()
            .find(|turn| turn.id == id)
            .ok_or_else(|| Error::Chat("This Turn is no longer available.".into()))?;
        let selected_steps = steps
            .iter()
            .filter(|other| same_turn(step, other) && step.owner == other.owner)
            .collect::<Vec<_>>();
        let mut changes = turn_changes(chat, &selected_steps);
        let later_steps = steps
            .iter()
            .filter(|other| other.position > step.position && !same_turn(step, other))
            .collect::<Vec<_>>();
        if !changes.files.is_empty() && !later_steps.is_empty() {
            let later = turn_changes(chat, &later_steps);
            let paths = later
                .files
                .iter()
                .flat_map(|file| &file.paths)
                .map(|path| path_key(&chat.execution_folder, path))
                .collect::<BTreeSet<_>>();
            for file in &mut changes.files {
                file.changed_again = file
                    .paths
                    .iter()
                    .any(|path| paths.contains(&path_key(&chat.execution_folder, path)));
            }
        }
        changes
    } else {
        let git =
            git?.ok_or_else(|| Error::Chat("The Chat's Git repository is unavailable.".into()))?;
        let scope = match selected {
            "uncommitted" => GitComparisonScope::Uncommitted,
            "branch" => GitComparisonScope::Branch,
            _ => GitComparisonScope::Commit(
                selected
                    .strip_prefix("commit:")
                    .ok_or_else(|| Error::Chat("Unknown comparison.".into()))?,
            ),
        };
        from_git(git.read(scope)?, &chat.execution_folder)
    };
    if !choices.iter().any(|choice| choice.id == selected)
        && let Some(id) = selected.strip_prefix("commit:")
    {
        choices.push(ComparisonChoice {
            id: selected.to_owned(),
            label: format!("Commit {id}"),
        });
    }
    changes.choices = choices;
    changes.selected = selected.to_owned();
    order_files(&mut changes.files);
    Ok(changes)
}

pub fn from_git(changes: GitChanges, folder: &str) -> TurnChangesView {
    let mut files = changes
        .files
        .into_iter()
        .map(|file| {
            let path = file.path;
            let mut paths = vec![path.clone(), absolute(&path, folder)];
            if let Some(from) = &file.from {
                paths.extend([from.clone(), absolute(from, folder)]);
            }
            TurnChangeFile {
                paths,
                path,
                incomplete: file.diff.is_none(),
                diffs: file.diff.into_iter().collect(),
                from: file.from,
                change: file.change,
                pictures: file
                    .pictures
                    .map(|[before, after]| TurnChangePictures { before, after }),
                ..Default::default()
            }
        })
        .collect::<Vec<_>>();
    order_files(&mut files);
    TurnChangesView {
        files,
        commands: Vec::new(),
        incomplete: changes.incomplete,
        choices: Vec::new(),
        selected: "commit".to_owned(),
    }
}
