//! Background tasks of a Chat: non-agent work the harness runs beside a turn (a shell
//! command, a monitor, a backgrounded MCP call, a workflow, a long-running process).
//!
//! These are the shared kinds and states. Storage (format step 126) builds on them; their
//! string forms are the values the `chat_background_tasks` table keeps.

use serde::{Deserialize, Serialize};

/// What a background task is. Product copy: Shell, Monitor, MCP task, Workflow,
/// Long-running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundTaskKind {
    /// A shell command (Claude `local_bash`, a Codex terminal, an Antigravity `execute`).
    Command,
    /// A persistent watcher that reports lines as events.
    Monitor,
    /// A backgrounded MCP tool call.
    McpTask,
    Workflow,
    /// A long-running process meant to keep running.
    Daemon,
    Other,
}

impl BackgroundTaskKind {
    pub const ALL: [Self; 6] = [
        Self::Command,
        Self::Monitor,
        Self::McpTask,
        Self::Workflow,
        Self::Daemon,
        Self::Other,
    ];

    /// The stable stored form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Monitor => "monitor",
            Self::McpTask => "mcp_task",
            Self::Workflow => "workflow",
            Self::Daemon => "daemon",
            Self::Other => "other",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }

    /// Finite work that holds a Chat in Monitoring while it runs. A monitor or daemon
    /// is a quiet indicator only, and `other` is not assumed to finish.
    pub const fn holds_monitoring(self) -> bool {
        matches!(self, Self::Command | Self::McpTask | Self::Workflow)
    }
}

/// How a background task stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundTaskState {
    Running,
    Completed,
    Failed,
    Stopped,
    /// ticketd quit while it ran: nothing says whether it still does.
    Lost,
}

impl BackgroundTaskState {
    pub const ALL: [Self; 5] = [
        Self::Running,
        Self::Completed,
        Self::Failed,
        Self::Stopped,
        Self::Lost,
    ];

    /// The stable stored form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
            Self::Lost => "lost",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.as_str() == value)
    }

    pub const fn is_live(self) -> bool {
        matches!(self, Self::Running)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_have_stable_string_forms_that_round_trip() {
        let table = [
            (BackgroundTaskKind::Command, "command", true),
            (BackgroundTaskKind::Monitor, "monitor", false),
            (BackgroundTaskKind::McpTask, "mcp_task", true),
            (BackgroundTaskKind::Workflow, "workflow", true),
            (BackgroundTaskKind::Daemon, "daemon", false),
            (BackgroundTaskKind::Other, "other", false),
        ];
        for (kind, text, holds) in table {
            assert_eq!(kind.as_str(), text);
            assert_eq!(BackgroundTaskKind::parse(text), Some(kind));
            assert_eq!(kind.holds_monitoring(), holds, "{text}");
            assert_eq!(serde_json::to_string(&kind).unwrap(), format!("\"{text}\""));
        }
        assert_eq!(BackgroundTaskKind::parse("job"), None);
    }

    #[test]
    fn states_have_stable_string_forms_that_round_trip() {
        let table = [
            (BackgroundTaskState::Running, "running"),
            (BackgroundTaskState::Completed, "completed"),
            (BackgroundTaskState::Failed, "failed"),
            (BackgroundTaskState::Stopped, "stopped"),
            (BackgroundTaskState::Lost, "lost"),
        ];
        for (state, text) in table {
            assert_eq!(state.as_str(), text);
            assert_eq!(BackgroundTaskState::parse(text), Some(state));
            assert_eq!(state.is_live(), text == "running");
            assert_eq!(
                serde_json::to_string(&state).unwrap(),
                format!("\"{text}\"")
            );
        }
        assert_eq!(BackgroundTaskState::parse("killed"), None);
    }
}
