//! Reads the Claude Code evidence kept in a Chat, independently of its adapter.

use serde_json::Value;
use ticketd_core::{ChatFileDiff, ChatFilePatch, ChatPatch, ChatToolState, recorded_diffs};

use crate::tool_steps::{
    CommandFacts, FileTargets, LineCounts, ReadAction, ReadTarget, SearchScope, SearchTarget,
    StepAction, StepOutcomeOverride, ToolEvidence, ToolStep, WebAction, shell_step,
};

const NOTHING_FOUND: [&str; 2] = ["No files found", "No matches found"];
const WRITE_CREATED: &str = "File created successfully at:";

pub(crate) fn read_patches(input: &str) -> Vec<ChatFilePatch> {
    fn recorded(input: &str) -> Option<ChatFilePatch> {
        let input: Value = serde_json::from_str(input).ok()?;
        let patch = input.get("ticketd_patch")?;
        Some(ChatFilePatch {
            path: patch.get("path")?.as_str()?.to_owned(),
            change: ChatPatch::Unified(patch.get("diff")?.as_str()?.to_owned()),
        })
    }
    recorded(input).into_iter().collect()
}

pub(super) fn proposed_edits(name: &str, input: &Value) -> Option<Vec<ChatFileDiff>> {
    let edits = match name {
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => {
            preview_edit(name, input).unwrap_or_default()
        }
        _ => return None,
    };
    Some(edits)
}

fn preview_edit(name: &str, input: &Value) -> Option<Vec<ChatFileDiff>> {
    let path = input["file_path"]
        .as_str()
        .filter(|path| !path.trim().is_empty())?;
    if input.to_string().len() > crate::contract::MAX_PROPOSED_EDIT_BYTES {
        return None;
    }
    let replacement = |edit: &Value| {
        if !matches!(edit.get("replace_all"), None | Some(Value::Bool(false))) {
            return None;
        }
        Some(ChatPatch::Snapshot {
            before: edit["old_string"].as_str()?.to_owned(),
            after: edit["new_string"].as_str()?.to_owned(),
        })
    };
    let patches = match name {
        "Edit" => vec![replacement(input)?],
        "Write" => vec![ChatPatch::Added(input["content"].as_str()?.to_owned())],
        "MultiEdit" => input["edits"]
            .as_array()?
            .iter()
            .map(replacement)
            .collect::<Option<_>>()?,
        _ => return None,
    };
    patches
        .into_iter()
        .map(|patch| {
            let (mut diffs, incomplete) = recorded_diffs(path, &[patch]);
            let mut diff = diffs.pop()?;
            if incomplete || diff.binary {
                return None;
            }
            // Claude sends exactly what Write will put there, but no original contents.
            if name == "Write" {
                diff.baseline_missing = true;
                diff.change = None;
            }
            Some(diff)
        })
        .collect()
}

/// The Design tool as Claude Code names a tool of a server (ADR 0081).
pub(super) const DESIGN_CALL: &str = "mcp__ticketd_design__ticketd_design";

/// The draft tool of the Chat that builds a template (ADR 0119), named the same way.
const DRAFT_CALL: &str = "mcp__ticketd_draft__ticketd_draft";

/// Reads one Claude Code tool call from current or saved history.
pub fn read_claude_steps(mut evidence: ToolEvidence<'_>) -> Vec<ToolStep> {
    let needs_input = evidence.state == ChatToolState::Failed
        || matches!(
            evidence.name,
            "Bash"
                | "PowerShell"
                | "Read"
                | "LS"
                | "Grep"
                | "Glob"
                | "Edit"
                | "MultiEdit"
                | "NotebookEdit"
                | "Write"
                | "WebSearch"
                | "WebFetch"
                | DESIGN_CALL
                | DRAFT_CALL
        );
    let input = if needs_input {
        serde_json::from_str::<Value>(evidence.input).ok()
    } else {
        None
    };
    let value = |name: &str| input.as_ref().and_then(|input| input.get(name));
    let field = |name: &str| value(name).and_then(Value::as_str);
    let number = |name: &str| value(name).and_then(Value::as_i64);
    let declined = evidence.state == ChatToolState::Failed && field("status") == Some("declined");
    if declined {
        evidence.state = ChatToolState::Declined;
    }

    let step = match evidence.name {
        "Bash" | "PowerShell" if let Some(command) = field("command") => {
            let exit_code = number("exitCode");
            let mut step = shell_step(
                evidence,
                command,
                CommandFacts {
                    exit_code,
                    duration_ms: number("durationMs"),
                    timed_out: evidence.state == ChatToolState::Failed && exit_code == Some(124),
                    ..CommandFacts::default()
                },
            );
            // Claude Code describes most commands in its own words.
            step.description = field("description")
                .map(str::trim)
                .filter(|description| !description.is_empty())
                .map(str::to_owned);
            step
        }
        "Read" => {
            let lines = number("limit")
                .filter(|limit| *limit > 0)
                .and_then(|limit| {
                    let first = number("offset").unwrap_or(1).max(1);
                    let last = first.checked_add(limit - 1)?;
                    Some((u32::try_from(first).ok()?, u32::try_from(last).ok()?))
                });
            StepAction::Read(ReadAction::Files(
                field("file_path")
                    .map(|path| ReadTarget {
                        path: path.to_owned(),
                        lines,
                    })
                    .into_iter()
                    .collect(),
            ))
            .into()
        }
        "LS" => StepAction::Read(ReadAction::List(
            field("path").into_iter().map(str::to_owned).collect(),
        ))
        .into(),
        "Grep" | "Glob" => {
            let scope = field("path")
                .map(|path| SearchScope::Path(path.to_owned()))
                .or_else(|| field("glob").map(|glob| SearchScope::Pattern(glob.to_owned())));
            let no_matches = evidence.state == ChatToolState::Completed
                && evidence.output.is_none_or(|output| {
                    let output = output.trim();
                    output.is_empty() || NOTHING_FOUND.iter().any(|said| output.starts_with(said))
                });
            StepAction::Search {
                targets: field("pattern")
                    .map(|query| SearchTarget {
                        query: query.to_owned(),
                        scope,
                    })
                    .into_iter()
                    .collect(),
                no_matches,
            }
            .into()
        }
        "Edit" | "MultiEdit" | "NotebookEdit" | "Write" => {
            let file = field("file_path").or(field("notebook_path"));
            let targets = match file {
                Some(path) if plan_file(path, evidence.working_directory) => FileTargets::Plan {
                    path: path.to_owned(),
                },
                file => FileTargets::Paths(file.into_iter().map(str::to_owned).collect()),
            };
            let count = |name: &str| {
                let count = value("ticketd_lines")?.get(name)?.as_u64()?;
                u32::try_from(count).ok()
            };
            let counts = LineCounts {
                added: count("added"),
                removed: count("removed"),
            };
            // Claude Code's Write result says when the file did not exist before.
            let created = evidence.name == "Write"
                && evidence.state == ChatToolState::Completed
                && evidence
                    .output
                    .is_some_and(|output| output.starts_with(WRITE_CREATED));
            if created {
                StepAction::Create { targets, counts }.into()
            } else {
                StepAction::Edit { targets, counts }.into()
            }
        }
        "WebSearch" => StepAction::Web(WebAction::Search {
            query: field("query").unwrap_or_default().to_owned(),
        })
        .into(),
        "WebFetch" => StepAction::Web(WebAction::Fetch {
            url: field("url").unwrap_or_default().to_owned(),
        })
        .into(),
        name if let Some(paths) = name.strip_prefix("Edit ") => StepAction::Edit {
            targets: FileTargets::Paths(paths.split(", ").map(str::to_owned).collect()),
            counts: LineCounts::default(),
        }
        .into(),
        // Shown as the command the Agent asked for.
        DESIGN_CALL | DRAFT_CALL
            if let Some(arguments) = value("arguments").and_then(Value::as_array) =>
        {
            let words: Vec<&str> = arguments.iter().filter_map(Value::as_str).collect();
            let family = if evidence.name == DRAFT_CALL {
                "template draft"
            } else {
                "design"
            };
            StepAction::Other {
                name: format!("ticketd {family} {}", words.join(" ")),
            }
            .into()
        }
        name => StepAction::Other {
            name: name.to_owned(),
        }
        .into(),
    };
    vec![ToolStep {
        outcome: if declined {
            Some(StepOutcomeOverride::Declined)
        } else {
            step.outcome
        },
        ..step
    }]
}

/// Claude Code keeps plans in its own profile, outside the Chat's folder.
fn plan_file(path: &str, folder: &str) -> bool {
    let path = std::path::Path::new(path);
    let outside = folder.is_empty() || !path.starts_with(folder);
    let in_plans = path
        .parent()
        .and_then(|parent| parent.file_name())
        .is_some_and(|name| name == "plans");
    let claude = path.components().any(|part| {
        part.as_os_str()
            .to_string_lossy()
            .to_ascii_lowercase()
            .contains("claude")
    });
    outside && in_plans && claude && path.extension().is_some_and(|ext| ext == "md")
}
