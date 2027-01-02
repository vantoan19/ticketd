//! The evidence a Step reader sees and the actions it returns for Chat views.

use std::num::NonZeroU32;

use ticketd_core::{ChatFilePatch, ChatTool, ChatToolState};

use crate::step_kind::{self, Kind, Variant};

/// Evidence as the Workspace keeps it. Reading this never starts a harness.
#[derive(Debug, Clone, Copy)]
pub struct ToolEvidence<'a> {
    pub name: &'a str,
    pub input: &'a str,
    pub output: Option<&'a str>,
    pub state: ChatToolState,
    pub working_directory: &'a str,
}

pub type StepReader = for<'a> fn(ToolEvidence<'a>) -> Vec<ToolStep>;

/// The action named by a known browser tool, independent of MCP name spelling.
pub fn browser_tool_action(name: &str) -> Option<&str> {
    let qualified = name
        .strip_prefix("mcp__")
        .and_then(|name| name.split_once("__"))
        .or_else(|| name.split_once('.'));
    match qualified {
        Some((
            "playwright" | "chrome-devtools" | "browser-use" | "browser_use" | "browser",
            action,
        )) => Some(action),
        None if matches!(
            name,
            "browser_click"
                | "browser_navigate"
                | "open_browser"
                | "browser_resize"
                | "browser_take_screenshot"
        ) =>
        {
            Some(name)
        }
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolStep {
    pub action: StepAction,
    pub command: Option<CommandEvidence>,
    /// The harness's own one-line account of a command, when it gave one.
    pub description: Option<String>,
    pub outcome: Option<StepOutcomeOverride>,
    pub omitted_files: Option<OmittedFiles>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OmittedFiles {
    /// Count of file paths missing from this action. Its line counts cover the retained files.
    Count(NonZeroU32),
    /// Older patches can show an incomplete inventory without the missing files' kinds or count.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepAction {
    Read(ReadAction),
    Search {
        targets: Vec<SearchTarget>,
        no_matches: bool,
    },
    Edit {
        targets: FileTargets,
        counts: LineCounts,
    },
    Create {
        targets: FileTargets,
        counts: LineCounts,
    },
    Delete {
        paths: Vec<String>,
        counts: LineCounts,
    },
    Run(RunAction),
    Web(WebAction),
    Other {
        name: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadAction {
    Files(Vec<ReadTarget>),
    List(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadTarget {
    pub path: String,
    /// First and last line, inclusive.
    pub lines: Option<(u32, u32)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchTarget {
    pub query: String,
    pub scope: Option<SearchScope>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchScope {
    Path(String),
    Pattern(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileTargets {
    Paths(Vec<String>),
    /// A harness's own plan, normally worded without its path.
    Plan {
        path: String,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LineCounts {
    pub added: Option<u32>,
    pub removed: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunAction {
    Command,
    CommandUnavailable {
        working_directory: Option<String>,
        exit_code: Option<i64>,
    },
    Script {
        interpreters: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebAction {
    Search { query: String },
    Fetch { url: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandEvidence {
    /// The command as supplied by the harness, including any shell wrapper.
    pub exact: String,
    /// The command without wrappers and, where classification found it, setup.
    pub display: String,
    pub working_directory: Option<String>,
    pub exit_code: Option<i64>,
    pub duration_ms: Option<i64>,
    pub timed_out: bool,
    /// The argument lists, when the command only calls ticketd.
    pub ticketd_calls: Option<Vec<Vec<String>>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepOutcomeOverride {
    Completed,
    Declined,
}

impl From<StepAction> for ToolStep {
    fn from(action: StepAction) -> Self {
        Self {
            action,
            command: None,
            description: None,
            outcome: None,
            omitted_files: None,
        }
    }
}

/// Interpret saved evidence without opening the harness.
pub fn read_tool_steps(harness: &str, evidence: ToolEvidence<'_>) -> Vec<ToolStep> {
    if let Some(entry) = crate::registration(harness) {
        (entry.read_steps)(evidence)
    } else {
        vec![
            StepAction::Other {
                name: evidence.name.to_owned(),
            }
            .into(),
        ]
    }
}

/// Reads a complete patch from a saved Step, when its harness kept one.
pub fn read_tool_patches(harness: &str, tool: &ChatTool) -> Vec<ChatFilePatch> {
    if tool.state != ChatToolState::Completed {
        return Vec::new();
    }
    crate::registration(harness)
        .and_then(|entry| entry.read_patches)
        .map_or_else(Vec::new, |read| read(&tool.input))
}

#[derive(Default)]
pub(crate) struct CommandFacts<'a> {
    pub working_directory: Option<&'a str>,
    pub exit_code: Option<i64>,
    pub duration_ms: Option<i64>,
    pub timed_out: bool,
}

/// An already extracted command has the same meaning in any harness.
pub(crate) fn shell_step(
    evidence: ToolEvidence<'_>,
    command: &str,
    facts: CommandFacts<'_>,
) -> ToolStep {
    let analysis = step_kind::analyze_shell(command);
    let shell = analysis.shell;
    let working_directory = match (facts.working_directory, shell.folder) {
        (_, Some(cd)) if cd.starts_with(['/', '~']) => Some(cd),
        (Some(cwd), Some(cd)) => Some(format!("{}/{cd}", cwd.trim_end_matches('/'))),
        (cwd, cd) => cd.or(cwd.map(str::to_owned)),
    };
    let ticketd_calls = analysis.ticketd_calls;
    let search = shell.kind == Kind::Search;
    // grep and rg exit 1 when they find nothing.
    let no_match_exit = search && facts.exit_code == Some(1);
    let outcome = (no_match_exit && evidence.state == ChatToolState::Failed)
        .then_some(StepOutcomeOverride::Completed);
    let completed = evidence.state == ChatToolState::Completed || outcome.is_some();
    let no_matches = completed
        && (no_match_exit
            || evidence
                .output
                .is_none_or(|output| output.trim().is_empty()));
    let action = if ticketd_calls.is_some() {
        StepAction::Run(RunAction::Command)
    } else {
        match shell.kind {
            Kind::Read if shell.variant == Some(Variant::List) => {
                StepAction::Read(ReadAction::List(
                    shell
                        .targets
                        .into_iter()
                        .map(|target| target.text)
                        .collect(),
                ))
            }
            Kind::Read => StepAction::Read(ReadAction::Files(
                shell
                    .targets
                    .into_iter()
                    .map(|target| ReadTarget {
                        path: target.text,
                        lines: target.lines,
                    })
                    .collect(),
            )),
            Kind::Search => StepAction::Search {
                targets: shell
                    .targets
                    .into_iter()
                    .map(|target| SearchTarget {
                        query: target.text,
                        scope: target.scope.map(SearchScope::Path),
                    })
                    .collect(),
                no_matches,
            },
            Kind::Edit => StepAction::Edit {
                targets: FileTargets::Paths(
                    shell
                        .targets
                        .into_iter()
                        .map(|target| target.text)
                        .collect(),
                ),
                counts: LineCounts::default(),
            },
            Kind::Delete => StepAction::Delete {
                paths: shell
                    .targets
                    .into_iter()
                    .map(|target| target.text)
                    .collect(),
                counts: LineCounts::default(),
            },
            Kind::Run if shell.variant == Some(Variant::Script) => {
                StepAction::Run(RunAction::Script {
                    interpreters: shell
                        .targets
                        .into_iter()
                        .map(|target| target.text)
                        .collect(),
                })
            }
            Kind::Run => StepAction::Run(RunAction::Command),
        }
    };
    let display = if ticketd_calls.is_some() {
        analysis.unwrapped
    } else {
        shell.command
    };
    ToolStep {
        action,
        command: Some(CommandEvidence {
            exact: command.to_owned(),
            display,
            working_directory,
            exit_code: facts.exit_code,
            duration_ms: facts.duration_ms,
            timed_out: facts.timed_out,
            ticketd_calls,
        }),
        description: None,
        outcome,
        omitted_files: None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use serde_json::json;
    use ticketd_core::ChatToolState;

    use super::{RunAction, StepAction, ToolEvidence, read_tool_steps};

    #[test]
    fn terminal_list_and_read_commands_map_to_ticketd_calls_across_all_harnesses() {
        let list_cmd = "/usr/local/bin/ticketd terminal list";
        let read_cmd = "/usr/local/bin/ticketd terminal read term-abc --offset 0 --limit 200";
        let expected_list = vec![vec!["terminal".to_owned(), "list".to_owned()]];
        let expected_read = vec![vec![
            "terminal".to_owned(),
            "read".to_owned(),
            "term-abc".to_owned(),
            "--offset".to_owned(),
            "0".to_owned(),
            "--limit".to_owned(),
            "200".to_owned(),
        ]];

        for (command, expected_calls) in [(list_cmd, &expected_list), (read_cmd, &expected_read)] {
            // 1. Claude Code (Bash and PowerShell)
            for tool_name in ["Bash", "PowerShell"] {
                let input = json!({ "command": command }).to_string();
                let steps = read_tool_steps(
                    "claude-code",
                    ToolEvidence {
                        name: tool_name,
                        input: &input,
                        output: Some("{}"),
                        state: ChatToolState::Completed,
                        working_directory: "/repo",
                    },
                );
                assert_eq!(steps.len(), 1, "claude-code {tool_name}");
                assert_eq!(steps[0].action, StepAction::Run(RunAction::Command));
                let cmd = steps[0].command.as_ref().unwrap();
                assert_eq!(cmd.ticketd_calls.as_ref(), Some(expected_calls));
            }

            // 2. Codex (commandExecution)
            let codex_input = json!({
                "type": "commandExecution",
                "command": command,
                "cwd": "/repo",
                "exitCode": 0,
            })
            .to_string();
            let codex_steps = read_tool_steps(
                "codex",
                ToolEvidence {
                    name: "commandExecution",
                    input: &codex_input,
                    output: Some("{}"),
                    state: ChatToolState::Completed,
                    working_directory: "/repo",
                },
            );
            assert_eq!(codex_steps.len(), 1, "codex");
            assert_eq!(codex_steps[0].action, StepAction::Run(RunAction::Command));
            assert_eq!(
                codex_steps[0]
                    .command
                    .as_ref()
                    .unwrap()
                    .ticketd_calls
                    .as_ref(),
                Some(expected_calls)
            );

            // 3. Antigravity (ACP ToolKind::Execute)
            let ag_input = json!({
                "toolCallId": "call-1",
                "title": "Run command",
                "kind": "execute",
                "status": "completed",
                "rawInput": {
                    "CommandLine": command,
                    "Cwd": "/repo",
                },
                "rawOutput": { "exit_code": 0 },
            })
            .to_string();
            let ag_steps = read_tool_steps(
                "antigravity",
                ToolEvidence {
                    name: "run_command",
                    input: &ag_input,
                    output: Some("{}"),
                    state: ChatToolState::Completed,
                    working_directory: "/repo",
                },
            );
            assert_eq!(ag_steps.len(), 1, "antigravity");
            assert_eq!(ag_steps[0].action, StepAction::Run(RunAction::Command));
            assert_eq!(
                ag_steps[0].command.as_ref().unwrap().ticketd_calls.as_ref(),
                Some(expected_calls)
            );
        }
    }
}
