//! Harness identities and declared policies, independent of installation and runtime state.

use std::borrow::Cow;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// A stable key stored as plain text in the Workspace and sent over IPC as a string.
/// A well-formed key can outlive its descriptor, so parsing does not require registration.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
pub struct HarnessKey(Cow<'static, str>);

impl HarnessKey {
    #[allow(non_upper_case_globals)] // Preserve the original AgentHarness constructor.
    pub const ClaudeCode: Self = Self(Cow::Borrowed("claude-code"));
    #[allow(non_upper_case_globals)]
    pub const Codex: Self = Self(Cow::Borrowed("codex"));

    pub fn as_str(&self) -> &str {
        self.0.as_ref()
    }
}

impl Default for HarnessKey {
    fn default() -> Self {
        Self::ClaudeCode
    }
}

#[derive(Debug, thiserror::Error)]
#[error("invalid harness key '{0}'; use lowercase letters or digits separated by hyphens")]
pub struct InvalidHarnessKey(String);

impl TryFrom<String> for HarnessKey {
    type Error = InvalidHarnessKey;

    fn try_from(key: String) -> Result<Self, Self::Error> {
        if key.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        }) {
            Ok(Self(Cow::Owned(key)))
        } else {
            Err(InvalidHarnessKey(key))
        }
    }
}

impl FromStr for HarnessKey {
    type Err = InvalidHarnessKey;

    fn from_str(key: &str) -> Result<Self, Self::Err> {
        key.to_owned().try_into()
    }
}

impl<'de> Deserialize<'de> for HarnessKey {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .try_into()
            .map_err(serde::de::Error::custom)
    }
}

/// Where the harness looks for its per-user skills.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillLocation {
    ConfigHome(&'static str),
    UserHome(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResumePolicy {
    /// The person can explicitly recover by replaying history into a fresh session.
    NativeOrReplay,
    /// Recover only by resuming the harness's own session.
    NativeOnly,
}

/// Which stored turn field identifies a harness's inclusive branch point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchPointSource {
    None,
    NativeTurnId,
    BranchPointId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnattendedSupport {
    Unsupported { reason: &'static str },
    Supported(UnattendedCapabilities),
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct UnattendedCapabilities {
    pub commands: CommandControl,
    pub reads: ReadControl,
    pub edits_in_step_folder_only: bool,
    pub tool_note: Option<&'static str>,
    pub native_turn_limit: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandControl {
    /// The harness can turn commands off, restrict them to a list, or allow any.
    AllowlistOrAny,
    /// The harness can turn commands off or allow any within its sandbox.
    OffOrAny,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadControl {
    /// The harness can grant a file read tool independently of commands.
    Independent,
    /// File reads are available through the shell when commands are allowed.
    RequiresCommands,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionSemantics {
    OwnSettings,
    Ask,
    AcceptEdits,
    ReadOnly,
    FullAccess,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionAvailability {
    /// The adapter can offer this choice according to its current policy and capabilities.
    Adapter,
    /// Offer this choice only once the harness advertises it.
    Native,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A declared permission choice. The adapter reports which choices actually apply or
/// are available for a given session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PermissionChoice {
    /// The existing mode identifier used in setting picks and stored settings.
    pub id: &'static str,
    pub label: &'static str,
    pub description: Option<&'static str>,
    pub semantics: PermissionSemantics,
    pub availability: PermissionAvailability,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessDescriptor {
    pub key: HarnessKey,
    pub name: &'static str,
    pub sign_in_guidance: &'static str,
    pub sign_in_command: &'static str,
    pub help_url: &'static str,
    pub config_home: &'static str,
    pub config_home_env: Option<&'static str>,
    pub skills: SkillLocation,
    /// Names for which writes get this harness's mark, after trimming and folding case.
    pub editing_agent_aliases: &'static [&'static str],
    pub mark_id: &'static str,
    /// Artwork override for the sidebar status row and its card.
    pub sync_status_mark_id: Option<&'static str>,
    /// The adapter can read account usage outside a Chat.
    pub supports_usage: bool,
    /// The adapter supports device-local named account profiles.
    pub supports_profiles: bool,
    /// Whether this harness supports branching a new Chat from an earlier message.
    pub can_branch: bool,
    /// Stored turn column used as the inclusive fork cursor when branching.
    pub branch_point_source: BranchPointSource,
    pub resume: ResumePolicy,
    pub unattended: UnattendedSupport,
    pub permissions: &'static [PermissionChoice],
    /// What the harness lets ticketd show and do of the sub-agents it starts.
    pub sub_agents: SubAgentSupport,
    /// What the harness lets ticketd show and do of the background tasks it runs.
    pub background_tasks: BackgroundTaskSupport,
}

/// What a harness reports about background tasks (shell commands, monitors, MCP tasks,
/// workflows), and what ticketd can do to them. A view offers only what is declared here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackgroundTaskSupport {
    /// It reports background tasks ticketd can show. When false, nothing below is offered.
    pub supported: bool,
    /// It reports a task's progress (a summary or usage) while it runs.
    pub progress: bool,
    /// It streams a task's output as it runs.
    pub stream_output: bool,
    /// It names a file the task's output is written to, which ticketd may read, bounded.
    pub output_file: bool,
    /// One task can be stopped without the others.
    pub stop: bool,
    /// It says which sub-agent (or the main agent) started a task.
    pub parent_attribution: bool,
}

/// What a harness reports about the sub-agents it starts, and what ticketd can do to them
/// (ADR 0022). A view offers only what is declared here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubAgentSupport {
    /// It starts sub-agents ticketd can show. When false, nothing below is offered.
    pub supported: bool,
    /// It reports what a sub-agent was asked.
    pub brief: bool,
    /// It reports a sub-agent's own messages.
    pub text: bool,
    /// It reports a sub-agent's own reasoning.
    pub reasoning: bool,
    /// It reports the model a sub-agent runs on; when false the view names the harness.
    pub model: bool,
    /// It can report a sub-agent's token usage.
    pub usage: bool,
    /// It reports when a sub-agent finishes.
    pub end: bool,
    /// One sub-agent can be stopped without the others, while it runs in the background
    /// (a foreground one ends with its turn).
    pub stop: bool,
    /// A sub-agent that was lost can be resumed.
    pub resume: bool,
    /// The adapter can send direct input when the loaded sub-agent confirms it.
    pub direct_message: bool,
    /// The harness never resumes the main agent when a sub-agent finishes, so ticketd
    /// sends the message that does.
    pub wake: bool,
    /// The environment variable the harness sets on each command it runs, naming that one
    /// command (Codex's `CODEX_TOOL_CALL_ID`, which is the command Step's item ID). The CLI
    /// records it with a write, so the write is credited to the exact agent that ran the
    /// command. `None`: the harness gives no such key.
    pub call_variable: Option<&'static str>,
    /// Where the key is inside the variable's value when that is JSON, as the object keys
    /// to follow (Antigravity: `tool`, `toolCall`, `id`). Empty: the value is the key.
    pub call_key_path: &'static [&'static str],
    /// Tool names that launch a sub-agent, shown as a sub-agent row while still running.
    pub launch_tool_names: &'static [&'static str],
}

pub static CLAUDE_CODE: HarnessDescriptor = HarnessDescriptor {
    key: HarnessKey::ClaudeCode,
    name: "Claude Code",
    sign_in_guidance: "Claude Code isn't signed in. Run `claude /login` in a terminal and sign in.",
    sign_in_command: "claude /login",
    help_url: "https://code.claude.com/docs/en/setup",
    config_home: ".claude",
    config_home_env: Some("CLAUDE_CONFIG_DIR"),
    skills: SkillLocation::ConfigHome("skills"),
    editing_agent_aliases: &["claude", "claude-code", "claude code"],
    mark_id: "claude-code",
    sync_status_mark_id: None,
    supports_usage: true,
    supports_profiles: false,
    can_branch: true,
    branch_point_source: BranchPointSource::BranchPointId,
    resume: ResumePolicy::NativeOrReplay,
    unattended: UnattendedSupport::Supported(UnattendedCapabilities {
        commands: CommandControl::AllowlistOrAny,
        reads: ReadControl::Independent,
        edits_in_step_folder_only: false,
        tool_note: Some(
            "Claude Code may still run shell commands that only read in the step’s folder, such as listing it or printing a file there, with “Read files” and “Run commands” off. ticketd cannot switch that off.",
        ),
        native_turn_limit: true,
    }),
    permissions: &[
        PermissionChoice {
            id: "default",
            label: "Ask before edits",
            description: Some("Reads freely; asks before it edits a file or runs a command."),
            semantics: PermissionSemantics::Ask,
            availability: PermissionAvailability::Adapter,
            is_default: true,
        },
        PermissionChoice {
            id: "acceptEdits",
            label: "Accept edits",
            description: Some("Edits files in this folder without asking; asks before commands."),
            semantics: PermissionSemantics::AcceptEdits,
            availability: PermissionAvailability::Adapter,
            is_default: false,
        },
        PermissionChoice {
            id: "plan",
            label: "Plan only",
            description: Some("Reads and plans; changes nothing."),
            semantics: PermissionSemantics::ReadOnly,
            availability: PermissionAvailability::Adapter,
            is_default: false,
        },
        PermissionChoice {
            id: "bypassPermissions",
            label: "Full access",
            description: Some(
                "Edits and runs commands without asking, anywhere your account can reach.",
            ),
            semantics: PermissionSemantics::FullAccess,
            availability: PermissionAvailability::Adapter,
            is_default: false,
        },
    ],
    // Stop one goes through the SDK's `stopTask`, for sub-agents in the background only.
    sub_agents: SubAgentSupport {
        supported: true,
        brief: true,
        text: true,
        reasoning: true,
        model: true,
        usage: true,
        end: true,
        stop: true,
        resume: true,
        direct_message: false,
        wake: false,
        // Claude Code gives a sub-agent's command no key of its own: its writes are
        // credited by commit order.
        call_variable: None,
        call_key_path: &[],
        launch_tool_names: &["Agent", "Task"],
    },
    // Claude Code names each task's output file and stops one through the SDK's `stopTask`.
    background_tasks: BackgroundTaskSupport {
        supported: true,
        progress: true,
        stream_output: true,
        output_file: true,
        stop: true,
        parent_attribution: true,
    },
};

pub static CODEX: HarnessDescriptor = HarnessDescriptor {
    key: HarnessKey::Codex,
    name: "Codex",
    sign_in_guidance: "Codex isn't signed in. Run `codex login` in a terminal and sign in.",
    sign_in_command: "codex login",
    help_url: "https://developers.openai.com/codex/cli",
    config_home: ".codex",
    config_home_env: Some("CODEX_HOME"),
    // Codex reads per-user skills from ~/.agents/skills, outside its config home.
    skills: SkillLocation::UserHome(".agents/skills"),
    editing_agent_aliases: &["codex"],
    mark_id: "codex",
    sync_status_mark_id: Some("openai"),
    supports_usage: true,
    supports_profiles: true,
    can_branch: true,
    branch_point_source: BranchPointSource::NativeTurnId,
    resume: ResumePolicy::NativeOrReplay,
    unattended: UnattendedSupport::Supported(UnattendedCapabilities {
        commands: CommandControl::OffOrAny,
        reads: ReadControl::RequiresCommands,
        edits_in_step_folder_only: true,
        tool_note: Some(
            "With Run commands on, Codex can read any file you can. Your global AGENTS.md, personal skills and “always allow” rules still apply.",
        ),
        native_turn_limit: false,
    }),
    permissions: &[
        PermissionChoice {
            id: "own",
            label: "Codex settings",
            description: Some(
                "Follows your Codex settings for what it asks and what it can touch.",
            ),
            semantics: PermissionSemantics::OwnSettings,
            availability: PermissionAvailability::Adapter,
            is_default: true,
        },
        PermissionChoice {
            id: "full-access",
            label: "Full access",
            description: Some(
                "Edits and runs commands without asking or a sandbox, anywhere your account can reach.",
            ),
            semantics: PermissionSemantics::FullAccess,
            availability: PermissionAvailability::Adapter,
            is_default: false,
        },
    ],
    // Codex does not report what a child was asked.
    // Stop one interrupts the child's own turn and cleans its terminals.
    sub_agents: SubAgentSupport {
        supported: true,
        brief: false,
        text: true,
        // A child's reasoning items are not mapped; only its messages are.
        reasoning: false,
        model: true,
        usage: true,
        end: true,
        stop: true,
        resume: false,
        direct_message: true,
        wake: true,
        call_variable: Some("CODEX_TOOL_CALL_ID"),
        call_key_path: &[],
        launch_tool_names: &[],
    },
    // Codex streams command output over RPC and stops one terminal; it has no output file.
    background_tasks: BackgroundTaskSupport {
        supported: true,
        progress: false,
        stream_output: true,
        output_file: false,
        stop: true,
        parent_attribution: true,
    },
};

pub static ANTIGRAVITY: HarnessDescriptor = HarnessDescriptor {
    key: HarnessKey(Cow::Borrowed("antigravity")),
    name: "Antigravity",
    sign_in_guidance: "Antigravity isn't signed in. Run `agy` in a terminal and sign in.",
    sign_in_command: "agy",
    help_url: "https://antigravity.google/docs/ide/extensions/acp/",
    config_home: ".gemini",
    config_home_env: None,
    skills: SkillLocation::ConfigHome("config/skills"),
    editing_agent_aliases: &["antigravity", "agy"],
    mark_id: "antigravity",
    sync_status_mark_id: Some("terminal"),
    supports_usage: true,
    supports_profiles: false,
    can_branch: false,
    branch_point_source: BranchPointSource::None,
    resume: ResumePolicy::NativeOnly,
    unattended: UnattendedSupport::Unsupported {
        reason: "Antigravity is available only for Chats you drive.",
    },
    permissions: &[
        PermissionChoice {
            id: "own",
            label: "Antigravity settings",
            description: Some(
                "Follows your Antigravity settings for what it asks and what it can touch.",
            ),
            semantics: PermissionSemantics::OwnSettings,
            availability: PermissionAvailability::Adapter,
            is_default: true,
        },
        PermissionChoice {
            id: "default",
            label: "Ask for approval",
            description: Some("Reads freely; asks before it edits a file or runs a command."),
            semantics: PermissionSemantics::Ask,
            availability: PermissionAvailability::Native,
            is_default: false,
        },
        PermissionChoice {
            id: "accept-edits",
            label: "Accept edits",
            description: Some("Edits files in this folder without asking; asks before commands."),
            semantics: PermissionSemantics::AcceptEdits,
            availability: PermissionAvailability::Native,
            is_default: false,
        },
        PermissionChoice {
            id: "plan",
            label: "Plan only",
            description: Some("Reads and plans; changes nothing."),
            semantics: PermissionSemantics::ReadOnly,
            availability: PermissionAvailability::Native,
            is_default: false,
        },
        PermissionChoice {
            id: "full-access",
            label: "Full access",
            description: Some(
                "Edits and runs commands without asking, anywhere your account can reach.",
            ),
            semantics: PermissionSemantics::FullAccess,
            availability: PermissionAvailability::Adapter,
            is_default: false,
        },
    ],
    // Antigravity sub-agent messages, reasoning, model, and end states are reported via
    // bounded local `brain/` observation (falling back to ACP when unavailable).
    // Per-child stop, resume, and wake remain unsupported.
    sub_agents: SubAgentSupport {
        supported: true,
        brief: true,
        text: true,
        reasoning: true,
        model: true,
        usage: false,
        end: true,
        // `session/cancel` ends everything; there is no stop for one child.
        stop: false,
        resume: false,
        direct_message: false,
        wake: false,
        // `ANTIGRAVITY_SOURCE_METADATA` is JSON that carries the ID of the tool call that
        // runs the command (the ID a sub-agent's Step has after its `<childId>:` prefix).
        call_variable: Some("ANTIGRAVITY_SOURCE_METADATA"),
        call_key_path: &["tool", "toolCall", "id"],
        launch_tool_names: &[],
    },
    // Antigravity streams `rawOutput`; `session/cancel` ends everything, so no stop for one.
    background_tasks: BackgroundTaskSupport {
        supported: true,
        progress: false,
        stream_output: true,
        output_file: false,
        stop: false,
        parent_attribution: true,
    },
};

pub static HARNESS_DESCRIPTORS: &[&HarnessDescriptor] = &[&CLAUDE_CODE, &CODEX, &ANTIGRAVITY];

/// The key the harness that ran this command gave it, read from the environment through
/// `read` (which returns a variable's value, if it has one): the first declared variable
/// that is set and holds a key. A JSON value names its key by the descriptor's path; a
/// value that does not hold one names nothing.
pub fn call_key(read: impl Fn(&str) -> Option<String>) -> Option<String> {
    HARNESS_DESCRIPTORS.iter().find_map(|descriptor| {
        let support = &descriptor.sub_agents;
        let value = read(support.call_variable?)?;
        if support.call_key_path.is_empty() {
            return Some(value);
        }
        let mut found = &serde_json::from_str::<serde_json::Value>(&value).ok()?;
        for key in support.call_key_path {
            found = found.get(key)?;
        }
        let key = found.as_str()?.trim();
        (!key.is_empty()).then(|| key.to_owned())
    })
}

impl HarnessDescriptor {
    /// The mode that asks the person before it acts, else the one the Harness starts a
    /// Chat with. It is what a program gets when nobody chose what it may do without
    /// asking, so every place that starts one reads it here.
    pub fn asking_permission(&self) -> Option<&'static str> {
        self.permissions
            .iter()
            .find(|choice| choice.semantics == PermissionSemantics::Ask)
            .or_else(|| self.permissions.iter().find(|choice| choice.is_default))
            .map(|choice| choice.id)
    }
}

pub fn descriptor(key: &str) -> Option<&'static HarnessDescriptor> {
    find_descriptor(HARNESS_DESCRIPTORS, key)
}

pub fn find_descriptor<'a>(
    catalog: &[&'a HarnessDescriptor],
    key: &str,
) -> Option<&'a HarnessDescriptor> {
    catalog
        .iter()
        .copied()
        .find(|descriptor| descriptor.key.as_str() == key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn environment<'a>(name: &'a str, value: &'a str) -> impl Fn(&str) -> Option<String> + 'a {
        move |asked| (asked == name).then(|| value.to_owned())
    }

    #[test]
    fn each_harness_has_one_mode_that_never_grants_more_than_asking() {
        let asking = |key| descriptor(key).and_then(HarnessDescriptor::asking_permission);
        assert_eq!(asking("claude-code"), Some("default"));
        // Codex has no mode of its own that asks: the person's settings decide.
        assert_eq!(asking("codex"), Some("own"));
        assert_eq!(asking("antigravity"), Some("default"));
    }

    #[test]
    fn a_plain_call_variable_is_the_key() {
        let read = environment("CODEX_TOOL_CALL_ID", "exec-1");
        assert_eq!(call_key(read).as_deref(), Some("exec-1"));
    }

    #[test]
    fn a_json_call_variable_gives_the_key_its_path_names() {
        let metadata = r#"{"tool":{"conversationId":"c-1", "stepIndex":3, "toolCall":{"id":"call_7", "name":"run_command"}}}"#;
        let read = environment("ANTIGRAVITY_SOURCE_METADATA", metadata);
        assert_eq!(call_key(read).as_deref(), Some("call_7"));
    }

    #[test]
    fn a_value_that_holds_no_key_names_nothing() {
        for value in [
            "not json",
            "{}",
            r#"{"tool":{"toolCall":{}}}"#,
            r#"{"tool":{"toolCall":{"id":"  "}}}"#,
            r#"{"tool":{"toolCall":{"id":7}}}"#,
        ] {
            let read = environment("ANTIGRAVITY_SOURCE_METADATA", value);
            assert_eq!(call_key(read), None, "{value}");
        }
    }

    /// Every mode a Chat can pick says in one sentence what it can touch, so the
    /// Permissions menu never shows a bare name next to a described one.
    #[test]
    fn every_permission_mode_has_a_one_sentence_description() {
        for harness in HARNESS_DESCRIPTORS {
            for choice in harness.permissions {
                let text = choice.description.unwrap_or_else(|| {
                    panic!("{} / {} has no description", harness.name, choice.label)
                });
                assert!(text.ends_with('.'), "{}: {text}", choice.label);
                assert_eq!(text.matches(". ").count(), 0, "one sentence: {text}");
            }
        }
    }

    /// What each harness declares of its sub-agents, in one place (ADR 0022, ADR 0029): a
    /// view and the write credit offer only what is declared here, so a changed value is
    /// a decision to make on purpose, with the table.
    #[test]
    fn the_three_harnesses_declare_what_they_report_and_allow_of_sub_agents() {
        // support, brief, text, reasoning, model, end, stop one, resume, wake
        type Flags = (bool, bool, bool, bool, bool, bool, bool, bool, bool);
        let flags = |support: &SubAgentSupport| -> Flags {
            (
                support.supported,
                support.brief,
                support.text,
                support.reasoning,
                support.model,
                support.end,
                support.stop,
                support.resume,
                support.wake,
            )
        };
        // Claude Code reports everything, stops a background sub-agent through the SDK, and
        // resumes the main agent by itself, so ticketd never wakes it; its commands carry
        // no per-call key.
        let claude_desc = descriptor("claude-code").expect("a harness");
        assert!(!claude_desc.supports_profiles);
        let claude = &claude_desc.sub_agents;
        assert!(claude.usage);
        assert!(!claude.direct_message);
        assert_eq!(
            flags(claude),
            (true, true, true, true, true, true, true, true, false)
        );
        assert_eq!(
            (claude.call_variable, claude.call_key_path),
            (None, &[][..])
        );
        assert_eq!(claude.launch_tool_names, &["Agent", "Task"]);

        // Codex does not say what a child was asked or its reasoning, cannot resume a lost
        // one, never resumes an idle main agent (ticketd wakes it), and names the command.
        let codex_desc = descriptor("codex").expect("a harness");
        assert!(codex_desc.supports_profiles);
        let codex = &codex_desc.sub_agents;
        assert!(codex.usage);
        assert!(codex.direct_message);
        assert_eq!(
            flags(codex),
            (true, false, true, false, true, true, true, false, true)
        );
        assert_eq!(
            (codex.call_variable, codex.call_key_path),
            (Some("CODEX_TOOL_CALL_ID"), &[][..])
        );
        assert!(codex.launch_tool_names.is_empty());

        // Antigravity reports a sub-agent's brief, messages, reasoning, model, and end state
        // via bounded local `brain/` observation, cannot stop or resume one alone, and uses a
        // JSON call key.
        let antigravity_desc = descriptor("antigravity").expect("a harness");
        assert!(!antigravity_desc.supports_profiles);
        let antigravity = &antigravity_desc.sub_agents;
        assert!(!antigravity.usage);
        assert!(!antigravity.direct_message);
        assert_eq!(
            flags(antigravity),
            (true, true, true, true, true, true, false, false, false)
        );
        assert_eq!(
            (antigravity.call_variable, antigravity.call_key_path),
            (
                Some("ANTIGRAVITY_SOURCE_METADATA"),
                &["tool", "toolCall", "id"][..]
            )
        );
        assert!(antigravity.launch_tool_names.is_empty());
    }

    /// What each harness declares of its background tasks (ADR 0022): a view offers only
    /// what is declared here, so a changed value is a decision to make on purpose.
    #[test]
    fn the_three_harnesses_declare_what_they_report_and_allow_of_background_tasks() {
        // supported, progress, stream output, output file, stop one, parent attribution
        type Flags = (bool, bool, bool, bool, bool, bool);
        let flags = |key: &str| -> Flags {
            let support = &descriptor(key).expect("a harness").background_tasks;
            (
                support.supported,
                support.progress,
                support.stream_output,
                support.output_file,
                support.stop,
                support.parent_attribution,
            )
        };
        assert_eq!(flags("claude-code"), (true, true, true, true, true, true));
        assert_eq!(flags("codex"), (true, false, true, false, true, true));
        assert_eq!(
            flags("antigravity"),
            (true, false, true, false, false, true)
        );
    }
}
