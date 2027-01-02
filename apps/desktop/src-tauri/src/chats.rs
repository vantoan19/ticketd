//! The desktop's Chat service: one `ChatHost` for the life of the app, the requests the
//! Chat screens make of it, and the feed each open Chat view follows.
//!
//! Requests are validated here and carried out by the core and the host; this module
//! decides nothing about dispatch. It has no Tauri dependency so it can be tested with
//! the fake adapter; `chat_commands` exposes it over the bridge.
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use ticketd_chat_host::{
    Activity, ChatHost, ChatLive, ChatProblem, ChatUpdate, ContextSource, Harness, HarnessAdapter,
    HostError, Inspection, InteractionAnswer, InteractionKind, LoginState, ProblemKind, Question,
    QuestionAnswer, REGISTRATIONS, ResumeMode, SendMode, SettingKey, StartSettings, StopReason,
    Subscription, TurnEnding, UnconfirmedCleanup, WorkspaceOpener,
};
use ticketd_core::harnesses::ResumePolicy;
use ticketd_core::{
    BackgroundTaskState, BackupCheck, Chat, ChatAgentChange, ChatAttachmentContent,
    ChatBackgroundTask, ChatCreationReplay, ChatDelivery, ChatHistoryPage, ChatInputStanding,
    ChatItem, ChatLink, ChatLinkKind, ChatListFilter, ChatListTicket, ChatMessage, ChatOwner,
    ChatQueueEdit, ChatRecord, ChatRole, ChatStartPicks, ChatSubmissionIntent, ChatTurnState,
    MAX_BACKUP_FILE_BYTES, ManagedWorktree, NewChat, NewManagedWorktree, Project, ReviewHandoff,
    Workspace, WorkspaceGuard, WorktreeAvailability, WorktreeBranchChoices,
};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;

use crate::background_task_output::{self, Source as OutputSource, TaskOutput};
use crate::chat_reports::{self, HarnessOptionsView, SettingChangeView};
use crate::chat_view::HarnessFound;
use crate::chat_view::{
    self, ChatState, FreshHistory, Item, LinkedRecord, OlderSteps, ProjectRef, Queued, Summary,
    Surroundings, Tracker, harness_name,
};
use crate::command_dispatch::blocking;
use crate::folder_probe;
use crate::handover_view;

mod advice;
mod handover;
mod held;
mod replies;
pub(crate) use advice::tend_advice;
mod file_previews;
pub(crate) use file_previews::{ChatFilePreview, PickedFilePreview};
pub(crate) use file_previews::{CommentSendAction, CommentSendGuard};
mod design_answerers;
pub use design_answerers::DesignAnswerersView;
mod participation;
mod planning;
mod today;
pub(crate) use planning::{PlanningMessage, PlanningPlace, PlanningView, tend_planning};
pub(crate) use today::{TodayGiveInput, TodayGiven, TodayStartStatus};
mod readiness;
use crate::ticket_agents::{self, TicketAgentView};
#[cfg(test)]
pub(crate) use handover::BeginHandoverInput;
pub(crate) use handover::{
    HandoverCheck, HandoverChoices, HandoverPreviewView, HandoverSentView, HandoverSetAside,
    HandoverStopFacts, HandoverTakenBack, PreviewHandoverInput, SendHandoverInput, stop_facts,
};
pub(crate) use held::{HeldMessage, SendHeldInput};
pub use participation::{
    AgentSend, ArtifactAsk, ContinueChatInput, DesignSendInput, FileAsk, StartTicketInput, asked_on,
};
pub(crate) use readiness::{HarnessReadiness, HarnessSnapshotView, LiveProfiles};
#[cfg(test)]
pub(crate) use readiness::{TargetCatalogView, TargetUsageView};
pub(crate) use replies::WaitingReplyView;
use ticketd_chat_host::attention::Rank;
use ticketd_chat_host::conditions::{ChatProblemKind, HarnessState, HarnessWord};

/// History read to build a list row. A Chat's latest outcome is near its end.
pub(crate) const SUMMARY_ITEMS: usize = 50;
const SEEN_RETRY_INTERVAL: Duration = Duration::from_millis(250);
const WORKSPACE_WAKE_COALESCE: Duration = Duration::from_millis(150);
const FEED_FOLDER_CHECK_TTL: Duration = Duration::from_secs(5);
const ACTIVE_SNAPSHOTS_MAX: usize = 16;
const ACTIVE_SNAPSHOTS_TTL: Duration = Duration::from_secs(10);

/// The requests the host still holds that a history window of `SUMMARY_ITEMS` left out: an
/// older request stays answerable while other agents add history, so its asker is read
/// apart from the window. Nothing is read when the host holds no request.
pub(crate) fn live_requests_outside(
    workspace: &Workspace,
    chat_id: &str,
    live: &ChatLive,
    items: &[ChatItem],
) -> Outcome<Vec<ChatItem>> {
    if live.interactions.is_empty() {
        return Ok(Vec::new());
    }
    let read = |id: &str| {
        items
            .iter()
            .any(|item| matches!(item, ChatItem::Interaction(kept) if kept.id == id))
    };
    if live
        .interactions
        .iter()
        .all(|asked| read(&asked.interaction_id))
    {
        return Ok(Vec::new());
    }
    Ok(workspace
        .chat_pending_interactions(chat_id)?
        .into_iter()
        .filter(|item| match item {
            ChatItem::Interaction(request) => {
                !read(&request.id)
                    && live
                        .interactions
                        .iter()
                        .any(|asked| asked.interaction_id == request.id)
            }
            _ => false,
        })
        .collect())
}
const MAX_TEXT_BYTES: usize = 1024 * 1024;
const MAX_LAST_MESSAGES: usize = 200;
const HISTORY_ITEMS: usize = 10_000;
const RESTORING_WORKSPACE: &str =
    "The workspace is being restored from a backup. Try again when it has finished.";

#[cfg_attr(test, derive(ts_rs::TS))]
/// A Chat command failure. `stale` names a request, turn or runtime that is no
/// longer current. `contact_lost` means an answer's delivery is unknown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatFailure {
    pub code: &'static str,
    pub message: String,
    #[cfg_attr(test, ts(optional))]
    /// The saved checkout when preparing or sending the first turn failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prepared_worktree: Option<PreparedWorktree>,
    /// With `restart_scheduled`: the time to ask about, and to send back as agreed.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restart_at: Option<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PreparedWorktree {
    pub id: uuid::Uuid,
    pub path: String,
}

impl ChatFailure {
    fn with_worktree(mut self, id: uuid::Uuid, path: &str) -> Self {
        self.prepared_worktree = Some(PreparedWorktree {
            id,
            path: path.to_owned(),
        });
        self
    }
}

pub(super) fn failed(message: impl Into<String>) -> ChatFailure {
    ChatFailure {
        code: "failed",
        message: message.into(),
        prepared_worktree: None,
        restart_at: None,
    }
}

fn stale(message: impl Into<String>) -> ChatFailure {
    ChatFailure {
        code: "stale",
        message: message.into(),
        prepared_worktree: None,
        restart_at: None,
    }
}

fn comment_changed(message: impl Into<String>) -> ChatFailure {
    ChatFailure {
        code: "comment_changed",
        message: message.into(),
        prepared_worktree: None,
        restart_at: None,
    }
}

impl From<ticketd_core::Error> for ChatFailure {
    fn from(error: ticketd_core::Error) -> Self {
        // A question, not a failure: the window asks, then sends the time back.
        if let ticketd_core::Error::RestartScheduled { restart_at } = &error {
            return Self {
                code: "restart_scheduled",
                message: error.to_string(),
                prepared_worktree: None,
                restart_at: Some(restart_at.clone()),
            };
        }
        if matches!(
            error,
            ticketd_core::Error::ProjectArchived(_)
                | ticketd_core::Error::WorktreeSelectionRequired
                | ticketd_core::Error::WorktreeDiskNearlyFull { .. }
        ) || error.kind() == ticketd_core::FailureKind::WorkspaceLocked
        {
            return Self {
                code: error.kind().code(),
                message: error.to_string(),
                prepared_worktree: None,
                restart_at: None,
            };
        }
        failed(error.to_string())
    }
}

impl From<HostError> for ChatFailure {
    fn from(error: HostError) -> Self {
        match error {
            HostError::InteractionExpired
            | HostError::SubAgentGone
            | HostError::BackgroundTaskGone => stale(error.to_string()),
            HostError::BackgroundTaskUnconfirmed => Self {
                code: "unconfirmed",
                message: error.to_string(),
                prepared_worktree: None,
                restart_at: None,
            },
            HostError::HandoverAccountChanged => Self {
                code: "handover_account_changed",
                message: error.to_string(),
                prepared_worktree: None,
                restart_at: None,
            },
            HostError::ContactLost => Self {
                code: "contact_lost",
                message: error.to_string(),
                prepared_worktree: None,
                restart_at: None,
            },
            HostError::Core(error) => error.into(),
            other => failed(other.to_string()),
        }
    }
}

pub(crate) type Outcome<T> = Result<T, ChatFailure>;

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DocumentSelection {
    Response {
        text: String,
        #[serde(default)]
        source_ids: Vec<String>,
    },
    Plan(ticketd_chat_host::records::PlanRecord),
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentInput {
    name: String,
    data_url: String,
}

impl AttachmentInput {
    pub(crate) fn from_content(file: ChatAttachmentContent) -> Self {
        Self {
            name: file.name().to_owned(),
            data_url: file.data_url(),
        }
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct QueuedDraft {
    text: String,
    attachments: Vec<AttachmentInput>,
}

/// Work nothing waits on, such as marking a Chat seen while a view opens: a failure
/// does not stop the caller, and it is written to the log rather than lost. The failure's
/// text is left out: it can carry the Harness's own words.
pub fn log_failure<T>(chat_id: Option<&str>, what: &str, result: Outcome<T>) {
    if let Err(failure) = result {
        tracing::warn!(
            chat_id,
            action = what,
            error_kind = failure.code,
            "a Chat action could not be done"
        );
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    Ticket,
    Document,
    Project,
    Plan,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkRef {
    pub kind: LinkKind,
    pub id: String,
}

impl From<ChatLink> for LinkRef {
    fn from(link: ChatLink) -> Self {
        Self {
            kind: match link.kind {
                ChatLinkKind::Ticket => LinkKind::Ticket,
                ChatLinkKind::Document => LinkKind::Document,
                ChatLinkKind::Project => LinkKind::Project,
                ChatLinkKind::Plan => LinkKind::Plan,
            },
            id: link.id,
        }
    }
}

impl From<LinkRef> for ChatLink {
    fn from(link: LinkRef) -> Self {
        Self {
            kind: match link.kind {
                LinkKind::Ticket => ChatLinkKind::Ticket,
                LinkKind::Document => ChatLinkKind::Document,
                LinkKind::Project => ChatLinkKind::Project,
                LinkKind::Plan => ChatLinkKind::Plan,
            },
            id: link.id,
        }
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QueueEditSave {
    command_id: String,
    message_ids: Vec<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct QueueEditStatus {
    saved: Vec<String>,
    removed: Vec<String>,
}

fn queue_edit_save_id(command_id: &str) -> Outcome<String> {
    let id = uuid::Uuid::parse_str(command_id)
        .map_err(|_| failed("the edit command id must be a UUID"))?;
    Ok(format!("{id}:queue-edit-save"))
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentHomeStart {
    pub agent_id: String,
    /// The Home Chat this one follows, when the person started a successor.
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub replaces: Option<String>,
    /// Context sections the first message leaves out.
    #[serde(default)]
    #[cfg_attr(test, ts(optional, as = "Option<Vec<String>>"))]
    pub excluded: Vec<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewChatInput {
    /// Set when this first message starts a saved Agent's Home Chat.
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub home: Option<AgentHomeStart>,
    /// A UUID the interface makes once per New Chat attempt and repeats on a retry, so
    /// a retry finds the Chat and the message the first try saved.
    pub command_id: String,
    pub harness_id: String,
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub codex_account_id: Option<uuid::Uuid>,
    /// `None` asks for a managed folder.
    pub folder: Option<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub new_worktree: Option<NewManagedWorktree>,
    /// The stable ID of an existing managed worktree selected in Folder.
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub worktree_id: Option<uuid::Uuid>,
    pub links: Vec<LinkRef>,
    pub message: String,
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub attachments: Vec<AttachmentInput>,
    /// The Whiteboard notes that go with the first message.
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub notes: Vec<String>,
    /// New Design: the first message is its request.
    #[serde(default)]
    #[cfg_attr(test, ts(optional, as = "Option<_>"))]
    pub new_design: bool,
    /// The template draft this Chat builds. It can then change only that draft.
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub template_draft: Option<String>,
    /// The Whiteboard board the Chat is started beside.
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub board: Option<String>,
    /// New Chat's picks: option ids the harness listed. Unset keeps its own setting.
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub model: Option<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub effort: Option<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub permission: Option<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BranchChatInput {
    pub command_id: String,
    pub source_chat_id: String,
    pub message_id: String,
    pub message: String,
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub links: Vec<LinkRef>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub source_attachment_ids: Vec<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub attachments: Vec<AttachmentInput>,
    /// The Whiteboard notes that go with the message.
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub notes: Vec<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub model: Option<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub effort: Option<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub permission: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Answer {
    Choice { option_id: String },
    Text { text: String },
    Parts { answers: Vec<PartAnswer> },
}

/// One part of a question in several parts: the choices taken and any written answer.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartAnswer {
    pub question_id: String,
    pub values: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UncertainDecision {
    Resend,
    Discard,
    UndoDiscard,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum HistorySelection {
    None,
    LastResponse,
    LastMessages { count: usize },
    All,
    Picked { ids: Vec<String> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Retention {
    Archive,
    Unarchive,
    Trash,
    Restore,
}

/// A Chat that was created. `send_error` says why its first message was not saved. The
/// Chat exists either way: the interface opens it with the unsent draft in its composer
/// and makes a new `command_id` for whatever New Chat is asked for next.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Created {
    pub chat_id: String,
    pub send_error: Option<String>,
}

/// A restore that replaced the workspace. `warning` says what could not be confirmed
/// around it; the data is the backup's either way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Restored {
    /// The safety copy of the workspace as it was before, if one existed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub safety_path: Option<String>,
    pub warning: Option<String>,
}

/// An installed replacement can still have a sync, Stop or Chat check warning.
fn restore_outcome(
    safety: Option<PathBuf>,
    sync_warning: Option<String>,
    reconciled: Outcome<()>,
    unconfirmed: usize,
) -> Restored {
    let unchecked = reconciled.err().map(|failure| {
        format!(
            "Its Chats could not be checked ({}); restart ticketd before using Chat.",
            failure.message
        )
    });
    let unstopped = (unconfirmed > 0).then(|| {
        format!(
            "Stopping {unconfirmed} Chat(s) could not be confirmed; a harness process may still be running."
        )
    });
    let warnings: Vec<String> = sync_warning
        .into_iter()
        .chain(unchecked)
        .chain(unstopped)
        .collect();
    Restored {
        safety_path: safety.map(|path| path.display().to_string()),
        warning: Some(warnings.join(" ")).filter(|warning| !warning.is_empty()),
    }
}

/// Why `backup` cannot replace the workspace, in the words the restore review uses.
/// `Ok` also when the workspace cannot be opened to inspect it: a restore is how a
/// damaged workspace is replaced, and the restore checks the backup itself.
fn restorable(open: &WorkspaceOpener, backup: &Path) -> Result<(), String> {
    if !backup.is_file() {
        return Err("That backup file wasn't found.".to_owned());
    }
    let Ok(inspection) = open().and_then(|workspace| workspace.inspect_backup(backup)) else {
        return Ok(());
    };
    match refusal(inspection.check) {
        Some(reason) => Err(reason),
        None => Ok(()),
    }
}

/// Why a backup that was inspected cannot be restored, or `None` when it can.
fn refusal(check: BackupCheck) -> Option<String> {
    Some(match check {
        BackupCheck::Valid { .. } => return None,
        BackupCheck::NewerFormat {
            backup_version,
            supported_version,
        } if backup_version == supported_version => {
            "This backup uses newer Workspace migrations. Update ticketd to restore it.".to_owned()
        }
        BackupCheck::NewerFormat {
            backup_version,
            supported_version,
        } => format!(
            "This backup can't be restored by this version. It was saved by a newer ticketd (workspace format {backup_version}; this app reads up to {supported_version})."
        ),
        BackupCheck::NotTicketd => "This isn't a ticketd backup.".to_owned(),
        // What is missing is tables, columns, triggers and unique indexes alike.
        BackupCheck::MissingTables { tables } => {
            format!(
                "This backup is incomplete. It is missing: {}.",
                tables.join(", ")
            )
        }
        BackupCheck::CurrentWorkspace => "This is the current workspace.".to_owned(),
        BackupCheck::Damaged { reason } => {
            format!("This backup is damaged. It failed ticketd's checks: {reason}.")
        }
    })
}

pub type OverviewDigestKey = (i64, Vec<(String, ChatLive)>);

/// Result of checking whether Chat overview state moved and (if so) building the bundle
/// under the same Workspace checkout.
pub enum OverviewCheck {
    /// Host is not started or the Workspace change sequence could not be read.
    Unavailable,
    /// Neither the Chat change sequence nor live state moved.
    Unchanged,
    /// State moved (or refresh was forced): carries the new digest key and bundle outcome.
    Changed {
        digest: OverviewDigestKey,
        bundle: Outcome<OverviewBundle>,
    },
}

/// Counts, rows, ticket labels, and sub-agent links from a single Workspace pass.
pub struct OverviewBundle {
    pub overview: Overview,
    pub rows: Vec<Summary>,
    pub trashed: Vec<Summary>,
    pub ticket_agents: Option<TicketAgentDigest>,
    pub sub_agent_links: Option<SubAgentLinkDigest>,
}

/// Result of one workspace-wake refresh executed under a single Workspace checkout.
pub struct WorkspaceRefreshStep {
    pub projects_result: Outcome<bool>,
    pub labels: Option<TicketAgentDigest>,
    pub sub_agent_links: Option<SubAgentLinkDigest>,
    pub overview: Option<Overview>,
    pub native_overview: Option<Overview>,
}

pub type TicketAgentDigest = Vec<(String, Vec<TicketAgentView>)>;
pub type SubAgentLinkDigest = Vec<(String, String, String)>;

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Overview {
    /// Chats waiting for the person (a request, uncertain delivery, an unseen failure),
    /// muted ones included: the sidebar count.
    pub needs_you: usize,
    /// Chats with an unseen outcome that does not wait for the person.
    pub unread: usize,
    /// Inbox attention excluding muted Chats: the app-icon count.
    pub app_icon: usize,
    #[serde(skip)]
    pub(crate) tray_attention: Option<usize>,
    /// Chats running without waiting on the person: no Chat is in both counts.
    pub working: usize,
}

#[cfg_attr(test, derive(ts_rs::TS))]
/// Fresh Active and Archived Chat lists from a single workspace pass for Inbox attention.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AttentionChats {
    pub active: Vec<Summary>,
    pub archived: Vec<Summary>,
}

/// What turning Chat off, quitting or closing would stop: Chats with work in progress
/// or a request waiting, and runs that are going. A run's own Chat is counted as its
/// run, not as a Chat, since it is not in the Chat list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Stopping {
    pub chats: usize,
    pub runs: usize,
}

impl Stopping {
    pub fn any(self) -> bool {
        self.chats + self.runs > 0
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HarnessStatus {
    pub mark_id: &'static str,
    pub sync_status_mark_id: Option<&'static str>,
    pub supports_usage: bool,
    pub usage_generation: u64,
    pub id: &'static str,
    pub name: &'static str,
    pub status: HarnessState,
    /// Chats can be started on it.
    pub usable: bool,
    /// What New Chat and the header say beside it when it is not ready.
    pub word: Option<HarnessWord>,
    /// What New Chat's notice tells when it is not ready.
    pub problem: Option<chat_view::Problem>,
    pub message: Option<String>,
    pub command: Option<String>,
    /// How the harness signs in or switches accounts ("claude /login"), whatever its
    /// state; `command` is the same text only while there is a sign-in to do.
    pub sign_in_command: &'static str,
    /// The oldest version Chats can run on ("1.5.2"), when ticketd knows one.
    pub minimum_version: Option<String>,
    pub help_url: Option<String>,
    /// The executable that was found.
    pub path: Option<String>,
    /// The version number it reported ("2.1.322"), when it was found and said one.
    pub version: Option<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct HarnessInfo {
    id: &'static str,
    name: &'static str,
    mark_id: &'static str,
    supports_profiles: bool,
    editing_agent_aliases: &'static [&'static str],
    unattended: Option<ticketd_core::harnesses::UnattendedCapabilities>,
    permissions: &'static [ticketd_core::harnesses::PermissionChoice],
}

impl From<Harness> for HarnessInfo {
    fn from(descriptor: Harness) -> Self {
        use ticketd_core::harnesses::UnattendedSupport;
        let unattended = match descriptor.unattended {
            UnattendedSupport::Supported(reach) => Some(reach),
            UnattendedSupport::Unsupported { .. } => None,
        };
        Self {
            id: descriptor.key.as_str(),
            name: descriptor.name,
            mark_id: descriptor.mark_id,
            supports_profiles: descriptor.supports_profiles,
            editing_agent_aliases: descriptor.editing_agent_aliases,
            unattended,
            permissions: descriptor.permissions,
        }
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Snapshot {
    pub chat: ChatState,
    pub items: Vec<Item>,
    pub earlier: bool,
    pub history_start: Option<i64>,
    /// Changes on the view's feed are numbered from here, one apart.
    pub cursor: u64,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum ChatHistoryChange {
    History {
        seq: u64,
        history_start: i64,
        earlier: bool,
        items: Vec<Item>,
    },
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Opened {
    /// Names the feed, to close it.
    pub subscription: u64,
    pub snapshot: Snapshot,
}

/// Takes one change for the view; false once the view is gone.
pub type Sink = Arc<dyn Fn(Value) -> bool + Send + Sync>;

/// The answers in the order the parts were asked: every part once, with one value where
/// the part allows one.
fn part_answers(questions: &[Question], answers: Vec<PartAnswer>) -> Outcome<Vec<QuestionAnswer>> {
    if answers.len() != questions.len() {
        return Err(failed("answer every part of this question"));
    }
    questions
        .iter()
        .map(|question| {
            // With as many answers as parts, finding every part rules out unknown and
            // repeated ones.
            let answer = answers
                .iter()
                .find(|answer| answer.question_id == question.id)
                .ok_or_else(|| failed("answer every part of this question"))?;
            if answer.values.is_empty() {
                return Err(failed("answer every part of this question"));
            }
            if !question.multi_select && answer.values.len() > 1 {
                return Err(failed("this part takes one answer"));
            }
            for value in &answer.values {
                text_argument(value, "The answer")?;
            }
            Ok(QuestionAnswer {
                question_id: question.id.clone(),
                values: answer.values.clone(),
            })
        })
        .collect()
}

fn text_argument(text: &str, what: &str) -> Outcome<()> {
    if text.trim().is_empty() {
        return Err(failed(format!("{what} must not be empty")));
    }
    text_byte_limit(text, what)
}

fn text_byte_limit(text: &str, what: &str) -> Outcome<()> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(failed(format!("{what} is too long")));
    }
    Ok(())
}

/// An absolute path to a folder that exists.
fn folder_argument(path: &str) -> Outcome<String> {
    let folder = Path::new(path);
    if !folder.is_absolute() {
        return Err(failed("the folder must be a full path"));
    }
    if !folder.is_dir() {
        return Err(failed(format!("'{path}' is not a folder that exists")));
    }
    Ok(path.to_owned())
}

pub(crate) fn managed_chat_folders(workspace: &Workspace) -> Result<PathBuf, ticketd_core::Error> {
    workspace.managed_chat_folders()
}

/// The number in a harness's version output ("codex-cli 0.150.0", "2.1.322 (Claude Code)"),
/// which names the tool itself; the whole text when no number is found.
fn version_number(output: &str) -> &str {
    output
        .split_whitespace()
        .find(|word| word.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or(output)
}

/// "1.5.2": the oldest version of the harness's program that Chats run on.
fn minimum_version(id: &str) -> Option<String> {
    let (major, minor, patch) = ticketd_chat_host::registration(id)?.minimum_version?;
    Some(format!("{major}.{minor}.{patch}"))
}

fn harness_status(descriptor: Harness, inspection: Inspection) -> HarnessStatus {
    let id = descriptor.key.as_str();
    let name = descriptor.name;
    let found = |executable: &PathBuf, version: &Option<String>| {
        format!(
            "{name} {} at {}",
            version.as_deref().unwrap_or("(unknown version)"),
            executable.display()
        )
    };
    let sign_in = Some(descriptor.sign_in_command.to_owned());
    let (status, message, command) = match &inspection {
        Inspection::Installed {
            executable,
            version,
            login,
            ..
        } => match login {
            LoginState::SignedIn => (HarnessState::Ready, found(executable, version), None),
            // Usable, but never shown as plain ready: the person sees how it bills
            // before the first message goes out.
            LoginState::NonSubscription => (
                HarnessState::NotSubscription,
                format!(
                    "{}. It is signed in with an API key or cloud provider, not a subscription; {name} bills usage there.",
                    found(executable, version)
                ),
                sign_in,
            ),
            LoginState::SignedOut => (
                HarnessState::NotSignedIn,
                found(executable, version),
                sign_in,
            ),
            // Not every harness can be asked; it says so itself when a Chat starts.
            LoginState::Unknown => (
                HarnessState::SignInUnknown,
                format!(
                    "{}. ticketd cannot check whether it is signed in; {name} reports that when a Chat starts.",
                    found(executable, version)
                ),
                sign_in,
            ),
        },
        Inspection::Incompatible {
            executable,
            version,
            requirement,
        } => (
            HarnessState::Incompatible,
            format!(
                "Found {name} {} at `{}`. ticketd needs {requirement}.",
                version
                    .as_deref()
                    .map_or("(unknown version)", version_number),
                executable.display()
            ),
            None,
        ),
        Inspection::NotInstalled => (
            HarnessState::NotInstalled,
            format!("{name} was not found"),
            sign_in,
        ),
        Inspection::ProbeFailed { reason } => (HarnessState::Unknown, reason.clone(), None),
    };
    let found = HarnessFound {
        message: Some(message),
        command,
        // Shown where the person has something to install or update.
        help_url: matches!(
            status,
            HarnessState::NotInstalled | HarnessState::Incompatible
        )
        .then(|| descriptor.help_url.to_owned()),
        path: match &inspection {
            Inspection::Installed { executable, .. }
            | Inspection::Incompatible { executable, .. } => Some(executable.display().to_string()),
            Inspection::NotInstalled | Inspection::ProbeFailed { .. } => None,
        },
    };
    HarnessStatus {
        mark_id: descriptor.mark_id,
        sync_status_mark_id: descriptor.sync_status_mark_id,
        supports_usage: descriptor.supports_usage,
        usage_generation: 0,
        id,
        name,
        status,
        usable: status.usable(),
        word: status.word(),
        problem: status
            .problem_kind()
            .map(|kind| chat_view::Problem::for_harness(name, kind, &found)),
        message: found.message,
        command: found.command,
        sign_in_command: descriptor.sign_in_command,
        minimum_version: minimum_version(id),
        help_url: found.help_url,
        path: found.path,
        version: match &inspection {
            Inspection::Installed { version, .. } | Inspection::Incompatible { version, .. } => {
                version
                    .as_deref()
                    .map(|text| version_number(text).to_owned())
            }
            Inspection::NotInstalled | Inspection::ProbeFailed { .. } => None,
        },
    }
}

/// A ticket status as the interface names it.
fn status_name(status: impl Serialize) -> Result<String, ticketd_core::Error> {
    Ok(match serde_json::to_value(status)? {
        Value::String(name) => name,
        other => other.to_string(),
    })
}

/// Says, for each change a receipt names, whether its record is now in the trash or
/// gone, so the row names it instead of linking it. Other items pass unchanged.
fn with_gone_batch(workspace: &Workspace, items: &mut [Item]) {
    let mut refs: Vec<&str> = Vec::new();
    for item in items.iter() {
        if let Item::Records { changes, net, .. } = item {
            for change in changes.iter().chain(net.iter()) {
                match change {
                    ChatAgentChange::Status { reference, .. }
                    | ChatAgentChange::Update { reference, .. } => refs.push(reference.as_str()),
                    ChatAgentChange::NotesAdded { .. } | ChatAgentChange::NotesRewritten { .. } => {
                    }
                }
            }
        }
    }
    if refs.is_empty() {
        return;
    }
    let Ok(trashed) = workspace.ticket_trashed_by_references(refs) else {
        // Not readable now: leave entries shown as they were, linked.
        return;
    };
    let map_gone = |changes: &[ChatAgentChange]| -> Vec<Option<&'static str>> {
        changes
            .iter()
            .map(|change| {
                let reference = match change {
                    ChatAgentChange::Status { reference, .. }
                    | ChatAgentChange::Update { reference, .. } => reference.as_str(),
                    ChatAgentChange::NotesAdded { .. } | ChatAgentChange::NotesRewritten { .. } => {
                        return None;
                    }
                };
                match trashed.get(reference) {
                    Some(true) => Some("trashed"),
                    Some(false) => None,
                    None => Some("deleted"),
                }
            })
            .collect()
    };
    for item in items.iter_mut() {
        if let Item::Records {
            changes,
            net,
            gone,
            net_gone,
            ..
        } = item
        {
            *gone = map_gone(changes);
            *net_gone = map_gone(net);
        }
    }
}

fn item_needs_workspace(item: &Item) -> bool {
    matches!(item, Item::Records { .. })
        || matches!(item, Item::Steps { id, .. } if connector_step_id(id).is_some())
}

fn enrich_items(workspace: &Workspace, chat_id: &str, items: &mut [Item]) {
    with_gone_batch(workspace, items);
    for item in items {
        with_connector_receipt(workspace, chat_id, item);
    }
}

fn with_connector_receipt(workspace: &Workspace, chat_id: &str, item: &mut Item) {
    if let Item::Steps {
        id,
        turn_id: Some(turn),
        steps,
        ..
    } = item
        && let Some(id) = connector_step_id(id)
        && let [step] = steps.as_mut_slice()
        && let Some([call]) = step.ticketd.as_deref_mut()
        && call.connector.is_some()
        && let Ok(Some(receipt)) = workspace.connector_change_receipt(chat_id, turn, id)
    {
        if receipt.summary.outcome == ticketd_core::connector_calls::ConnectorOutcome::Declined {
            step.state = "declined";
        }
        call.receipt = Some(receipt.into());
    }
}

fn connector_step_id(id: &str) -> Option<uuid::Uuid> {
    id.strip_prefix("ticketd:connector:")?.parse().ok()
}

fn project_title(project: &Project) -> String {
    if project.archived {
        format!("{} (archived)", project.name)
    } else {
        project.name.clone()
    }
}

fn linked_ticket(
    workspace: &Workspace,
    id: String,
    reference: String,
    title: String,
) -> Result<LinkedRecord, ticketd_core::Error> {
    Ok(LinkedRecord::Ticket {
        status: workspace
            .ticket_status_of(&id)?
            .map(status_name)
            .transpose()?
            .unwrap_or_default(),
        project_status: None,
        id,
        reference,
        title,
    })
}

fn ticket_links(
    workspace: &Workspace,
    chat: &Chat,
    prefetched: Option<Vec<ChatListTicket>>,
) -> Result<Vec<LinkedRecord>, ticketd_core::Error> {
    let tickets = match prefetched {
        Some(tickets) => tickets,
        None => workspace
            .chat_list_tickets(std::slice::from_ref(chat))?
            .into_iter()
            .flatten()
            .collect(),
    };
    tickets
        .into_iter()
        .map(|ticket| {
            Ok(LinkedRecord::Ticket {
                id: ticket.id,
                reference: ticket.reference,
                title: ticket.title,
                status: status_name(ticket.status)?,
                project_status: ticket.project_status,
            })
        })
        .collect()
}

fn links_from_records(
    workspace: &Workspace,
    chat: &Chat,
    projects: &[Project],
    records: &[ticketd_core::ChatLinkedRecord],
) -> Result<Vec<LinkedRecord>, ticketd_core::Error> {
    let tickets_by_id: HashMap<String, ChatListTicket> =
        if records.iter().any(|r| r.kind == ChatLinkKind::Ticket) {
            workspace
                .chat_list_tickets(std::slice::from_ref(chat))?
                .into_iter()
                .flatten()
                .map(|ticket| (ticket.id.clone(), ticket))
                .collect()
        } else {
            HashMap::new()
        };
    let mut links = Vec::new();
    for record in records {
        links.push(match (record.kind, record.reference.as_deref()) {
            (ChatLinkKind::Ticket, Some(reference)) => {
                if let Some(ticket) = tickets_by_id.get(&record.id) {
                    LinkedRecord::Ticket {
                        id: ticket.id.clone(),
                        reference: ticket.reference.clone(),
                        title: ticket.title.clone(),
                        status: status_name(ticket.status)?,
                        project_status: ticket.project_status.clone(),
                    }
                } else {
                    linked_ticket(
                        workspace,
                        record.id.clone(),
                        reference.to_owned(),
                        record.title.clone(),
                    )?
                }
            }
            // A ticket always has a reference; without one there is nothing to open.
            (ChatLinkKind::Ticket, None) => continue,
            (ChatLinkKind::Document, _) => LinkedRecord::Document {
                id: record.id.clone(),
                title: record.title.clone(),
            },
            (ChatLinkKind::Plan, _) => LinkedRecord::Plan {
                id: record.id.clone(),
                title: record.title.clone(),
            },
            (ChatLinkKind::Project, _) => {
                if let Some(project) = projects.iter().find(|project| project.id == record.id) {
                    LinkedRecord::Project {
                        id: record.id.clone(),
                        title: project_title(project),
                        archived: project.archived,
                    }
                } else {
                    let project = workspace.show_project(&record.id)?;
                    LinkedRecord::Project {
                        id: record.id.clone(),
                        title: project_title(&project),
                        archived: project.archived,
                    }
                }
            }
        });
    }
    Ok(links)
}

#[cfg_attr(test, derive(ts_rs::TS))]
/// A file or folder offered by the composer's `@` menu, relative to the Chat's folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FolderFile {
    /// With `/` separators on every platform, as the composer inserts it.
    pub path: String,
    pub folder: bool,
}

/// Folders a mention never needs: version control, dependencies and build output.
const SKIPPED_FOLDERS: [&str; 6] = [
    "node_modules",
    "target",
    "dist",
    "build",
    "__pycache__",
    "vendor",
];
/// Bounds one search, so a home folder answers as quickly as a repository.
const FILES_VISITED: usize = 20_000;
const FILES_FOUND: usize = 20;
const FOLDER_FILES_CACHE_MAX_ROOTS: usize = 8;
const FOLDER_FILES_CACHE_TTL: Duration = Duration::from_secs(5);

struct CachedFolderFiles {
    root: PathBuf,
    files: Arc<Vec<FolderFile>>,
    captured_at: std::time::Instant,
}

fn join_relative(relative: &str, name: &str) -> String {
    if relative.is_empty() {
        name.to_owned()
    } else {
        let mut out = String::with_capacity(relative.len() + 1 + name.len());
        out.push_str(relative);
        out.push('/');
        out.push_str(name);
        out
    }
}

fn slice_contains_ascii_icase(haystack: &[u8], needle_lower: &[u8]) -> bool {
    let Some((&first, rest)) = needle_lower.split_first() else {
        return true;
    };
    let n = needle_lower.len();
    if n > haystack.len() {
        return false;
    }
    for start in 0..=haystack.len() - n {
        if haystack[start].to_ascii_lowercase() == first
            && haystack[start + 1..start + n]
                .iter()
                .zip(rest)
                .all(|(h, &target)| h.to_ascii_lowercase() == target)
        {
            return true;
        }
    }
    false
}

/// Files and folders under `root` whose path contains `query` (case-insensitive),
/// shallowest first, then by path. Hidden entries and `SKIPPED_FOLDERS` are left out.
#[cfg(test)]
pub fn folder_files(root: &Path, query: &str) -> Vec<FolderFile> {
    filter_folder_files(&collect_folder_files(root), query)
}

/// Captures a shallowest-first, per-level-sorted snapshot of visible files and folders
/// under `root` (up to [`FILES_VISITED`] entries), filtering hidden entries and
/// [`SKIPPED_FOLDERS`].
fn collect_folder_files(root: &Path) -> Vec<FolderFile> {
    let mut all = Vec::new();
    let mut visited = 0;
    let mut level = vec![(root.to_path_buf(), String::new())];
    while !level.is_empty() && visited < FILES_VISITED {
        let mut next = Vec::new();
        let mut level_entries = Vec::new();
        for (dir_path, relative) in level {
            let Ok(entries) = std::fs::read_dir(&dir_path) else {
                continue;
            };
            for entry in entries.flatten() {
                visited += 1;
                let file_name = entry.file_name();
                let name = file_name.to_string_lossy();
                if name.starts_with('.') {
                    continue;
                }
                let folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
                if folder && SKIPPED_FOLDERS.contains(&name.as_ref()) {
                    continue;
                }
                let shown = join_relative(&relative, &name);
                if folder {
                    level_entries.push(FolderFile {
                        path: shown.clone(),
                        folder: true,
                    });
                    next.push((entry.path(), shown));
                } else {
                    level_entries.push(FolderFile {
                        path: shown,
                        folder: false,
                    });
                }
            }
        }
        level_entries.sort_by(|a, b| a.path.cmp(&b.path));
        all.extend(level_entries);
        next.sort_by(|a, b| a.1.cmp(&b.1));
        level = next;
    }
    all
}

/// Filters a pre-sorted shallowest-first folder snapshot in memory up to [`FILES_FOUND`].
fn filter_folder_files(entries: &[FolderFile], query: &str) -> Vec<FolderFile> {
    let needle = query.trim().to_lowercase();
    let ascii_needle = needle.is_ascii().then_some(needle.as_bytes());
    let mut found = Vec::with_capacity(FILES_FOUND);
    for entry in entries {
        let matched = match ascii_needle {
            Some([]) => true,
            Some(needle_bytes) if entry.path.is_ascii() => {
                slice_contains_ascii_icase(entry.path.as_bytes(), needle_bytes)
            }
            _ => needle.is_empty() || entry.path.to_lowercase().contains(&needle),
        };
        if matched {
            found.push(entry.clone());
            if found.len() >= FILES_FOUND {
                break;
            }
        }
    }
    found
}

/// Every Chat outside the trash, read once per request for what Chats share.
fn folder_users(workspace: &Workspace) -> Result<Vec<Chat>, ticketd_core::Error> {
    let mut chats = workspace.list_chats(ChatListFilter::Active)?;
    chats.extend(workspace.list_chats(ChatListFilter::Archived)?);
    Ok(chats)
}

fn visible_today_chat(
    chat: &Chat,
    starts: &HashMap<String, (String, bool)>,
    live: &HashMap<String, ChatLive>,
) -> bool {
    starts.get(&chat.id).is_none_or(|(_, spoke)| *spoke)
        || live
            .get(&chat.id)
            .is_some_and(|state| state.activity == Activity::WaitingForYou)
}

fn first_line_if_cut(
    workspace: &Workspace,
    chat: &Chat,
) -> Result<Option<String>, ticketd_core::Error> {
    if !chat_view::title_may_be_cut(chat) {
        return Ok(None);
    }
    Ok(workspace
        .chat_first_input_text(&chat.id)?
        .and_then(|text| chat_view::first_line_of(&text)))
}

struct RowInputs {
    tickets: Option<Vec<ChatListTicket>>,
    folder_available: Option<bool>,
    first_line: Option<Option<String>>,
}

#[derive(Default)]
struct SummaryHints<'a> {
    tickets: Option<Vec<ChatListTicket>>,
    cursor: Option<(&'a str, i64)>,
    folder_available: Option<bool>,
    history: Option<Arc<RowHistory>>,
    tracked_main_turn: Option<bool>,
    checked: Option<Option<String>>,
}

fn resolve_folder_availability(
    workspace: &Workspace,
    chats: &[Chat],
) -> Result<Vec<bool>, ticketd_core::Error> {
    let by_id = workspace.chat_can_request_execution_folder_batch(chats)?;
    Ok(chats
        .iter()
        .map(|chat| by_id.get(&chat.id).copied().unwrap_or(false))
        .collect())
}

fn base_surroundings(
    workspace: &Workspace,
    chat: &Chat,
    projects: &[Project],
    checked_turn: Option<String>,
    missing_folders: &Mutex<HashSet<String>>,
    folder_available: Option<bool>,
    first_line: Option<Option<String>>,
) -> Result<Surroundings, ticketd_core::Error> {
    let available = match folder_available {
        Some(available) => available,
        None => workspace.chat_can_request_execution_folder(chat)?,
    };
    let folder_missing = !available;
    note_folder(missing_folders, &chat.id, folder_missing);
    let first_line = match first_line {
        Some(first_line) => first_line,
        None => first_line_if_cut(workspace, chat)?,
    };
    Ok(Surroundings {
        checked_turn,
        folder_missing,
        first_line,
        project: chat_project(chat, projects),
        ..Surroundings::default()
    })
}

fn list_surroundings(
    workspace: &Workspace,
    chat: &Chat,
    projects: &[Project],
    checked_turn: Option<String>,
    live: &ChatLive,
    missing_folders: &Mutex<HashSet<String>>,
    inputs: RowInputs,
) -> Result<Surroundings, ticketd_core::Error> {
    let base = base_surroundings(
        workspace,
        chat,
        projects,
        checked_turn,
        missing_folders,
        inputs.folder_available,
        inputs.first_line,
    )?;
    let links = ticket_links(workspace, chat, inputs.tickets)?;
    let queue = if matches!(live.problem, Some(ChatProblem::DispatchRefused { .. })) {
        visible_queue(
            workspace.chat_queue(&chat.id)?,
            live,
            &workspace.design_sent_messages(&chat.id)?,
        )
    } else {
        Vec::new()
    };
    // A row says who the Chat waits for; the sign-ins are the open Chat's to name.
    let handover = handover_view::pending(workspace, chat, &|_| None)?;
    Ok(Surroundings {
        links,
        queue,
        handover,
        ..base
    })
}

const CODEX_ACCOUNT_NAME_TTL: Duration = Duration::from_secs(5);

struct CachedCodexAccountName {
    name: Option<String>,
    checked_at: std::time::Instant,
}

#[derive(Default)]
struct CachedCodexAccounts {
    #[cfg(not(test))]
    local: Option<Option<ticketd_chat_host::CodexAccounts>>,
    names: HashMap<uuid::Uuid, CachedCodexAccountName>,
}

fn cached_local_codex_accounts(
    cache: &Mutex<CachedCodexAccounts>,
) -> Option<ticketd_chat_host::CodexAccounts> {
    #[cfg(test)]
    {
        let _ = cache;
        ticketd_chat_host::CodexAccounts::local()
    }
    #[cfg(not(test))]
    {
        let mut guard = lock(cache);
        guard
            .local
            .get_or_insert_with(ticketd_chat_host::CodexAccounts::local)
            .clone()
    }
}

fn cached_local_codex_name(cache: &Mutex<CachedCodexAccounts>, id: uuid::Uuid) -> Option<String> {
    {
        let guard = lock(cache);
        if let Some(entry) = guard.names.get(&id)
            && entry.checked_at.elapsed() < CODEX_ACCOUNT_NAME_TTL
        {
            return entry.name.clone();
        }
    }
    let name = cached_local_codex_accounts(cache)
        .and_then(|accounts| accounts.get(id).ok()?.map(|account| account.name));
    lock(cache).names.insert(
        id,
        CachedCodexAccountName {
            name: name.clone(),
            checked_at: std::time::Instant::now(),
        },
    );
    name
}

fn invalidate_codex_account_names(cache: &Mutex<CachedCodexAccounts>) {
    lock(cache).names.clear();
}

struct ChatLocalSurroundings {
    cursor: (String, i64),
    first_line: Option<String>,
    background_restart_notice: Vec<String>,
    editable_message_ids: Vec<String>,
    frozen_workflow_guide: ticketd_core::ChatWorkflowGuideView,
    queue: Vec<chat_view::Queued>,
    held: Vec<HeldMessage>,
}

impl ChatLocalSurroundings {
    fn from_surroundings(cursor: (String, i64), around: &Surroundings) -> Self {
        Self {
            cursor,
            first_line: around.first_line.clone(),
            background_restart_notice: around.background_restart_notice.clone(),
            editable_message_ids: around.editable_message_ids.clone(),
            frozen_workflow_guide: around.frozen_workflow_guide.clone(),
            queue: around.queue.clone(),
            held: around.held.clone(),
        }
    }
}

struct PostCreateBindings<'a> {
    first: &'a str,
    home: Option<AgentHomeStart>,
    notes: &'a [String],
    board: Option<&'a str>,
    follows: Option<participation::Follows>,
    today: Option<&'a today::TodayDispatch>,
    new_design: bool,
    template_draft: Option<&'a str>,
}

impl PostCreateBindings<'_> {
    fn is_empty(&self) -> bool {
        self.home.is_none()
            && self.notes.is_empty()
            && self.board.is_none()
            && self.follows.is_none()
            && self.today.is_none()
            && !self.new_design
            && self.template_draft.is_none()
    }
}

struct SurroundingsHints<'a> {
    projects: Option<&'a [Project]>,
    checked_turn: Option<String>,
    reuse: Option<ChatLocalSurroundings>,
    cached_folder_missing: Option<bool>,
}

impl Chats {
    fn surroundings(
        &self,
        workspace: &Workspace,
        chat: &Chat,
        live: &ChatLive,
        hints: SurroundingsHints<'_>,
    ) -> Result<(Surroundings, (String, i64)), ticketd_core::Error> {
        let SurroundingsHints {
            projects,
            checked_turn,
            reuse,
            cached_folder_missing,
        } = hints;
        let (mut around, cursor) = workspace.read(|workspace| {
            let cursor = workspace.chat_change_cursor()?;
            let reused_local = match reuse {
                Some(local) if local.cursor.0 == cursor.0 => {
                    let unchanged = cursor.1 == local.cursor.1
                        || (cursor.1 > local.cursor.1
                            && !workspace
                                .chats_changed_since(local.cursor.1)?
                                .iter()
                                .any(|(changed_id, _)| changed_id == &chat.id));
                    unchanged.then_some(local)
                }
                _ => None,
            };
            let loaded;
            let projects = match projects {
                Some(projects) => projects,
                None => {
                    loaded = workspace.list_projects()?;
                    &loaded
                }
            };
            let project = chat_project(chat, projects);
            let shared_with = workspace
                .chat_folder_peers(chat)?
                .into_iter()
                .map(|other| chat_view::SharedChat {
                    id: other.id,
                    title: other.title.unwrap_or_else(|| "Untitled Chat".to_owned()),
                    retention: if other.archived { "archived" } else { "active" },
                })
                .collect();
            let linked_records = workspace.chat_linked_records(&chat.id)?;
            let chat_links = links_from_records(workspace, chat, projects, &linked_records)?;
            let trashed_links = linked_records
                .into_iter()
                .filter(|record| record.trashed)
                .map(|record| record.id)
                .collect();
            let sub_agent_links = workspace.sub_agent_linked_tickets(&chat.id)?;
            let continued_from = match (
                chat.continued_from_chat_id.as_deref(),
                chat.continued_from_message_id.as_deref(),
            ) {
                (Some(source_id), Some(message_id)) => {
                    let (title, retention, available) = match workspace.chat(source_id) {
                        Ok(source) => {
                            let source_records = workspace
                                .chat_linked_records_for(&source)
                                .unwrap_or_default();
                            let source_links =
                                links_from_records(workspace, &source, projects, &source_records)
                                    .unwrap_or_default();
                            let source_around = Surroundings {
                                links: source_links,
                                ..Surroundings::default()
                            };
                            (
                                chat_view::display_title(&source, &source_around),
                                chat_view::retention(&source),
                                !source.trashed,
                            )
                        }
                        Err(_) => ("an earlier Chat".to_owned(), "active", false),
                    };
                    Some(chat_view::ContinuedFromView {
                        chat_id: source_id.to_owned(),
                        title,
                        message_id: message_id.to_owned(),
                        retention,
                        available,
                    })
                }
                _ => None,
            };
            let automation_ended_without_work =
                workspace.automation_chat_ended_without_work(&chat.id)?;
            let (
                first_line,
                background_restart_notice,
                editable_message_ids,
                frozen_workflow_guide,
                queue,
                held,
            ) = if let Some(local) = reused_local {
                (
                    local.first_line,
                    local.background_restart_notice,
                    local.editable_message_ids,
                    local.frozen_workflow_guide,
                    local.queue,
                    local.held,
                )
            } else {
                let first_line = first_line_if_cut(workspace, chat)?;
                let background_restart_notice = workspace
                    .chat_background_restart_notice(&chat.id)?
                    .into_iter()
                    .map(|task| task.id)
                    .collect();
                let mut editable_message_ids: Vec<String> = workspace
                    .chat_branch_targets(&chat.id)?
                    .into_keys()
                    .collect();
                editable_message_ids.sort();
                let frozen_workflow_guide = workspace.chat_workflow_guide_view(&chat.id)?;
                let queue = visible_queue(
                    workspace.chat_queue(&chat.id)?,
                    live,
                    &workspace.design_sent_messages(&chat.id)?,
                );
                let held = held::held_messages(workspace, &chat.id, live)?;
                (
                    first_line,
                    background_restart_notice,
                    editable_message_ids,
                    frozen_workflow_guide,
                    queue,
                    held,
                )
            };
            Ok((
                Surroundings {
                    local_codex_name: None,
                    background_restart_notice,
                    trashed_links,
                    sub_agent_links,
                    continued_from,
                    editable_message_ids,
                    frozen_workflow_guide,
                    checked_turn,
                    folder_missing: false,
                    automation_ended_without_work,
                    shared_with,
                    first_line,
                    project,
                    branch: None,
                    links: chat_links,
                    queue,
                    held,
                    handover: None,
                    messages_since_handover: None,
                    waiting_replies: Vec::new(),
                    handed_to: None,
                },
                cursor,
            ))
        })?;
        around.folder_missing = match cached_folder_missing {
            Some(missing) => missing,
            None => {
                let missing = !workspace.chat_can_request_execution_folder(chat)?;
                note_folder(&self.missing_folders, &chat.id, missing);
                missing
            }
        };
        around.local_codex_name = chat
            .codex_account
            .as_ref()
            .and_then(|account| cached_local_codex_name(&self.codex_accounts, account.id));
        around.handover = handover_view::pending(workspace, chat, &|id| {
            cached_local_codex_name(&self.codex_accounts, id)
        })?;
        around.handed_to = workspace.chat_handed_to(&chat.id)?;
        around.messages_since_handover = workspace.chat_messages_since_handover(&chat.id)?;
        replies::place(workspace, &chat.id, &mut around)?;
        Ok((around, cursor))
    }
}

pub(crate) fn recorded_start_settings(recorded: Option<&str>) -> StartSettings {
    let Some(value) = recorded.and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
    else {
        return StartSettings::default();
    };
    let model = value
        .get("model")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    let effort = value
        .pointer("/reopen_with/effort")
        .or_else(|| value.get("reasoningEffort"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    let permission = value
        .pointer("/reopen_with/permission")
        .or_else(|| value.pointer("/reopen_with/permission_mode"))
        .or_else(|| value.get("permission_mode"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    StartSettings {
        model,
        effort,
        permission,
        ..StartSettings::default()
    }
}

/// Input the host holds to send is being sent, so it is hidden from the queue.
fn visible_queue(
    messages: impl IntoIterator<Item = ticketd_core::ChatMessage>,
    live: &ChatLive,
    from_design: &HashSet<String>,
) -> Vec<Queued> {
    messages
        .into_iter()
        .filter(|message| {
            message.role == ChatRole::User
                && message.queued
                && message.standing_while(live.sending.contains(&message.id))
                    == ChatInputStanding::Queued
        })
        .map(|message| Queued {
            refused_steer: message
                .attempts
                .last()
                .filter(|attempt| {
                    attempt.intent == ChatSubmissionIntent::Steer
                        && matches!(
                            attempt.delivery,
                            ChatDelivery::Rejected | ChatDelivery::NotDelivered
                        )
                })
                .map(|attempt| {
                    attempt
                        .detail
                        .clone()
                        .unwrap_or("the harness did not take it".to_owned())
                }),
            from_design: from_design.contains(&message.id),
            id: message.id,
            text: message.text,
            editing: message.editing,
            attachments: message.attachments,
        })
        .collect()
}

/// The Project whose folder holds the Chat's folder, or its first linked Project.
fn chat_project(chat: &Chat, projects: &[Project]) -> Option<ProjectRef> {
    Project::for_folder(projects, Path::new(&chat.execution_folder))
        .or_else(|| {
            chat.links
                .iter()
                .filter(|link| link.kind == ChatLinkKind::Project)
                .find_map(|link| projects.iter().find(|project| project.id == link.id))
        })
        .map(|project| ProjectRef {
            id: project.id.clone(),
            title: project_title(project),
        })
}

fn refresh_project_surroundings(around: &mut Surroundings, chat: &Chat, projects: &[Project]) {
    around.project = chat_project(chat, projects);
    for link in &mut around.links {
        if let LinkedRecord::Project {
            id,
            title,
            archived,
        } = link
            && let Some(project) = projects.iter().find(|project| project.id == *id)
        {
            *title = project_title(project);
            *archived = project.archived;
        }
    }
}

/// Remembers whether a Chat was last shown with its folder missing; returns whether
/// that changed.
fn note_folder(missing_folders: &Mutex<HashSet<String>>, chat_id: &str, missing: bool) -> bool {
    let mut missing_folders = lock(missing_folders);
    if missing {
        missing_folders.insert(chat_id.to_owned())
    } else {
        missing_folders.remove(chat_id)
    }
}

/// A stored time's date as "Nov 13, 2026". Stored times are UTC, so near midnight it
/// can be the neighbouring day.
fn shown_date(at: &str) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut parts = at.get(..10).unwrap_or_default().split('-');
    let (Some(year), Some(month), Some(day)) = (parts.next(), parts.next(), parts.next()) else {
        return at.to_owned();
    };
    let month = month
        .parse::<usize>()
        .ok()
        .and_then(|month| MONTHS.get(month.checked_sub(1)?));
    match (month, day.parse::<u32>()) {
        (Some(month), Ok(day)) => format!("{month} {day}, {year}"),
        _ => at.to_owned(),
    }
}

fn messages(workspace: &Workspace, chat_id: &str) -> Result<Vec<ChatMessage>, ticketd_core::Error> {
    let snapshot = workspace.chat_snapshot(chat_id, HISTORY_ITEMS)?;
    Ok(snapshot
        .items
        .into_iter()
        .filter_map(|item| match item {
            // A sub-agent's words are not the Chat's conversation: a fresh session does
            // not take them up as history.
            ChatItem::Message(message) if message.owner == ChatOwner::Main => Some(message),
            _ => None,
        })
        .collect())
}

/// One open view's feed, so it can be closed or told to read a new snapshot.
struct Feed {
    chat_id: String,
    #[cfg(test)]
    retained_output_capacity: (usize, usize),
    /// Pending seen intent changes under the feed map lock.
    seen_retry: watch::Sender<bool>,
    /// Dropped to end the feed.
    _end: oneshot::Sender<()>,
    earlier: mpsc::Sender<EarlierPage>,
}

struct EarlierPage {
    before: i64,
    generation: u64,
    page: ChatHistoryPage,
    done: oneshot::Sender<Outcome<()>>,
}

impl Feed {
    fn set_seen_retry(&self, retry: bool) {
        self.seen_retry
            .send_if_modified(|pending| std::mem::replace(pending, retry) != retry);
    }
}

fn seen_workspace_locked(failure: &ChatFailure) -> bool {
    failure.code == ticketd_core::FailureKind::WorkspaceLocked.code()
}

fn join_response_text(first: &str, next: &str) -> String {
    if first.is_empty() {
        return next.to_owned();
    }
    if next.is_empty() {
        return first.to_owned();
    }
    let trailing = if first.ends_with("\n\n") {
        2
    } else if first.ends_with('\n') {
        1
    } else {
        0
    };
    let leading = if next.starts_with("\n\n") {
        2
    } else if next.starts_with('\n') {
        1
    } else {
        0
    };
    let gap = match trailing + leading {
        0 => "\n\n",
        1 => "\n",
        _ => "",
    };
    format!("{first}{gap}{next}")
}

/// Streams serialized JSON bytes directly into two independently seeded 64-bit hashers
/// without allocating an intermediate `String` or `serde_json::Value` tree.
struct DualHashWriter {
    a: std::collections::hash_map::DefaultHasher,
    b: std::collections::hash_map::DefaultHasher,
}

impl DualHashWriter {
    fn new() -> Self {
        use std::collections::hash_map::RandomState;
        use std::hash::BuildHasher;
        use std::sync::OnceLock;
        static SEEDS: OnceLock<(RandomState, RandomState)> = OnceLock::new();
        let (sa, sb) = SEEDS.get_or_init(|| (RandomState::new(), RandomState::new()));
        Self {
            a: sa.build_hasher(),
            b: sb.build_hasher(),
        }
    }

    fn finish(self) -> (u64, u64) {
        use std::hash::Hasher;
        (self.a.finish(), self.b.finish())
    }
}

impl std::io::Write for DualHashWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        use std::hash::Hasher;
        self.a.write(buf);
        self.b.write(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn item_digest(item: &Item) -> Option<(u64, u64)> {
    let mut writer = DualHashWriter::new();
    serde_json::to_writer(&mut writer, item).ok()?;
    Some(writer.finish())
}

/// What a view's feed remembers between updates.
struct View {
    id: u64,
    chat: Chat,
    /// Active turn shown from a live preview before its row drains to SQLite, so an
    /// intervening `ChatRecord::Chat` cannot clobber `chat.active_turn` back to `None`.
    preview_active_turn: Option<ticketd_core::ChatTurn>,
    seen_retry: watch::Receiver<bool>,
    live: ChatLive,
    tracker: Tracker,
    history_start: Option<i64>,
    /// Current raw rows, so split Turns and runs can be projected after a prepend.
    records: HashMap<String, ChatItem>,
    state: ChatState,
    sequence: u64,
    /// 128-bit digest of the item last sent under each item id, so unchanged items are skipped
    /// without retaining cloned `serde_json::Value` trees or allocating JSON buffers.
    sent: HashMap<String, (u64, u64)>,
    /// Last known Workspace data, also used to project live state during contention.
    around: Surroundings,
    around_stale: bool,
    around_chat_stale: bool,
    around_cursor: Option<(String, i64)>,
    branch_stale: bool,
    folder_stale: bool,
    folder_checked_at: Instant,
    state_dirty: bool,
    saving: Saving,
}

fn item_may_affect_chat_state(item: &ChatItem) -> bool {
    match item {
        ChatItem::Turn(_) | ChatItem::Interaction(_) | ChatItem::SubAgentRun(_) => true,
        ChatItem::Message(message) => {
            message.role == ChatRole::User || message.owner != ChatOwner::Main
        }
        ChatItem::Tool(tool) => tool.owner != ChatOwner::Main,
        ChatItem::Notice(_) | ChatItem::Session(_) => false,
    }
}

/// A save shorter than this is not told: the view would show nothing for it.
const SLOW_SAVE: Duration = Duration::from_millis(300);

/// Whether a save has lasted long enough to tell the view. A save that never ends, such as
/// one that fails, becomes slow once.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Saving {
    No,
    Since(Instant),
    Slow,
}

impl Saving {
    fn now(self, saving: bool) -> Self {
        match self {
            _ if !saving => Self::No,
            Self::No => Self::Since(Instant::now()),
            same => same,
        }
    }

    /// When the save becomes slow, unless it already is.
    fn slow_at(self) -> Option<Instant> {
        match self {
            Self::Since(began) => Some(began + SLOW_SAVE),
            Self::No | Self::Slow => None,
        }
    }
}

/// The overview's rows as last built, kept between wakes.
#[derive(Default)]
struct BuiltRows {
    /// The workspace and the change sequence they were built at.
    valid: bool,
    workspace: String,
    sequence: i64,
    /// Workspace-wide `change_token` when all rows in this cache were freshly read.
    change_token: i64,
    projects: Arc<Vec<Project>>,
    today: HashMap<String, (String, bool)>,
    users: Arc<Vec<Chat>>,
    visible_users: Arc<Vec<Chat>>,
    visible_summaries: Arc<Vec<Summary>>,
    trashed: Arc<Vec<Chat>>,
    rows: HashMap<String, Arc<BuiltRow>>,
    active_ids: Vec<String>,
    archived_ids: Vec<String>,
    trashed_ids: Vec<String>,
    overview: Overview,
}

/// Workspace-backed close flags cached from background overview/workspace refreshes so
/// `CloseRequested` on the main UI thread never opens SQLite synchronously.
#[derive(Default, Clone)]
struct CloseFlags {
    going_chat_ids: Vec<String>,
    going_runs: usize,
    automations_on: bool,
    continues_scheduled: bool,
    weekday_planning_enabled: bool,
}

/// One Chat's row, with the live state and check it was built with.
#[derive(Clone)]
struct BuiltRow {
    live: ChatLive,
    checked: Option<String>,
    summary: Summary,
    ticket_references: Vec<(String, String)>,
}

/// Cached `all_sub_agent_link_pairs()` keyed by `(workspace generation, chat_change_sequence)`.
#[derive(Default)]
struct CachedSubAgentLinks {
    valid: bool,
    workspace: String,
    sequence: i64,
    pairs: SubAgentLinkDigest,
}

struct CachedSnapshotEntry {
    snapshot: Arc<ticketd_core::ChatSnapshot>,
    captured_at: std::time::Instant,
}

/// Cached bounded `ChatSnapshot`s for active Chats keyed by `(workspace generation, sequence)`.
#[derive(Default)]
struct CachedSnapshots {
    workspace: String,
    sequence: i64,
    by_chat: HashMap<String, CachedSnapshotEntry>,
}

/// What each Chat's latest history says for its row, kept until the Chat is written again.
/// What a row takes from outside its Chat, such as a linked ticket's status, is not here.
#[derive(Default)]
struct RowHistories {
    /// The workspace and the change sequence the kept histories are current at.
    workspace: String,
    sequence: i64,
    kept: HashMap<String, Arc<RowHistory>>,
}

struct RowHistory {
    tracker: Tracker,
    latest_turn: Option<String>,
    snapshot_interaction_ids: Vec<String>,
    first_line: Option<String>,
}

#[derive(Default)]
struct RestoreState {
    replacing: bool,
    generation: u64,
    file_previews: VecDeque<file_previews::FilePreviewReceipt>,
    picked_file_receipts: VecDeque<file_previews::PickedFileReceipt>,
    archive_previews: VecDeque<file_previews::ArchivePreview>,
    recordings: Vec<file_previews::RecordingPreview>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct ReviewDelivery {
    status: Option<ReviewHandoff>,
    problem: Option<String>,
    can_retry: bool,
}

impl ReviewDelivery {
    fn failed(status: Option<ReviewHandoff>, error: ChatFailure) -> Self {
        Self {
            status,
            problem: Some(error.message),
            can_retry: true,
        }
    }
}

pub struct Chats {
    open_workspace: WorkspaceOpener,
    adapters: Vec<Arc<dyn HarnessAdapter>>,
    /// Why a harness has no adapter in this run, by harness id.
    unavailable: Vec<(&'static str, String)>,
    context: Option<ContextSource>,
    /// The current Workspace generation and whether replacement is underway.
    restore_state: Mutex<RestoreState>,
    /// Starts on tickets go one at a time, so that two clicks make one Chat.
    ticket_starts: tokio::sync::Mutex<()>,
    planning_starts: tokio::sync::Mutex<()>,
    #[cfg(test)]
    planning_now: Mutex<Option<chrono::DateTime<chrono::Local>>>,
    #[cfg(test)]
    planning_finish_attempts: AtomicU64,
    /// Planning Turns of handoffs that are already followed.
    followed_openings: Mutex<HashSet<String>>,
    /// A restore waits here for in-flight New Chat, worktree, and sub-agent link writes.
    worktree_creations: tokio::sync::RwLock<()>,
    restore_owner: tokio::sync::Mutex<()>,
    host: Mutex<Option<ChatHost>>,
    terminals: OnceLock<Weak<crate::terminal::TerminalRegistry>>,
    /// Per Chat, the failed turn after which "Check again" found the harness usable.
    // ponytail: kept for this run of ticketd only; after a restart the last turn's
    // failure is told again, as past. Store it if that proves annoying.
    checked: Mutex<HashMap<String, String>>,
    feeds: Mutex<HashMap<u64, Feed>>,
    next_feed: AtomicU64,
    fresh: Mutex<HashMap<String, FreshHistory>>,
    /// Chats last shown with their folder missing, so a check can tell what changed.
    missing_folders: Mutex<HashSet<String>>,
    /// The main window has focus: an open Chat is in view only while it does.
    focused: AtomicBool,
    /// Settings > Attention > Chat notifications. The interface keeps the choice.
    notify: AtomicBool,
    /// Shared CLI discovery, fingerprinting, version cache, and picker metadata store.
    locator: Arc<ticketd_chat_host::cli::Locator>,
    /// Named profiles kept alive by running Chats, synced into `HarnessMonitor`.
    live_profiles: Mutex<LiveProfiles>,
    /// Signals the desktop harness usage scheduler when focus or host state moves.
    usage_wake: watch::Sender<u64>,
    /// Wakes the idle advice tending loop when host or advice state moves.
    advice_wake: tokio::sync::Notify,
    built_rows: Mutex<BuiltRows>,
    row_histories: Mutex<RowHistories>,
    sub_agent_links: Mutex<CachedSubAgentLinks>,
    active_snapshots: Mutex<CachedSnapshots>,
    close_flags: Mutex<CloseFlags>,
    codex_accounts: Mutex<CachedCodexAccounts>,
    folder_files_cache: Mutex<Vec<CachedFolderFiles>>,
    projects: watch::Sender<Arc<Vec<Project>>>,
    projects_loaded: AtomicBool,
    /// How often this service borrowed the workspace, for tests that bound it.
    #[cfg(test)]
    workspace_uses: AtomicU64,
    /// How many list rows were built from history.
    #[cfg(test)]
    rows_built: AtomicU64,
    /// How many Chat histories were read from SQLite to build list rows.
    #[cfg(test)]
    row_histories_read: AtomicU64,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

struct RestoreAdmission<'a>(&'a Chats);

impl Drop for RestoreAdmission<'_> {
    fn drop(&mut self) {
        let host = {
            let mut restore = lock(&self.0.restore_state);
            let host = self.0.started_host();
            if let Some(host) = &host {
                host.monitor().invalidate_all_usage();
                host.finish_restore();
            }
            restore.replacing = false;
            host
        };
        if let Some(host) = host {
            host.monitor().resume_usage_after_invalidation();
        }
        self.0.wake_usage();
        self.0.wake_advice();
    }
}

struct OverviewDigestResult {
    overview: Overview,
    rows: Vec<Summary>,
    trashed: Vec<Summary>,
    users: Arc<Vec<Chat>>,
    cursor: (String, i64),
}

impl Chats {
    #[cfg(test)]
    pub fn new(
        open_workspace: WorkspaceOpener,
        adapters: Vec<Arc<dyn HarnessAdapter>>,
        unavailable: Vec<(&'static str, String)>,
        context: Option<ContextSource>,
    ) -> Arc<Self> {
        Self::with_locator(
            open_workspace,
            adapters,
            unavailable,
            context,
            Arc::new(ticketd_chat_host::cli::Locator::in_memory()),
        )
    }

    pub fn with_locator(
        open_workspace: WorkspaceOpener,
        adapters: Vec<Arc<dyn HarnessAdapter>>,
        unavailable: Vec<(&'static str, String)>,
        context: Option<ContextSource>,
        locator: Arc<ticketd_chat_host::cli::Locator>,
    ) -> Arc<Self> {
        Arc::new(Self {
            open_workspace,
            adapters,
            unavailable,
            context,
            restore_state: Mutex::default(),
            worktree_creations: tokio::sync::RwLock::new(()),
            ticket_starts: tokio::sync::Mutex::new(()),
            planning_starts: tokio::sync::Mutex::new(()),
            #[cfg(test)]
            planning_now: Mutex::default(),
            #[cfg(test)]
            planning_finish_attempts: AtomicU64::new(0),
            followed_openings: Mutex::default(),
            restore_owner: tokio::sync::Mutex::new(()),
            host: Mutex::new(None),
            terminals: OnceLock::new(),
            checked: Mutex::new(HashMap::new()),
            feeds: Mutex::new(HashMap::new()),
            next_feed: AtomicU64::new(1),
            fresh: Mutex::new(HashMap::new()),
            missing_folders: Mutex::new(HashSet::new()),
            focused: AtomicBool::new(true),
            // Wait for the page to report the saved notification preference.
            notify: AtomicBool::new(false),
            locator,
            live_profiles: Mutex::default(),
            usage_wake: watch::channel(0).0,
            advice_wake: tokio::sync::Notify::new(),
            built_rows: Mutex::default(),
            row_histories: Mutex::default(),
            sub_agent_links: Mutex::default(),
            active_snapshots: Mutex::default(),
            close_flags: Mutex::default(),
            codex_accounts: Mutex::default(),
            folder_files_cache: Mutex::default(),
            projects: watch::channel(Arc::new(Vec::new())).0,
            projects_loaded: AtomicBool::new(false),
            #[cfg(test)]
            workspace_uses: AtomicU64::new(0),
            #[cfg(test)]
            rows_built: AtomicU64::new(0),
            #[cfg(test)]
            row_histories_read: AtomicU64::new(0),
        })
    }

    pub(crate) fn locator(&self) -> Arc<ticketd_chat_host::cli::Locator> {
        Arc::clone(&self.locator)
    }

    pub(crate) async fn refresh_locator_path(&self) -> bool {
        self.locator.refresh_path_async().await
    }

    /// Why Chats cannot run on this harness here. One harness being unavailable never
    /// stops the others.
    fn unavailable(&self, harness: &str) -> String {
        let reason = self.unavailable.iter().find(|(id, _)| *id == harness);
        reason.map_or_else(
            || {
                format!(
                    "{} is not available in this build of ticketd.",
                    harness_name(harness)
                )
            },
            |(_, reason)| reason.clone(),
        )
    }

    /// Whether an Agent's app can run here, as far as an earlier check found.
    pub(crate) fn agent_app_ready(&self, harness: &str) -> bool {
        self.check_agent_app(harness).is_ok()
    }

    /// Refuses an Agent whose app can't run here, in the words the app's status says.
    /// It reads what an earlier check found, so a start waits for no probe.
    fn check_agent_app(&self, harness: &str) -> Outcome<()> {
        if !self
            .adapters
            .iter()
            .any(|a| a.harness().key.as_str() == harness)
        {
            return Err(failed(self.unavailable(harness)));
        }
        let (descriptor, host, target) =
            self.resolve_harness_target(harness, None, || self.unavailable(harness))?;
        let status = host
            .monitor()
            .snapshot(target)
            .and_then(|snapshot| self.status_from_snapshot(descriptor, &snapshot));
        match status {
            Some(status)
                if matches!(
                    status.status,
                    HarnessState::NotInstalled | HarnessState::Incompatible
                ) =>
            {
                Err(failed(status.message.unwrap_or_default()))
            }
            _ => Ok(()),
        }
    }

    fn workspace(&self) -> Outcome<WorkspaceGuard> {
        #[cfg(test)]
        self.workspace_uses.fetch_add(1, Ordering::SeqCst);
        Ok((self.open_workspace)()?)
    }

    pub(crate) fn review_workspace(&self) -> Result<WorkspaceGuard, ticketd_core::Error> {
        (self.open_workspace)()
    }

    /// The one host of this process, started on first use.
    fn host(&self) -> Outcome<ChatHost> {
        self.host_with_generation().map(|(host, _)| host)
    }

    fn started_host_with_generation(&self) -> Option<Outcome<(ChatHost, u64)>> {
        let restore = lock(&self.restore_state);
        if restore.replacing {
            return Some(Err(failed(RESTORING_WORKSPACE)));
        }
        let generation = restore.generation;
        let host = lock(&self.host);
        host.as_ref().map(|host| Ok((host.clone(), generation)))
    }

    async fn host_with_generation_async(self: &Arc<Self>) -> Outcome<(ChatHost, u64)> {
        if let Some(result) = self.started_host_with_generation() {
            return result;
        }
        let chats = Arc::clone(self);
        blocking(move || chats.host_with_generation())
            .await
            .map_err(|error| failed(error.to_string()))?
    }

    /// Async-safe host accessor: takes the fast path when already initialized and
    /// offloads cold-start SQLite/replay initialization to the blocking pool.
    pub(crate) async fn host_async(self: &Arc<Self>) -> Outcome<ChatHost> {
        self.host_with_generation_async()
            .await
            .map(|(host, _)| host)
    }

    fn cached_projects(&self) -> Option<Arc<Vec<Project>>> {
        self.projects_loaded
            .load(Ordering::Acquire)
            .then(|| self.projects.borrow().clone())
    }

    fn projects_for(&self, workspace: &Workspace) -> Outcome<Arc<Vec<Project>>> {
        match self.cached_projects() {
            Some(projects) => Ok(projects),
            None => Ok(Arc::new(workspace.list_projects()?)),
        }
    }

    fn host_with_generation(&self) -> Outcome<(ChatHost, u64)> {
        self.automation_host_with_generation()
            .map_err(|error| match error {
                HostError::Restoring => failed(RESTORING_WORKSPACE),
                error => error.into(),
            })
    }

    fn check_restore_generation(&self, generation: u64) -> Outcome<()> {
        let restore = lock(&self.restore_state);
        if restore.replacing || restore.generation != generation {
            return Err(failed(RESTORING_WORKSPACE));
        }
        Ok(())
    }

    pub(crate) fn set_handover_terminals(&self, registry: &Arc<crate::terminal::TerminalRegistry>) {
        let _ = self.terminals.set(Arc::downgrade(registry));
    }

    /// The one host, started if it has not been yet.
    pub fn automation_host(&self) -> Result<ChatHost, HostError> {
        self.automation_host_with_generation().map(|(host, _)| host)
    }

    fn automation_host_with_generation(&self) -> Result<(ChatHost, u64), HostError> {
        let restore = lock(&self.restore_state);
        if restore.replacing {
            return Err(HostError::Restoring);
        }
        let generation = restore.generation;
        let mut host = lock(&self.host);
        if let Some(host) = host.as_ref() {
            return Ok((host.clone(), generation));
        }
        let started = ChatHost::with_context_and_locator(
            self.open_workspace.clone(),
            self.adapters.clone(),
            self.context.clone(),
            Arc::clone(&self.locator),
        )?;
        if let Some(registry) = self.terminals.get() {
            started.set_handover_terminal_source(crate::handover_access::terminal_source(
                registry.clone(),
            ));
        }
        // Which saved inputs are addressed to an Agent, and what to supply with them.
        started.set_addressing(ticketd_chat_host::with_advice(Arc::new(
            |workspace, chat, message| {
                workspace
                    .address_chat_input(chat, message)
                    .map_err(|error| error.to_string())
            },
        )));
        *host = Some(started.clone());
        drop(host);
        self.wake_usage();
        self.wake_advice();
        Ok((started, generation))
    }

    fn check_new_chat_generation(&self, generation: u64) -> Outcome<()> {
        let restore = lock(&self.restore_state);
        if restore.generation != generation {
            return Err(stale(
                "The workspace changed while preparing this Chat. Try again.",
            ));
        }
        if restore.replacing {
            return Err(failed(RESTORING_WORKSPACE));
        }
        Ok(())
    }

    /// Moves whenever any Chat record was written or live state changed; cheap to read.
    #[cfg(test)]
    pub fn digest(&self) -> Option<(i64, Vec<(String, ChatLive)>)> {
        let host = self.started_host()?;
        let sequence = self.workspace().ok()?.chat_change_sequence().ok()?;
        let mut live: Vec<_> = host.live().into_iter().collect();
        live.sort_by(|a, b| a.0.cmp(&b.0));
        Some((sequence, live))
    }

    pub(crate) fn started_host(&self) -> Option<ChatHost> {
        lock(&self.host).clone()
    }

    fn live_states(&self) -> HashMap<String, ChatLive> {
        self.started_host()
            .map(|host| host.live())
            .unwrap_or_default()
    }

    pub(crate) fn live(&self, chat_id: &str) -> ChatLive {
        self.started_host()
            .map(|host| host.live_for(chat_id))
            .unwrap_or_else(ChatLive::idle)
    }

    /// Chats with work in progress or a request waiting, which Quit or closing would affect.
    pub fn working(&self) -> usize {
        self.started_host()
            .map(|host| host.working_count())
            .unwrap_or(0)
    }

    /// What quitting would stop now.
    /// Runs are read from the Workspace, so one between agents counts too; when it
    /// cannot be read, every live Chat counts as a Chat rather than nothing at all.
    pub fn stopping(&self) -> Stopping {
        let mut live = self
            .started_host()
            .map(|host| host.stopping_chat_ids())
            .unwrap_or_default();
        let going = self
            .workspace()
            .ok()
            .and_then(|workspace| workspace.running_automation_runs().ok())
            .unwrap_or_default();
        for chat_id in &going.chat_ids {
            live.remove(chat_id);
        }
        Stopping {
            chats: live.len(),
            runs: going.runs,
        }
    }

    /// Whether any Automation is on for this device. One that is keeps ticketd in the
    /// tray when the window closes, since Automations run only in this process.
    #[cfg(test)]
    pub fn automations_on(&self) -> bool {
        self.workspace()
            .is_ok_and(|workspace| workspace.any_automation_on().unwrap_or(false))
    }

    /// Whether any non-trashed user Chat waits to continue after a usage limit resets.
    /// Keeps ticketd in the tray when the window closes, just like an Automation that is on.
    #[cfg(test)]
    pub fn continues_scheduled(&self) -> bool {
        self.workspace()
            .is_ok_and(|workspace| workspace.any_chat_continue_scheduled().unwrap_or(false))
    }

    fn refresh_close_flags_in(&self, workspace: &Workspace) -> CloseFlags {
        let flags = workspace
            .read(|workspace| {
                let going = workspace.running_automation_runs().unwrap_or_default();
                let automations_on = workspace.any_automation_on().unwrap_or(false);
                let continues_scheduled = workspace.any_chat_continue_scheduled().unwrap_or(false);
                let weekday_planning_enabled = workspace
                    .planning_settings()
                    .map(|settings| settings.weekday)
                    .unwrap_or(false);
                Ok(CloseFlags {
                    going_chat_ids: going.chat_ids.into_iter().collect(),
                    going_runs: going.runs,
                    automations_on,
                    continues_scheduled,
                    weekday_planning_enabled,
                })
            })
            .unwrap_or_default();
        *lock(&self.close_flags) = flags.clone();
        flags
    }

    /// Reads what closing the window needs in a single Workspace checkout:
    /// `(stopping, keeps_running_flags)`.
    pub fn close_check(&self) -> (Stopping, bool) {
        let mut live = self
            .started_host()
            .map(|host| host.stopping_chat_ids())
            .unwrap_or_default();
        let flags = self
            .workspace()
            .ok()
            .map(|workspace| self.refresh_close_flags_in(&workspace))
            .unwrap_or_default();
        for chat_id in &flags.going_chat_ids {
            live.remove(chat_id);
        }
        (
            Stopping {
                chats: live.len(),
                runs: flags.going_runs,
            },
            flags.automations_on || flags.continues_scheduled || flags.weekday_planning_enabled,
        )
    }

    /// Live stopping Chats combined with the last workspace close flags read in the
    /// background, without touching SQLite on the main UI thread.
    pub fn cached_close_check(&self) -> (Stopping, bool) {
        let mut live = self
            .started_host()
            .map(|host| host.stopping_chat_ids())
            .unwrap_or_default();
        let flags = lock(&self.close_flags).clone();
        for chat_id in &flags.going_chat_ids {
            live.remove(chat_id);
        }
        (
            Stopping {
                chats: live.len(),
                runs: flags.going_runs,
            },
            flags.automations_on || flags.continues_scheduled || flags.weekday_planning_enabled,
        )
    }

    /// Clears cached local Codex account display names after account mutations.
    pub(crate) fn invalidate_codex_account_names(&self) {
        invalidate_codex_account_names(&self.codex_accounts);
    }

    /// The last overview counts built, without touching SQLite.
    pub fn cached_overview(&self) -> Option<Overview> {
        let built = lock(&self.built_rows);
        built.valid.then(|| built.overview.clone())
    }

    /// Stops running Chats and refuses requests from existing clones of the host.
    async fn stop_for_restore(&self) -> Result<Vec<UnconfirmedCleanup>, UnconfirmedCleanup> {
        match self.started_host() {
            Some(host) => host.begin_restore().await,
            None => Ok(Vec::new()),
        }
    }

    /// Reconcile work with no runtime behind it. The installed queues were paused
    /// in the staged database before replacement.
    fn reconcile_restored_workspace(&self) -> Outcome<()> {
        let reconciled = self.workspace().and_then(|mut workspace| {
            let restored = TurnEnding::StoppedByTicketd(StopReason::Restore);
            workspace.mark_chat_contact_lost(
                None,
                &restored.detail().unwrap_or_default(),
                &restored.key(),
            )?;
            Ok(())
        });
        // Views read a new snapshot: their cursors belong to the replaced records.
        lock(&self.feeds).clear();
        lock(&self.checked).clear();
        *lock(&self.built_rows) = BuiltRows::default();
        *lock(&self.row_histories) = RowHistories::default();
        *lock(&self.sub_agent_links) = CachedSubAgentLinks::default();
        *lock(&self.active_snapshots) = CachedSnapshots::default();
        *lock(&self.close_flags) = CloseFlags::default();
        self.projects_loaded.store(false, Ordering::Release);
        invalidate_codex_account_names(&self.codex_accounts);
        reconciled
    }

    /// Replaces the workspace with a backup through `replace`. A backup that fails
    /// review stops nothing. Once installed, nothing restored runs automatically.
    pub async fn restore(
        self: &Arc<Self>,
        backup: PathBuf,
        replace: impl FnOnce(PathBuf) -> Result<Option<PathBuf>, ticketd_core::Error> + Send + 'static,
    ) -> Result<Restored, String> {
        let chats = self.clone();
        // A cancelled caller cannot abandon a replacement already running on a blocking thread.
        tokio::spawn(async move {
            let _owner = chats.restore_owner.try_lock().map_err(|_| {
                "A workspace restore is already in progress. Try again when it has finished."
                    .to_owned()
            })?;
            let open = chats.open_workspace.clone();
            let checked = backup.clone();
            let check = tokio::task::spawn_blocking(move || restorable(&open, &checked)).await;
            // If the check did not run, replacement still checks the backup.
            if let Ok(result) = check {
                result?;
            }
            {
                let _worktrees = chats.worktree_creations.write().await;
                lock(&chats.restore_state).replacing = true;
            }
            let _admission = RestoreAdmission(&chats);
            let unconfirmed = chats.stop_for_restore().await.map_err(|blocked| {
                format!(
                    "The workspace could not be restored because {}.",
                    blocked.reason,
                )
            })?;
            {
                let mut restore = lock(&chats.restore_state);
                restore.generation += 1;
                restore.file_previews.clear();
                restore.picked_file_receipts.clear();
                restore.recordings.clear();
                restore.archive_previews.clear();
            }
            let restored = tokio::task::spawn_blocking(move || replace(backup))
                .await
                .map_err(|error| error.to_string())?;
            let (safety, sync_warning) = match restored {
                Ok(safety) => (safety, None),
                Err(ticketd_core::Error::RestoreInstalled { safety, source }) => (
                    safety,
                    Some(format!(
                        "The final Workspace directory sync failed ({source})."
                    )),
                ),
                Err(error) => return Err(error.to_string()),
            };
            let reconcile = Arc::clone(&chats);
            let reconciled = blocking(move || reconcile.reconcile_restored_workspace())
                .await
                .unwrap_or_else(|error| Err(failed(error.to_string())));
            Ok(restore_outcome(
                safety,
                sync_warning,
                reconciled,
                unconfirmed.len(),
            ))
        })
        .await
        .map_err(|error| error.to_string())?
    }

    /// Stops app-owned execution with bounded cleanup. The host accepts nothing afterwards.
    pub async fn quit(&self) -> Vec<UnconfirmedCleanup> {
        let unconfirmed = match self.started_host() {
            Some(host) => {
                // Before the host ends the turns, so saved answers are kept.
                self.interrupt_advice().await;
                host.monitor().invalidate_all_usage();
                host.quit().await
            }
            None => Vec::new(),
        };
        self.wake_usage();
        unconfirmed
    }

    pub fn cancel_quit(&self) {
        if let Some(host) = self.started_host() {
            host.cancel_quit();
            host.monitor().resume_usage_after_invalidation();
        }
        self.wake_usage();
    }

    /// Refreshes only Project data on a Workspace wake. Open Chat views follow this separately.
    #[cfg(test)]
    pub fn refresh_projects(&self) -> Outcome<bool> {
        let workspace = self.workspace()?;
        self.refresh_projects_in(&workspace)
    }

    fn refresh_projects_in(&self, workspace: &Workspace) -> Outcome<bool> {
        let projects = workspace.list_projects()?;
        let changed = self.projects.send_if_modified(|previous| {
            if **previous == projects {
                return false;
            }
            *previous = Arc::new(projects);
            true
        });
        self.projects_loaded.store(true, Ordering::Release);
        Ok(changed)
    }

    fn publish_agent_answers_in(&self, workspace: &mut Workspace) {
        if self.started_host().is_some_and(|host| host.stops_unsaved()) {
            return;
        }
        if let Err(error) = workspace.publish_agent_answers() {
            let failure = ChatFailure::from(error);
            tracing::warn!(error_kind = failure.code, "could not publish Agent answers");
        }
    }

    /// Starts the host and subscribes to its change signal.
    pub fn changed(&self) -> Outcome<watch::Receiver<u64>> {
        Ok(self.host()?.changed())
    }

    /// "active", "archived" or "trashed", to open the Chat under the right list.
    pub fn chat_retention(&self, chat_id: &str) -> Outcome<&'static str> {
        let chat = self.workspace()?.chat(chat_id)?;
        Ok(if chat.trashed {
            "trashed"
        } else if chat.archived {
            "archived"
        } else {
            "active"
        })
    }

    /// Chats open in a view while the window has focus. A visible list row is not a view.
    pub fn in_view(&self) -> HashSet<String> {
        let feeds = lock(&self.feeds);
        if !self.is_focused() {
            return HashSet::new();
        }
        feeds.values().map(|feed| feed.chat_id.clone()).collect()
    }

    /// The window gained or lost focus. Regaining it marks the open Chats seen and
    /// reads them again, so a branch switched outside ticketd shows. When any Harness
    /// is `NotInstalled`, focus also refreshes terminal `PATH` in the background so
    /// focus-return work never stalls behind a login shell or Registry query.
    pub async fn set_focused(self: &Arc<Self>, focused: bool) {
        let visible = {
            let feeds = lock(&self.feeds);
            self.focused.store(focused, Ordering::SeqCst);
            let mut visible = HashMap::new();
            for (&id, feed) in feeds.iter() {
                feed.set_seen_retry(focused);
                if focused {
                    visible.insert(feed.chat_id.clone(), id);
                }
            }
            visible
        };
        self.wake_usage();
        if focused
            && let Some(host) = self.started_host()
            && host.monitor().has_not_installed()
        {
            let monitor = Arc::clone(host.monitor());
            tokio::spawn(async move {
                monitor.refresh_not_installed_on_focus().await;
            });
        }
        for (chat_id, id) in visible {
            self.retry_seen(id, &chat_id).await;
            log_failure(
                Some(&chat_id),
                "read the Chat again",
                self.reread(&chat_id).await,
            );
        }
    }

    /// Tells the Chat's views to read its state again.
    async fn reread(self: &Arc<Self>, chat_id: &str) -> Outcome<()> {
        Ok(self.host_async().await?.notify_changed(chat_id).await?)
    }

    pub fn notifies(&self) -> bool {
        self.notify.load(Ordering::SeqCst)
    }

    pub fn set_notify(&self, notify: bool) {
        self.notify.store(notify, Ordering::SeqCst);
    }

    fn try_mark_seen(
        workspace: &mut Outcome<WorkspaceGuard>,
        chat_id: &str,
    ) -> Outcome<Option<Chat>> {
        let workspace = workspace.as_mut().map_err(|failure| failure.clone())?;
        Ok(workspace.try_mark_chat_seen(chat_id)?)
    }

    async fn publish_seen(self: &Arc<Self>, chat_id: &str, seen: Outcome<Option<Chat>>) {
        let result = match seen {
            Ok(Some(_)) => self.reread(chat_id).await,
            Ok(None) => Ok(()),
            Err(failure) if seen_workspace_locked(&failure) => return,
            Err(failure) => Err(failure),
        };
        log_failure(Some(chat_id), "mark the Chat seen", result);
    }

    fn request_seen(&self, id: u64) -> bool {
        let feeds = lock(&self.feeds);
        if self.is_focused()
            && let Some(feed) = feeds.get(&id)
        {
            feed.set_seen_retry(true);
            return true;
        }
        false
    }

    fn apply_pending_seen(
        &self,
        id: u64,
        mut workspace: Outcome<WorkspaceGuard>,
    ) -> Option<Outcome<Option<Chat>>> {
        // A restore may have begun during checkout. Leave any pending intent with
        // its original feed, which survives only if replacement fails.
        let restore = lock(&self.restore_state);
        if restore.replacing {
            return None;
        }
        // Checkout and notification are outside this lock. Only the immediate write
        // shares ordering with feed close, focus, and explicit read-state changes.
        let feeds = lock(&self.feeds);
        let feed = feeds.get(&id)?;
        if !self.is_focused() || !*feed.seen_retry.borrow() {
            return None;
        }
        let seen = Self::try_mark_seen(&mut workspace, &feed.chat_id);
        feed.set_seen_retry(seen.as_ref().is_err_and(seen_workspace_locked));
        Some(seen)
    }

    async fn retry_seen(self: &Arc<Self>, id: u64, chat_id: &str) {
        let chats = Arc::clone(self);
        let seen = blocking(move || {
            let workspace = match chats.automation_host() {
                Err(HostError::Restoring) => return None,
                result => result
                    .map_err(ChatFailure::from)
                    .and_then(|_| chats.workspace()),
            };
            chats.apply_pending_seen(id, workspace)
        })
        .await
        .ok()
        .flatten();
        if let Some(seen) = seen {
            self.publish_seen(chat_id, seen).await;
        }
    }

    fn write_explicit_seen<T>(
        &self,
        chat_id: &str,
        write: impl FnOnce() -> Result<T, ticketd_core::Error>,
    ) -> Outcome<T> {
        // Like a pending retry, an explicit write takes this lock only for a
        // bounded Workspace attempt. A failed action leaves any retry intact.
        let feeds = lock(&self.feeds);
        let written = write()?;
        for feed in feeds.values().filter(|feed| feed.chat_id == chat_id) {
            feed.set_seen_retry(false);
        }
        Ok(written)
    }

    async fn save_workspace_change<T: Send + 'static>(
        self: &Arc<Self>,
        chat_id: &str,
        change: impl FnOnce(&Self, &mut Workspace, &str) -> Outcome<T> + Send + 'static,
    ) -> Outcome<(ChatHost, T)> {
        let chats = Arc::clone(self);
        let chat_id = chat_id.to_owned();
        blocking(move || {
            let host = chats.host()?;
            let mut workspace = chats.workspace()?;
            let saved = change(&chats, &mut workspace, &chat_id)?;
            Ok((host, saved))
        })
        .await
        .map_err(|error| failed(error.to_string()))?
    }

    /// Mark as read: clears an unseen outcome, never a live request.
    pub async fn mark_read(self: &Arc<Self>, chat_id: &str) -> Outcome<()> {
        let (host, updated) = self
            .save_workspace_change(chat_id, |chats, workspace, id| {
                chats.write_explicit_seen(id, || workspace.try_mark_chat_seen(id))
            })
            .await?;
        if updated.is_some() {
            host.notify_changed(chat_id).await?;
        }
        Ok(())
    }

    pub async fn dismiss_turn_attention(
        self: &Arc<Self>,
        chat_id: &str,
        turn_id: String,
    ) -> Outcome<()> {
        self.change_turn_attention(chat_id, turn_id, None).await
    }

    pub async fn change_turn_attention(
        self: &Arc<Self>,
        chat_id: &str,
        turn_id: String,
        undo: Option<bool>,
    ) -> Outcome<()> {
        let (host, ()) = self
            .save_workspace_change(chat_id, move |_, workspace, id| {
                match undo {
                    Some(undo) => {
                        workspace.set_chat_turn_attention_dismissed(id, &turn_id, !undo)?
                    }
                    None => workspace.dismiss_chat_turn_attention(id, &turn_id)?,
                }
                Ok(())
            })
            .await?;
        Ok(host.notify_changed(chat_id).await?)
    }

    pub async fn continue_interrupted(&self, chat_id: &str, turn_id: &str) -> Outcome<()> {
        Ok(self.host()?.continue_interrupted(chat_id, turn_id).await?)
    }

    /// Mark as unread: the last turn reads as unseen until the Chat is next opened.
    pub async fn mark_unread(self: &Arc<Self>, chat_id: &str) -> Outcome<()> {
        let (host, _) = self
            .save_workspace_change(chat_id, |chats, workspace, id| {
                chats.write_explicit_seen(id, || {
                    workspace.try_chat_write(|workspace| workspace.mark_chat_unread(id))
                })
            })
            .await?;
        Ok(host.notify_changed(chat_id).await?)
    }

    /// The person had the transcript in view through `item_id`, a transcript item. It
    /// is kept with the Chat so the New marker is placed after it the next time the
    /// Chat opens, also after ticketd restarts. Nothing is announced.
    pub fn read_through(&self, chat_id: &str, item_id: &str) -> Outcome<()> {
        // A turn's timing item is named after its turn.
        let record = item_id.strip_prefix("turn:").unwrap_or(item_id);
        let record = handover_view::record_of(record);
        let mut workspace = self.workspace()?;
        // A sub-agent's row has an ID of the view's own (`{sub-agent}:row-{run}`): it is
        // kept as the item read, and placed where the run it shows began.
        if let Some((native_id, run)) = record.rsplit_once(":row-")
            && let Ok(run) = run.parse::<i64>()
            && let Some(sub_agent) = workspace.chat_sub_agent(chat_id, native_id)?
            && let Some(run) = sub_agent.runs.iter().find(|stored| stored.run == run)
        {
            workspace.mark_chat_read_through_at(chat_id, record, &run.id)?;
            return Ok(());
        }
        workspace.mark_chat_read_through(chat_id, record)?;
        Ok(())
    }

    pub async fn set_muted(self: &Arc<Self>, chat_id: &str, muted: bool) -> Outcome<()> {
        let (host, _) = self
            .save_workspace_change(chat_id, move |_, workspace, id| {
                Ok(workspace.set_chat_muted(id, muted)?)
            })
            .await?;
        Ok(host.notify_changed(chat_id).await?)
    }

    pub async fn set_pinned(self: &Arc<Self>, chat_id: &str, pinned: bool) -> Outcome<()> {
        let (host, _) = self
            .save_workspace_change(chat_id, move |_, workspace, id| {
                Ok(workspace.set_chat_pinned(id, pinned)?)
            })
            .await?;
        Ok(host.notify_changed(chat_id).await?)
    }

    fn summaries_for(
        &self,
        workspace: &Workspace,
        chats: &[Chat],
        projects: &[Project],
        live: &HashMap<String, ChatLive>,
        today: &HashMap<String, (String, bool)>,
    ) -> Outcome<Vec<Summary>> {
        if chats.is_empty() {
            return Ok(Vec::new());
        }
        // ponytail: one bounded history read per relevant Chat; add a core summary query when a
        // workspace holds enough Chats for the list to feel slow.
        let (generation, sequence) = workspace.chat_change_cursor()?;
        let mut summaries = Vec::with_capacity(chats.len());
        let tickets = workspace.chat_list_tickets(chats)?;
        let folder_available = resolve_folder_availability(workspace, chats)?;
        let mut histories = Vec::with_capacity(chats.len());
        for chat in chats {
            histories.push(self.row_history_with_cursor(workspace, chat, &generation, sequence)?);
        }
        let turn_pairs: Vec<(&str, &str)> = chats
            .iter()
            .zip(&histories)
            .filter_map(|(chat, history)| {
                history
                    .latest_turn
                    .as_deref()
                    .map(|turn| (chat.id.as_str(), turn))
            })
            .collect();
        let tracked_turns = if turn_pairs.is_empty() {
            HashSet::new()
        } else {
            workspace.main_turn_has_ticket_work_batch(&turn_pairs)?
        };
        let checked_snapshot = lock(&self.checked).clone();
        let idle = ChatLive::idle();
        for (((chat, tickets), available), history) in chats
            .iter()
            .zip(tickets)
            .zip(folder_available)
            .zip(histories)
        {
            let chat_live = live.get(&chat.id).unwrap_or(&idle);
            let tracked_main_turn =
                history.latest_turn.is_some() && tracked_turns.contains(&chat.id);
            let mut summary = self.summary_with(
                workspace,
                chat,
                projects,
                chat_live,
                SummaryHints {
                    tickets: Some(tickets),
                    cursor: Some((&generation, sequence)),
                    folder_available: Some(available),
                    history: Some(history),
                    tracked_main_turn: Some(tracked_main_turn),
                    checked: Some(checked_snapshot.get(&chat.id).cloned()),
                },
            )?;
            summary.today_todo_id = today.get(&chat.id).map(|(row, _)| row.clone());
            today::hide_unavailable_today_answer(workspace, &mut summary)?;
            summaries.push(summary);
        }
        Ok(summaries)
    }

    fn row_history_with_cursor(
        &self,
        workspace: &Workspace,
        chat: &Chat,
        generation: &str,
        sequence: i64,
    ) -> Outcome<Arc<RowHistory>> {
        let chat_id = chat.id.as_str();
        let stale_since = {
            let mut histories = lock(&self.row_histories);
            if histories.workspace != generation {
                *histories = RowHistories {
                    workspace: generation.to_owned(),
                    sequence,
                    kept: HashMap::new(),
                };
                None
            } else if histories.sequence < sequence {
                if histories.kept.is_empty() {
                    histories.sequence = sequence;
                    None
                } else {
                    Some(histories.sequence)
                }
            } else {
                if let Some(kept) = histories.kept.get(chat_id) {
                    return Ok(kept.clone());
                }
                None
            }
        };
        if let Some(since) = stale_since {
            let changed = workspace.chats_changed_since(since)?;
            let mut histories = lock(&self.row_histories);
            if histories.workspace == generation && histories.sequence == since {
                for (chat, _) in changed {
                    histories.kept.remove(&chat);
                }
                histories.sequence = sequence;
            }
            if histories.workspace == generation
                && histories.sequence >= sequence
                && let Some(kept) = histories.kept.get(chat_id)
            {
                return Ok(kept.clone());
            }
        }
        #[cfg(test)]
        self.row_histories_read.fetch_add(1, Ordering::SeqCst);
        let snapshot =
            self.active_snapshot_with_cursor(workspace, chat_id, generation, sequence)?;
        let snapshot_interaction_ids = snapshot
            .items
            .iter()
            .filter_map(|item| match item {
                ChatItem::Interaction(interaction) => Some(interaction.id.clone()),
                _ => None,
            })
            .collect();
        // The sub-agents too: a row names the one that asks for approval.
        let mut tracker = Tracker::from_snapshot(&snapshot.items, &snapshot.sub_agents)
            .with_turn_harnesses(&snapshot.turn_harnesses)
            .with_background_tasks(&snapshot.background_tasks);
        // A long turn's own record can lie outside the window; the row still says it.
        let turn = workspace.chat_latest_turn(chat_id)?;
        let latest_turn = turn.as_ref().map(|turn| turn.id.clone());
        if let Some(turn) = turn {
            tracker.note(&ChatItem::Turn(turn));
        }
        tracker.release_for_row();
        let first_line = first_line_if_cut(workspace, chat)?;
        let history = Arc::new(RowHistory {
            tracker,
            latest_turn,
            snapshot_interaction_ids,
            first_line,
        });
        let mut histories = lock(&self.row_histories);
        // Another pass may have moved on while this history was read.
        if histories.workspace == generation && histories.sequence == sequence {
            histories.kept.insert(chat_id.to_owned(), history.clone());
        }
        Ok(history)
    }

    /// One Chat's list row: its latest history, with what is outside the Chat read fresh.
    fn summary_with(
        &self,
        workspace: &Workspace,
        chat: &Chat,
        projects: &[Project],
        live: &ChatLive,
        hints: SummaryHints<'_>,
    ) -> Outcome<Summary> {
        #[cfg(test)]
        self.rows_built.fetch_add(1, Ordering::SeqCst);
        let history = match hints.history {
            Some(history) => history,
            None => match hints.cursor {
                Some((generation, sequence)) => {
                    self.row_history_with_cursor(workspace, chat, generation, sequence)?
                }
                None => {
                    // Read first: a write after it is caught by the next call.
                    let (generation, sequence) = workspace.chat_change_cursor()?;
                    self.row_history_with_cursor(workspace, chat, &generation, sequence)?
                }
            },
        };
        let mut tracker = std::borrow::Cow::Borrowed(&history.tracker);
        // A request still waiting keeps its asker, however much history came after it.
        let all_live_in_snapshot = live.interactions.iter().all(|asked| {
            history
                .snapshot_interaction_ids
                .iter()
                .any(|id| id == &asked.interaction_id)
        });
        if !all_live_in_snapshot {
            for request in live_requests_outside(workspace, &chat.id, live, &[])? {
                tracker.to_mut().note(&request);
            }
        }
        let tracked_main_turn = match hints.tracked_main_turn {
            Some(tracked) => tracked,
            None => match &history.latest_turn {
                Some(turn) => workspace.main_turn_has_ticket_work(&chat.id, turn)?,
                None => false,
            },
        };
        let checked_turn = match hints.checked {
            Some(checked) => checked,
            None => self.checked(&chat.id),
        };
        let mut summary = chat_view::summary(
            chat,
            live,
            &tracker,
            &list_surroundings(
                workspace,
                chat,
                projects,
                checked_turn,
                live,
                &self.missing_folders,
                RowInputs {
                    tickets: hints.tickets,
                    folder_available: hints.folder_available,
                    first_line: Some(history.first_line.clone()),
                },
            )?,
        );
        summary.tracked_main_turn = tracked_main_turn;
        summary.planning = workspace.is_today_planning_chat(&chat.id)?;
        match workspace.chat_handed_to(&chat.id)? {
            Some(owner) => {
                summary.for_this_chat_only = owner.for_this_chat_only;
                summary.started_agent_name = owner.agent.map(|agent| agent.name);
            }
            None if summary.first_ticket.is_some() => {
                summary.started_agent_name = workspace.started_chat_agent_name(&chat.id)?;
            }
            None => {}
        }
        let live_requests: Vec<_> = live
            .interactions
            .iter()
            .map(|request| request.interaction_id.as_str())
            .collect();
        summary.legacy_ticket_request =
            workspace.legacy_ticket_request(&chat.id, &live_requests)?;
        Ok(summary)
    }

    fn sub_agent_link_pairs_in(
        &self,
        workspace: &Workspace,
        generation: &str,
        sequence: i64,
    ) -> Result<SubAgentLinkDigest, ticketd_core::Error> {
        {
            let cached = lock(&self.sub_agent_links);
            if cached.valid && cached.workspace == generation && cached.sequence == sequence {
                return Ok(cached.pairs.clone());
            }
        }
        let pairs = workspace.all_sub_agent_link_pairs()?;
        let mut cached = lock(&self.sub_agent_links);
        if !cached.valid || cached.workspace != generation || sequence >= cached.sequence {
            *cached = CachedSubAgentLinks {
                valid: true,
                workspace: generation.to_owned(),
                sequence,
                pairs: pairs.clone(),
            };
        }
        Ok(pairs)
    }

    fn active_snapshot_with_cursor(
        &self,
        workspace: &Workspace,
        chat_id: &str,
        generation: &str,
        sequence: i64,
    ) -> Outcome<Arc<ticketd_core::ChatSnapshot>> {
        let now = std::time::Instant::now();
        {
            let mut cached = lock(&self.active_snapshots);
            if cached.workspace == generation && cached.sequence == sequence {
                cached.by_chat.retain(|_, entry| {
                    now.saturating_duration_since(entry.captured_at) < ACTIVE_SNAPSHOTS_TTL
                });
                if let Some(entry) = cached.by_chat.get(chat_id) {
                    return Ok(Arc::clone(&entry.snapshot));
                }
            }
        }
        let snapshot = Arc::new(workspace.chat_snapshot(chat_id, SUMMARY_ITEMS)?);
        let captured_at = std::time::Instant::now();
        let mut cached = lock(&self.active_snapshots);
        if cached.workspace != generation || sequence > cached.sequence {
            cached.workspace = generation.to_owned();
            cached.sequence = sequence;
            cached.by_chat.clear();
        }
        if cached.workspace == generation && cached.sequence == sequence {
            cached.by_chat.retain(|_, entry| {
                captured_at.saturating_duration_since(entry.captured_at) < ACTIVE_SNAPSHOTS_TTL
            });
            if !cached.by_chat.contains_key(chat_id)
                && cached.by_chat.len() >= ACTIVE_SNAPSHOTS_MAX
                && let Some(oldest_id) = cached
                    .by_chat
                    .iter()
                    .min_by_key(|(_, entry)| entry.captured_at)
                    .map(|(id, _)| id.clone())
            {
                cached.by_chat.remove(&oldest_id);
            }
            cached.by_chat.insert(
                chat_id.to_owned(),
                CachedSnapshotEntry {
                    snapshot: Arc::clone(&snapshot),
                    captured_at,
                },
            );
        }
        Ok(snapshot)
    }

    fn evict_expired_active_snapshots(&self, generation: &str, sequence: i64) {
        let now = std::time::Instant::now();
        let mut cached = lock(&self.active_snapshots);
        if cached.by_chat.is_empty() {
            return;
        }
        if cached.workspace != generation || sequence > cached.sequence {
            cached.workspace = generation.to_owned();
            cached.sequence = sequence;
            cached.by_chat.clear();
            return;
        }
        cached.by_chat.retain(|_, entry| {
            now.saturating_duration_since(entry.captured_at) < ACTIVE_SNAPSHOTS_TTL
        });
    }

    fn prune_active_snapshots(&self, generation: &str, sequence: i64, active_ids: &[String]) {
        let now = std::time::Instant::now();
        let mut cached = lock(&self.active_snapshots);
        if cached.by_chat.is_empty() {
            return;
        }
        if cached.workspace != generation || sequence > cached.sequence {
            cached.workspace = generation.to_owned();
            cached.sequence = sequence;
            cached.by_chat.clear();
            return;
        }
        let active_set: HashSet<&str> = active_ids.iter().map(String::as_str).collect();
        cached.by_chat.retain(|chat_id, entry| {
            active_set.contains(chat_id.as_str())
                && now.saturating_duration_since(entry.captured_at) < ACTIVE_SNAPSHOTS_TTL
        });
    }

    fn ticket_references_for_cursor(
        &self,
        generation: &str,
        sequence: i64,
    ) -> HashMap<String, String> {
        let built = lock(&self.built_rows);
        if built.valid && built.workspace == generation && built.sequence == sequence {
            built
                .rows
                .values()
                .flat_map(|row| row.ticket_references.iter().cloned())
                .collect()
        } else {
            HashMap::new()
        }
    }

    /// The counts, the rows outside the trash, and the trashed rows. Only the Chats
    /// written since the last call, or whose live state moved, are read again; the
    /// others keep the row built before. A list row may lag a change outside its Chat,
    /// such as a linked ticket's status, until its Chat next changes.
    #[cfg(test)]
    pub fn overview_digest(&self) -> Outcome<(Overview, Vec<Summary>, Vec<Summary>)> {
        let workspace = self.workspace()?;
        let live = self.live_states();
        let digest = self.overview_digest_in(&workspace, &live, true)?;
        Ok((digest.overview, digest.rows, digest.trashed))
    }

    /// Reads the overview counts/rows, ticket labels, and (when requested) sub-agent link
    /// pairs under a single Workspace checkout, reusing the already-built `Summary` map
    /// so `ticket_agents::Reader` does not rebuild Chat summaries or re-query ticket links.
    pub fn overview_bundle(&self, include_sub_agent_links: bool) -> Outcome<OverviewBundle> {
        let workspace = self.workspace()?;
        let live = self.live_states();
        self.overview_bundle_in(&workspace, &live, include_sub_agent_links)
    }

    /// Checks whether the Chat change sequence or live state moved from `seen` and, when
    /// it did (or `force` is set), builds the full overview bundle under the same single
    /// Workspace checkout.
    pub fn overview_bundle_if_changed(
        self: &Arc<Self>,
        seen: Option<&OverviewDigestKey>,
        force: bool,
        include_sub_agent_links: bool,
    ) -> OverviewCheck {
        let Some(host) = self.started_host() else {
            return OverviewCheck::Unavailable;
        };
        let Ok(workspace) = self.workspace() else {
            return OverviewCheck::Unavailable;
        };
        let Ok(sequence) = workspace.chat_change_sequence() else {
            return OverviewCheck::Unavailable;
        };
        let live = host.live();
        let mut live_sorted: Vec<(String, ChatLive)> = live
            .iter()
            .map(|(id, state)| (id.clone(), state.clone()))
            .collect();
        live_sorted.sort_by(|a, b| a.0.cmp(&b.0));
        let current = (sequence, live_sorted);
        if !force && seen == Some(&current) {
            return OverviewCheck::Unchanged;
        }
        let bundle = self.overview_bundle_in(&workspace, &live, include_sub_agent_links);
        drop(workspace);
        if let Ok(bundle) = &bundle {
            self.settle_today_delegations(&bundle.rows, &bundle.trashed);
            self.follow_planning_openings();
        }
        OverviewCheck::Changed {
            digest: current,
            bundle,
        }
    }

    fn overview_bundle_in(
        &self,
        workspace: &Workspace,
        live: &HashMap<String, ChatLive>,
        include_sub_agent_links: bool,
    ) -> Outcome<OverviewBundle> {
        let _ = self.refresh_close_flags_in(workspace);
        let digest = self.overview_digest_in(workspace, live, true)?;
        let (generation, sequence) = digest.cursor;
        let ticket_agents = (|| -> Outcome<TicketAgentDigest> {
            let chats = digest.users;
            let summary_by_id: HashMap<&str, &Summary> = digest
                .rows
                .iter()
                .map(|row| (row.id.as_str(), row))
                .collect();
            let projects = self.projects_for(workspace)?;
            let ticket_references = self.ticket_references_for_cursor(&generation, sequence);
            let load_snapshot = |chat_id: &str| {
                self.active_snapshot_with_cursor(workspace, chat_id, &generation, sequence)
            };
            let summarize = |chat: &Chat, chat_live: &ChatLive| {
                if let Some(existing) = summary_by_id.get(chat.id.as_str()) {
                    return Ok((*existing).clone());
                }
                self.summary_with(
                    workspace,
                    chat,
                    &projects,
                    chat_live,
                    SummaryHints::default(),
                )
            };
            ticket_agents::Reader::new(workspace, &chats, live, &summarize)?
                .with_snapshot_loader(&load_snapshot)
                .with_ticket_references(ticket_references)
                .all()
        })()
        .ok();
        let sub_agent_links = include_sub_agent_links
            .then(|| {
                self.sub_agent_link_pairs_in(workspace, &generation, sequence)
                    .ok()
            })
            .flatten();
        Ok(OverviewBundle {
            overview: digest.overview,
            rows: digest.rows,
            trashed: digest.trashed,
            ticket_agents,
            sub_agent_links,
        })
    }

    /// Runs initial `watch_overview` startup under one Workspace checkout: refreshes
    /// Projects, builds the initial overview bundle (with sub-agent links), publishes
    /// settled agent answers, and settles Today delegations.
    pub fn watch_overview_startup(self: &Arc<Self>) -> (Outcome<bool>, Outcome<OverviewBundle>) {
        let mut workspace = match self.workspace() {
            Ok(workspace) => workspace,
            Err(error) => return (Err(error.clone()), Err(error)),
        };
        let projects_result = self.refresh_projects_in(&workspace);
        let live = self.live_states();
        let bundle = self.overview_bundle_in(&workspace, &live, true);
        self.publish_agent_answers_in(&mut workspace);
        drop(workspace);
        if let Ok(bundle) = &bundle {
            self.settle_today_delegations(&bundle.rows, &bundle.trashed);
            self.follow_planning_openings();
        }
        (projects_result, bundle)
    }

    /// Runs a workspace-wake refresh under a single Workspace checkout: publishes settled
    /// agent answers, refreshes Projects, and (when Projects did not change) reads ticket
    /// agent labels, sub-agent links, native inbox attention, and — only when
    /// `needs_overview` reports a change — the overview counts.
    pub fn watch_workspace_refresh(
        &self,
        shown_rows: Option<&[Summary]>,
        needs_overview: impl FnOnce(&Option<TicketAgentDigest>, &Option<SubAgentLinkDigest>) -> bool,
    ) -> WorkspaceRefreshStep {
        let mut workspace = match self.workspace() {
            Ok(workspace) => workspace,
            Err(error) => {
                return WorkspaceRefreshStep {
                    projects_result: Err(error),
                    labels: None,
                    sub_agent_links: None,
                    overview: None,
                    native_overview: None,
                };
            }
        };
        self.publish_agent_answers_in(&mut workspace);
        let _ = self.refresh_close_flags_in(&workspace);
        let projects_result = self.refresh_projects_in(&workspace);
        if matches!(projects_result, Ok(true)) {
            return WorkspaceRefreshStep {
                projects_result,
                labels: None,
                sub_agent_links: None,
                overview: None,
                native_overview: None,
            };
        }
        let native_overview = shown_rows.and_then(|rows| inbox_overview(&workspace, rows).ok());
        let cursor = workspace.chat_change_cursor().ok();
        let labels = match &cursor {
            Some((generation, sequence)) => self
                .with_ticket_agents_at(&workspace, generation, *sequence, |reader| reader.all())
                .ok(),
            None => self
                .with_ticket_agents(&workspace, |reader| reader.all())
                .ok(),
        };
        let sub_agent_links = match &cursor {
            Some((generation, sequence)) => self
                .sub_agent_link_pairs_in(&workspace, generation, *sequence)
                .ok(),
            None => workspace.all_sub_agent_link_pairs().ok(),
        };
        let overview = if needs_overview(&labels, &sub_agent_links) {
            let live = self.live_states();
            self.overview_only_in(&workspace, &live).ok()
        } else {
            None
        };
        WorkspaceRefreshStep {
            projects_result,
            labels,
            sub_agent_links,
            overview,
            native_overview,
        }
    }

    /// Publishes settled agent answers and optionally refreshes Projects under one
    /// Workspace checkout when a Chat wake supersedes a pending workspace wake.
    pub fn publish_and_maybe_refresh_projects(
        &self,
        refresh_projects: bool,
    ) -> Option<Outcome<bool>> {
        let mut workspace = match self.workspace() {
            Ok(workspace) => workspace,
            Err(error) => return refresh_projects.then_some(Err(error)),
        };
        self.publish_agent_answers_in(&mut workspace);
        refresh_projects.then(|| self.refresh_projects_in(&workspace))
    }

    fn overview_only_in(
        &self,
        workspace: &Workspace,
        live: &HashMap<String, ChatLive>,
    ) -> Outcome<Overview> {
        Ok(self.overview_digest_in(workspace, live, false)?.overview)
    }

    fn overview_digest_in(
        &self,
        workspace: &Workspace,
        live: &HashMap<String, ChatLive>,
        include_rows: bool,
    ) -> Outcome<OverviewDigestResult> {
        let projects = self.projects_for(workspace)?;
        // Read first: a write after it is caught by the next call.
        let (generation, sequence) = workspace.chat_change_cursor()?;
        let today = workspace.today_chat_rows()?;
        let idle = ChatLive::idle();
        let checked_snapshot = lock(&self.checked).clone();
        let (
            mut prev_rows,
            prev_sequence,
            prev_change_token,
            projects_changed,
            same_workspace,
            cached_users,
            cached_trashed,
        ) = {
            let built = lock(&self.built_rows);
            let projects_changed = !Arc::ptr_eq(&built.projects, &projects);
            if built.valid
                && built.workspace == generation
                && built.sequence == sequence
                && !projects_changed
                && built.today == today
                && built.rows.iter().all(|(id, row)| {
                    row.live == *live.get(id).unwrap_or(&idle)
                        && row.checked.as_deref() == checked_snapshot.get(id).map(String::as_str)
                })
                && live.iter().all(|(id, state)| {
                    built.rows.contains_key(id)
                        || *state == idle
                        || (today.get(id).is_some_and(|(_, spoke)| !*spoke)
                            && state.activity != Activity::WaitingForYou)
                })
            {
                let visible = Arc::clone(&built.visible_summaries);
                let visible_users = Arc::clone(&built.visible_users);
                let trashed = if include_rows {
                    built
                        .trashed_ids
                        .iter()
                        .filter_map(|id| built.rows.get(id).map(|row| row.summary.clone()))
                        .collect()
                } else {
                    Vec::new()
                };
                let cached_sequence = built.sequence;
                drop(built);
                let overview = inbox_overview(workspace, &visible)?;
                {
                    let mut built = lock(&self.built_rows);
                    if built.valid
                        && built.workspace == generation
                        && built.sequence == cached_sequence
                    {
                        built.overview = overview.clone();
                    }
                }
                let rows = if include_rows {
                    (*visible).clone()
                } else {
                    Vec::new()
                };
                let result = OverviewDigestResult {
                    overview,
                    rows,
                    trashed,
                    users: visible_users,
                    cursor: (generation, cached_sequence),
                };
                self.evict_expired_active_snapshots(&result.cursor.0, result.cursor.1);
                return Ok(result);
            }
            let same_workspace = built.valid && built.workspace == generation;
            let prev_rows = if same_workspace {
                built.rows.clone()
            } else {
                HashMap::new()
            };
            let cached_users = same_workspace.then(|| Arc::clone(&built.users));
            let cached_trashed = same_workspace.then(|| Arc::clone(&built.trashed));
            (
                prev_rows,
                built.sequence,
                built.change_token,
                projects_changed,
                same_workspace,
                cached_users,
                cached_trashed,
            )
        };
        // With no row kept for this workspace, or when the sequence did not advance,
        // skip `chats_changed_since`.
        let changed: HashSet<String> = if !same_workspace || sequence == prev_sequence {
            HashSet::new()
        } else {
            workspace
                .chats_changed_since(prev_sequence)?
                .into_iter()
                .map(|(chat_id, _)| chat_id)
                .collect()
        };
        let (users, trashed_chats) = if changed.is_empty()
            && let (Some(users), Some(trashed)) = (&cached_users, &cached_trashed)
        {
            (Arc::clone(users), Arc::clone(trashed))
        } else {
            let users = Arc::new(folder_users(workspace)?);
            let trashed = Arc::new(workspace.list_chats(ChatListFilter::Trashed)?);
            (users, trashed)
        };
        let visible_users = if today.is_empty()
            || users
                .iter()
                .all(|chat| visible_today_chat(chat, &today, live))
        {
            Arc::clone(&users)
        } else {
            Arc::new(
                users
                    .iter()
                    .filter(|chat| visible_today_chat(chat, &today, live))
                    .cloned()
                    .collect(),
            )
        };
        let mut stale_chats = Vec::new();
        for chat in visible_users.iter().chain(trashed_chats.iter()) {
            let chat_live = live.get(&chat.id).unwrap_or(&idle);
            let checked = checked_snapshot.get(&chat.id).map(String::as_str);
            let fresh = prev_rows.get(&chat.id).is_some_and(|row| {
                !changed.contains(&chat.id)
                    && row.live == *chat_live
                    && row.checked.as_deref() == checked
            });
            if !fresh {
                stale_chats.push(chat.clone());
            }
        }
        if same_workspace && changed.is_empty() && stale_chats.is_empty() && !projects_changed {
            let fast_hit = {
                let mut built = lock(&self.built_rows);
                if built.valid
                    && built.workspace == generation
                    && built.today == today
                    && built.visible_users.len() == visible_users.len()
                    && built
                        .visible_users
                        .iter()
                        .zip(visible_users.iter())
                        .all(|(a, b)| a.id == b.id)
                {
                    if sequence > built.sequence {
                        built.sequence = sequence;
                    }
                    let visible = Arc::clone(&built.visible_summaries);
                    let visible_users = Arc::clone(&built.visible_users);
                    let trashed = if include_rows {
                        built
                            .trashed_ids
                            .iter()
                            .filter_map(|id| built.rows.get(id).map(|row| row.summary.clone()))
                            .collect()
                    } else {
                        Vec::new()
                    };
                    Some((visible, visible_users, trashed, built.sequence))
                } else {
                    None
                }
            };
            if let Some((visible, visible_users, trashed, cached_sequence)) = fast_hit {
                let overview = inbox_overview(workspace, &visible)?;
                {
                    let mut built = lock(&self.built_rows);
                    if built.valid
                        && built.workspace == generation
                        && built.sequence == cached_sequence
                    {
                        built.overview = overview.clone();
                    }
                }
                let rows = if include_rows {
                    (*visible).clone()
                } else {
                    Vec::new()
                };
                let result = OverviewDigestResult {
                    overview,
                    rows,
                    trashed,
                    users: visible_users,
                    cursor: (generation, cached_sequence),
                };
                self.evict_expired_active_snapshots(&result.cursor.0, result.cursor.1);
                return Ok(result);
            }
        }
        let mut stale_tickets: HashMap<String, Vec<ChatListTicket>> = if stale_chats.is_empty() {
            HashMap::new()
        } else {
            workspace
                .chat_list_tickets(&stale_chats)?
                .into_iter()
                .zip(stale_chats.iter())
                .map(|(tickets, chat)| (chat.id.clone(), tickets))
                .collect()
        };
        let mut stale_folders: HashMap<String, bool> = if stale_chats.is_empty() {
            HashMap::new()
        } else {
            resolve_folder_availability(workspace, &stale_chats)?
                .into_iter()
                .zip(stale_chats.iter())
                .map(|(available, chat)| (chat.id.clone(), available))
                .collect()
        };
        let mut stale_histories: HashMap<String, Arc<RowHistory>> =
            HashMap::with_capacity(stale_chats.len());
        for chat in &stale_chats {
            let history = self.row_history_with_cursor(workspace, chat, &generation, sequence)?;
            stale_histories.insert(chat.id.clone(), history);
        }
        let turn_pairs: Vec<(&str, &str)> = stale_chats
            .iter()
            .filter_map(|chat| {
                stale_histories
                    .get(&chat.id)
                    .and_then(|history| history.latest_turn.as_deref())
                    .map(|turn| (chat.id.as_str(), turn))
            })
            .collect();
        let tracked_turns = if turn_pairs.is_empty() {
            HashSet::new()
        } else {
            workspace.main_turn_has_ticket_work_batch(&turn_pairs)?
        };
        let mut kept: HashMap<String, Arc<BuiltRow>> =
            HashMap::with_capacity(visible_users.len() + trashed_chats.len());
        let mut reused_any = false;
        let mut build_row = |chat: &Chat| -> Outcome<Arc<BuiltRow>> {
            let chat_live = live.get(&chat.id).unwrap_or(&idle);
            let checked = checked_snapshot.get(&chat.id).map(String::as_str);
            let expected_todo_id = today.get(&chat.id).map(|(row, _)| row.as_str());
            let built_row = match prev_rows.remove(&chat.id) {
                Some(mut row_arc)
                    if !changed.contains(&chat.id)
                        && row_arc.live == *chat_live
                        && row_arc.checked.as_deref() == checked =>
                {
                    reused_any = true;
                    if projects_changed {
                        let new_project = chat_project(chat, &projects);
                        if row_arc.summary.project != new_project {
                            Arc::make_mut(&mut row_arc).summary.project = new_project;
                        }
                    }
                    if row_arc.summary.today_todo_id.as_deref() != expected_todo_id {
                        Arc::make_mut(&mut row_arc).summary.today_todo_id =
                            expected_todo_id.map(str::to_owned);
                    }
                    row_arc
                }
                _ => {
                    let tickets = stale_tickets.remove(&chat.id);
                    let ticket_references = tickets
                        .as_ref()
                        .map(|list| {
                            list.iter()
                                .map(|ticket| (ticket.id.clone(), ticket.reference.clone()))
                                .collect()
                        })
                        .unwrap_or_default();
                    let folder_available = stale_folders.remove(&chat.id);
                    let history = stale_histories.remove(&chat.id);
                    let tracked_main_turn = history.as_ref().map(|history| {
                        history.latest_turn.is_some() && tracked_turns.contains(&chat.id)
                    });
                    let checked_owned = checked.map(str::to_owned);
                    let mut summary = self.summary_with(
                        workspace,
                        chat,
                        &projects,
                        chat_live,
                        SummaryHints {
                            tickets,
                            cursor: Some((&generation, sequence)),
                            folder_available,
                            history,
                            tracked_main_turn,
                            checked: Some(checked_owned.clone()),
                        },
                    )?;
                    summary.today_todo_id = expected_todo_id.map(str::to_owned);
                    Arc::new(BuiltRow {
                        live: chat_live.clone(),
                        checked: checked_owned,
                        summary,
                        ticket_references,
                    })
                }
            };
            kept.insert(chat.id.clone(), Arc::clone(&built_row));
            Ok(built_row)
        };
        let mut active_ids = Vec::new();
        let mut archived_ids = Vec::new();
        let mut visible_summaries = Vec::with_capacity(visible_users.len());
        for chat in visible_users.iter() {
            if chat.archived {
                archived_ids.push(chat.id.clone());
            } else {
                active_ids.push(chat.id.clone());
            }
            let built_row = build_row(chat)?;
            visible_summaries.push(built_row.summary.clone());
        }
        let trashed_ids: Vec<String> = trashed_chats.iter().map(|chat| chat.id.clone()).collect();
        let mut trashed = if include_rows {
            Vec::with_capacity(trashed_chats.len())
        } else {
            Vec::new()
        };
        for chat in trashed_chats.iter() {
            let built_row = build_row(chat)?;
            if include_rows {
                trashed.push(built_row.summary.clone());
            }
        }
        let overview = inbox_overview(workspace, &visible_summaries)?;
        let change_token = if same_workspace && reused_any {
            prev_change_token
        } else {
            workspace.change_token()?
        };
        let visible_summaries = Arc::new(visible_summaries);
        self.prune_active_snapshots(&generation, sequence, &active_ids);
        {
            let mut built = lock(&self.built_rows);
            if built.workspace != generation || sequence >= built.sequence {
                *built = BuiltRows {
                    valid: true,
                    workspace: generation.clone(),
                    sequence,
                    change_token,
                    projects,
                    today,
                    users: Arc::clone(&users),
                    visible_users: Arc::clone(&visible_users),
                    visible_summaries: Arc::clone(&visible_summaries),
                    trashed: Arc::clone(&trashed_chats),
                    rows: kept,
                    active_ids,
                    archived_ids,
                    trashed_ids,
                    overview: overview.clone(),
                };
            }
        }
        let rows = if include_rows {
            Arc::try_unwrap(visible_summaries).unwrap_or_else(|arc| (*arc).clone())
        } else {
            Vec::new()
        };
        Ok(OverviewDigestResult {
            overview,
            rows,
            trashed,
            users: visible_users,
            cursor: (generation, sequence),
        })
    }

    pub(crate) fn inbox_overview(&self, rows: &[Summary]) -> Outcome<Overview> {
        let workspace = self.workspace()?;
        inbox_overview(&workspace, rows)
    }

    /// The agents at work on one ticket (the ticket's label), in the order it reads them.
    pub fn ticket_agents(&self, ticket_id: &str) -> Outcome<Vec<TicketAgentView>> {
        self.host()?;
        let workspace = self.workspace()?;
        let Some(reference) = workspace.ticket_reference_of(ticket_id)? else {
            return Ok(Vec::new());
        };
        self.with_ticket_agents(&workspace, |reader| reader.agents(ticket_id, &reference))
    }

    pub fn dismiss_ticket_work(&self, id: &str) -> Outcome<()> {
        self.workspace()?.dismiss_ticket_work(id)?;
        crate::wake::CHANGED.notify();
        Ok(())
    }

    /// Every ticket with agents at work and who they are: moves with the set and with any
    /// field the label shows, so the interface is told when a label appears, changes or
    /// goes.
    #[cfg(test)]
    pub fn ticket_agents_digest(&self) -> Outcome<Vec<(String, Vec<TicketAgentView>)>> {
        let workspace = self.workspace()?;
        self.with_ticket_agents(&workspace, |reader| reader.all())
    }

    fn with_ticket_agents<T>(
        &self,
        workspace: &Workspace,
        read: impl FnOnce(&mut ticket_agents::Reader<'_>) -> Outcome<T>,
    ) -> Outcome<T> {
        let (generation, sequence) = workspace.chat_change_cursor()?;
        self.with_ticket_agents_at(workspace, &generation, sequence, read)
    }

    fn with_ticket_agents_at<T>(
        &self,
        workspace: &Workspace,
        generation: &str,
        sequence: i64,
        read: impl FnOnce(&mut ticket_agents::Reader<'_>) -> Outcome<T>,
    ) -> Outcome<T> {
        let live = self.live_states();
        let today = workspace.today_chat_rows()?;
        let projects = self.projects_for(workspace)?;
        let (cached_users, ticket_references) = {
            let built = lock(&self.built_rows);
            if built.valid && built.workspace == generation && built.sequence == sequence {
                let refs = built
                    .rows
                    .values()
                    .flat_map(|row| row.ticket_references.iter().cloned())
                    .collect();
                (Some(Arc::clone(&built.users)), refs)
            } else {
                (None, HashMap::new())
            }
        };
        let chats = match cached_users {
            Some(users)
                if today.is_empty()
                    || users
                        .iter()
                        .all(|chat| visible_today_chat(chat, &today, &live)) =>
            {
                users
            }
            Some(users) => Arc::new(
                users
                    .iter()
                    .filter(|chat| visible_today_chat(chat, &today, &live))
                    .cloned()
                    .collect(),
            ),
            None => {
                let mut chats = folder_users(workspace)?;
                chats.retain(|chat| visible_today_chat(chat, &today, &live));
                Arc::new(chats)
            }
        };
        let checked_snapshot = lock(&self.checked).clone();
        let load_snapshot = |chat_id: &str| {
            self.active_snapshot_with_cursor(workspace, chat_id, generation, sequence)
        };
        let summarize = |chat: &Chat, chat_live: &ChatLive| {
            let checked = checked_snapshot.get(&chat.id).map(String::as_str);
            let expected_todo_id = today.get(&chat.id).map(|(row, _)| row.as_str());
            let cached = {
                let built = lock(&self.built_rows);
                if built.valid
                    && built.workspace == generation
                    && built.sequence == sequence
                    && Arc::ptr_eq(&built.projects, &projects)
                {
                    built.rows.get(&chat.id).and_then(|row| {
                        (row.live == *chat_live && row.checked.as_deref() == checked)
                            .then(|| row.summary.clone())
                    })
                } else {
                    None
                }
            };
            if let Some(mut summary) = cached {
                if summary.today_todo_id.as_deref() != expected_todo_id {
                    summary.today_todo_id = expected_todo_id.map(str::to_owned);
                }
                return Ok(summary);
            }
            let tickets = workspace
                .chat_list_tickets(std::slice::from_ref(chat))?
                .into_iter()
                .next();
            let mut summary = self.summary_with(
                workspace,
                chat,
                &projects,
                chat_live,
                SummaryHints {
                    tickets,
                    cursor: Some((generation, sequence)),
                    folder_available: None,
                    checked: Some(checked.map(str::to_owned)),
                    ..SummaryHints::default()
                },
            )?;
            summary.today_todo_id = expected_todo_id.map(str::to_owned);
            Ok(summary)
        };
        let mut reader = ticket_agents::Reader::new(workspace, &chats, &live, &summarize)?
            .with_snapshot_loader(&load_snapshot)
            .with_ticket_references(ticket_references);
        read(&mut reader)
    }

    fn built_rows_fresh_for_list(
        built: &BuiltRows,
        generation: &str,
        sequence: i64,
        change_token: i64,
        projects: &Arc<Vec<Project>>,
        live: &HashMap<String, ChatLive>,
        checked_snapshot: &HashMap<String, String>,
    ) -> bool {
        let idle = ChatLive::idle();
        built.valid
            && built.workspace == generation
            && built.sequence == sequence
            && built.change_token == change_token
            && Arc::ptr_eq(&built.projects, projects)
            && built.rows.iter().all(|(id, row)| {
                row.live == *live.get(id).unwrap_or(&idle)
                    && row.checked.as_deref() == checked_snapshot.get(id).map(String::as_str)
            })
            && live.iter().all(|(id, state)| {
                built.rows.contains_key(id)
                    || *state == idle
                    || (built.today.get(id).is_some_and(|(_, spoke)| !*spoke)
                        && state.activity != Activity::WaitingForYou)
            })
    }

    /// Fresh Active and Archived Chat lists from a single summary pass per distinct Chat.
    pub fn list_attention(&self) -> Outcome<AttentionChats> {
        self.host()?;
        let workspace = self.workspace()?;
        let live = self.live_states();
        let projects = self.projects_for(&workspace)?;
        let cached = {
            let (generation, sequence) = workspace.chat_change_cursor()?;
            let change_token = workspace.change_token()?;
            let checked_snapshot = lock(&self.checked).clone();
            let built = lock(&self.built_rows);
            if Self::built_rows_fresh_for_list(
                &built,
                &generation,
                sequence,
                change_token,
                &projects,
                &live,
                &checked_snapshot,
            ) {
                let active: Vec<Summary> = built
                    .active_ids
                    .iter()
                    .filter_map(|id| built.rows.get(id).map(|row| row.summary.clone()))
                    .collect();
                let archived: Vec<Summary> = built
                    .archived_ids
                    .iter()
                    .filter_map(|id| built.rows.get(id).map(|row| row.summary.clone()))
                    .collect();
                Some((active, archived))
            } else {
                None
            }
        };
        if let Some((mut active, mut archived)) = cached {
            for summary in active.iter_mut().chain(archived.iter_mut()) {
                today::hide_unavailable_today_answer(&workspace, summary)?;
            }
            return Ok(AttentionChats { active, archived });
        }
        let today = workspace.today_chat_rows()?;
        let mut chats = workspace.list_chats(ChatListFilter::Active)?;
        chats.retain(|chat| visible_today_chat(chat, &today, &live));
        let active_count = chats.len();
        chats.extend(
            workspace
                .list_chats(ChatListFilter::Archived)?
                .into_iter()
                .filter(|chat| visible_today_chat(chat, &today, &live)),
        );
        if chats.is_empty() {
            return Ok(AttentionChats {
                active: Vec::new(),
                archived: Vec::new(),
            });
        }
        let mut active = self.summaries_for(&workspace, &chats, &projects, &live, &today)?;
        let archived = active.split_off(active_count);

        Ok(AttentionChats { active, archived })
    }

    pub fn list(&self, scope: ChatListFilter) -> Outcome<Vec<Summary>> {
        self.host()?;
        let workspace = self.workspace()?;
        let live = self.live_states();
        let projects = self.projects_for(&workspace)?;
        let (generation, sequence) = workspace.chat_change_cursor()?;
        let change_token = workspace.change_token()?;
        let checked_snapshot = lock(&self.checked).clone();
        let cached = {
            let built = lock(&self.built_rows);
            if Self::built_rows_fresh_for_list(
                &built,
                &generation,
                sequence,
                change_token,
                &projects,
                &live,
                &checked_snapshot,
            ) {
                let ids = match scope {
                    ChatListFilter::Active => &built.active_ids,
                    ChatListFilter::Archived => &built.archived_ids,
                    ChatListFilter::Trashed => &built.trashed_ids,
                };
                Some(
                    ids.iter()
                        .filter_map(|id| built.rows.get(id).map(|row| row.summary.clone()))
                        .collect::<Vec<_>>(),
                )
            } else {
                None
            }
        };
        if let Some(mut rows) = cached {
            for summary in &mut rows {
                today::hide_unavailable_today_answer(&workspace, summary)?;
            }
            return Ok(rows);
        }
        let mut chats = workspace.list_chats(scope)?;
        if chats.is_empty() {
            return Ok(Vec::new());
        }
        let today = workspace.today_chat_rows()?;
        if scope != ChatListFilter::Trashed {
            chats.retain(|chat| visible_today_chat(chat, &today, &live));
            if chats.is_empty() {
                return Ok(Vec::new());
            }
        }
        self.summaries_for(&workspace, &chats, &projects, &live, &today)
    }

    pub fn overview(&self) -> Outcome<Overview> {
        let workspace = self.workspace()?;
        let live = self.live_states();
        self.overview_only_in(&workspace, &live)
    }

    pub async fn read_usage(
        self: &Arc<Self>,
        harness_id: &str,
        account_id: Option<uuid::Uuid>,
        force: bool,
    ) -> Outcome<ticketd_chat_host::HarnessUsage> {
        let (_, host, target) = self
            .resolve_harness_target_async(harness_id, account_id, || {
                "Could not read agent usage.".to_owned()
            })
            .await?;
        if host.monitor().adapter(target.harness_id).is_none() {
            return Err(failed("Could not read agent usage."));
        }
        Ok(host.monitor().read_usage(target, force).await)
    }

    pub fn cached_usages(&self) -> Vec<ticketd_chat_host::HarnessUsageUpdate> {
        self.started_host()
            .map(|host| host.monitor().cached_usages())
            .unwrap_or_default()
    }

    pub(crate) fn started_usage_host(&self) -> Option<ChatHost> {
        self.started_host()
    }

    pub(crate) fn is_focused(&self) -> bool {
        self.focused.load(Ordering::SeqCst)
    }

    pub(crate) fn usage_wake(&self) -> watch::Receiver<u64> {
        self.usage_wake.subscribe()
    }

    pub fn notify_usage_activity(&self) {
        self.wake_usage();
    }

    fn wake_usage(&self) {
        self.usage_wake.send_modify(|n| *n = n.wrapping_add(1));
    }

    pub(super) fn wake_advice(&self) {
        self.advice_wake.notify_one();
    }

    fn catalog(&self) -> Vec<Harness> {
        let mut descriptors: Vec<_> = REGISTRATIONS.iter().map(|entry| entry.descriptor).collect();
        for descriptor in self.adapters.iter().map(|adapter| adapter.harness()) {
            if !descriptors.iter().any(|entry| entry.key == descriptor.key) {
                descriptors.push(descriptor);
            }
        }
        descriptors
    }

    pub fn harness_catalog(&self) -> Vec<HarnessInfo> {
        self.catalog().into_iter().map(HarnessInfo::from).collect()
    }

    /// What the installed harness offers before a session: its models with their
    /// efforts and its permission modes, as it reported them. Cached and coalesced
    /// per target in `HarnessMonitor`; nothing is sent to a model.
    pub async fn chat_options(
        self: &Arc<Self>,
        harness_id: &str,
        account: Option<uuid::Uuid>,
    ) -> Outcome<HarnessOptionsView> {
        self.chat_options_with(harness_id, account, false).await
    }

    pub async fn chat_options_with(
        self: &Arc<Self>,
        harness_id: &str,
        account: Option<uuid::Uuid>,
        force: bool,
    ) -> Outcome<HarnessOptionsView> {
        let (descriptor, host, target) = self
            .resolve_harness_target_async(harness_id, account, || self.unavailable(harness_id))
            .await?;
        if host.monitor().adapter(target.harness_id).is_none() {
            return Err(failed(self.unavailable(harness_id)));
        }
        let reported = host.monitor().options(target, force).await;
        Ok(chat_reports::options_view(
            descriptor.key.as_str(),
            descriptor.name,
            reported,
        ))
    }

    #[cfg(test)]
    pub async fn options(self: &Arc<Self>, harness_id: &str) -> Outcome<HarnessOptionsView> {
        self.chat_options_with(harness_id, None, false).await
    }

    pub async fn skills_with(
        self: &Arc<Self>,
        harness_id: &str,
        folder: Option<&str>,
        account_id: Option<uuid::Uuid>,
        force: bool,
    ) -> Outcome<Vec<ticketd_chat_host::HarnessSkill>> {
        let (_, host, target) = self
            .resolve_harness_target_async(harness_id, account_id, || self.unavailable(harness_id))
            .await?;
        if host.monitor().adapter(target.harness_id).is_none() {
            return Err(failed(self.unavailable(harness_id)));
        }
        let chats = Arc::clone(self);
        let folder = folder.map(str::to_owned);
        let folder = blocking(move || -> Outcome<PathBuf> {
            if let Some(folder) = folder {
                Ok(PathBuf::from(folder_argument(&folder)?))
            } else {
                let workspace = chats.workspace()?;
                let folder = managed_chat_folders(&workspace)?;
                std::fs::create_dir_all(&folder).map_err(|error| {
                    failed(format!("could not prepare the scratch folder: {error}"))
                })?;
                Ok(folder)
            }
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        host.monitor()
            .skills(target, &folder, force)
            .await
            .map_err(failed)
    }

    /// The Project whose checkout holds `path`, for New Chat's folder button.
    pub fn folder_project(&self, path: &str) -> Outcome<Option<ProjectRef>> {
        Ok(self
            .workspace()?
            .project_for_folder(Path::new(path))?
            .map(|project| ProjectRef {
                id: project.id,
                title: project.name,
            }))
    }

    pub fn worktree_branch_choices(&self, path: &str) -> Outcome<Option<WorktreeBranchChoices>> {
        Ok(self.workspace()?.worktree_branch_choices(Path::new(path))?)
    }

    pub fn worktree_folders(&self) -> Outcome<Vec<ManagedWorktree>> {
        Ok(self
            .workspace()?
            .managed_worktrees()?
            .into_iter()
            .filter(|checkout| checkout.availability == WorktreeAvailability::Available)
            .collect())
    }

    /// How many Chats outside the trash already use the folder.
    pub fn folder_use(&self, path: &str) -> Outcome<usize> {
        let workspace = self.workspace()?;
        Ok(workspace.count_chats_using_folder(path)?)
    }

    /// Creates a Chat and sends its first message. Repeating `command_id` finds the Chat
    /// and the message an earlier try saved instead of making them again.
    pub async fn create(self: &Arc<Self>, input: NewChatInput) -> Outcome<Created> {
        self.create_following(input, None, None).await
    }

    // Single-checkout helper consolidating all post-create bindings (ticket start,
    // follow links, Today todo link, and first-message preparation).
    fn apply_post_create_bindings(
        workspace: &mut Workspace,
        chat_id: &str,
        bindings: PostCreateBindings<'_>,
    ) -> Outcome<()> {
        let PostCreateBindings {
            first,
            home,
            notes,
            board,
            follows,
            today,
            new_design,
            template_draft,
        } = bindings;
        // Limited before the first send, which opens the session.
        if let Some(draft) = template_draft {
            workspace.open_template_builder_chat(draft, chat_id)?;
        }
        // Bound before the first send, so the first Turn carries the Agent's defaults.
        if let Some(home) = home {
            workspace.set_agent_home(&home.agent_id, chat_id, home.replaces.as_deref())?;
            if !home.excluded.is_empty() {
                workspace.prepare_chat_input(first, chat_id, None, &home.excluded)?;
            }
        }
        // Recorded before the first send, which it makes the request of the Design.
        if new_design {
            workspace.start_new_design(chat_id)?;
        }
        if !notes.is_empty() {
            workspace.prepare_chat_input_notes(first, chat_id, notes)?;
        }
        if let Some(board) = board {
            workspace.set_chat_board(chat_id, board)?;
        }
        if let Some(today) = today {
            workspace.bind_today_chat_start(today.input.request_id, chat_id)?;
            today.check(workspace, chat_id)?;
            if follows.is_none()
                && let Some(agent) = today.input.agent_id()
            {
                workspace.prepare_chat_input(first, chat_id, Some(agent), &[])?;
            }
        }
        match follows {
            Some(participation::Follows::Chat {
                chat_id: earlier_chat_id,
                agent_id,
                excluded,
                ..
            }) => workspace.begin_chat_follow_up(
                first,
                chat_id,
                &earlier_chat_id,
                Some(&agent_id),
                &excluded,
            )?,
            Some(participation::Follows::Ticket {
                ticket_id,
                agent_id,
                visit,
                ..
            }) => workspace.begin_ticket_start_with_visit(
                first,
                chat_id,
                &ticket_id,
                &agent_id,
                visit.as_deref(),
            )?,
            Some(participation::Follows::Design {
                changes, continues, ..
            }) => {
                let agent_id = changes.agent_id.as_deref();
                match continues {
                    Some(earlier) => {
                        workspace.begin_chat_follow_up(first, chat_id, &earlier, agent_id, &[])?;
                    }
                    None => workspace.prepare_chat_input(first, chat_id, agent_id, &[])?,
                }
                workspace.prepare_design_changes(first, chat_id, &changes)?;
            }
            None => {}
        }
        Ok(())
    }

    /// [`Chats::create`] for a Chat that may continue another with an Agent.
    async fn create_following(
        self: &Arc<Self>,
        input: NewChatInput,
        follows: Option<participation::Follows>,
        today: Option<today::TodayDispatch>,
    ) -> Outcome<Created> {
        struct CreatePrepared {
            host: ChatHost,
            request_id: uuid::Uuid,
            create: String,
            first: String,
            harness_id: String,
            codex_account_id: Option<uuid::Uuid>,
            picks: StartSettings,
            worktree_id: Option<uuid::Uuid>,
            new_worktree: Option<(PathBuf, NewManagedWorktree)>,
            new_chat: NewChat,
            attachments: Vec<ChatAttachmentContent>,
            codex_account: Option<ticketd_core::CodexAccount>,
            legacy_saved: Option<Created>,
            worktree_replay: Option<Chat>,
            message: String,
            home: Option<AgentHomeStart>,
            notes: Vec<String>,
            board: Option<String>,
            new_design: bool,
            template_draft: Option<String>,
        }
        enum CreatePrecheck {
            Done(Created),
            Ready(Box<CreatePrepared>),
        }

        // Nobody named this Chat, and a Design's request is a poor name for it.
        let named_after = match &follows {
            Some(participation::Follows::Design {
                continues: None,
                title,
                ..
            }) => Some(title.clone()),
            _ => None,
        };
        let generation = lock(&self.restore_state).generation;
        let chats = Arc::clone(self);
        let prechecked = blocking(move || -> Outcome<CreatePrecheck> {
            let host = chats.host()?;
            let request_id = uuid::Uuid::parse_str(&input.command_id)
                .map_err(|_| failed("the request id must be a UUID"))?;
            let command_id = request_id.to_string();
            let create = format!("{command_id}:chat");
            let first = format!("{command_id}:first");
            let picks = StartSettings {
                model: input.model,
                effort: input.effort,
                permission: input.permission,
                ..StartSettings::default()
            };
            if input.codex_account_id.is_some()
                && !chats
                    .catalog()
                    .into_iter()
                    .any(|d| d.key.as_str() == input.harness_id && d.supports_profiles)
            {
                return Err(failed("Named accounts are not supported by this Harness."));
            }
            let new_worktree = match (&input.folder, input.new_worktree) {
                (Some(source), Some(options)) => Some((PathBuf::from(source), options)),
                (None, Some(_)) => {
                    return Err(failed(
                        "Choose a registered Git Project folder to create a worktree.",
                    ));
                }
                (_, None) => None,
            };
            let reuse = input.worktree_id;
            if reuse.is_some() && (new_worktree.is_some() || input.folder.is_none()) {
                return Err(failed(
                    "Choose either an existing worktree or a folder to create a new one.",
                ));
            }
            let worktree_id = new_worktree.as_ref().map(|_| request_id).or(reuse);
            let live_codex_account = |id| {
                cached_local_codex_accounts(&chats.codex_accounts)
                    .and_then(|accounts| accounts.binding(id).ok().flatten())
                    .ok_or_else(|| {
                        failed("This Codex account is unavailable. Check Accounts in Settings.")
                    })
            };
            let workspace = chats.workspace()?;
            let saved_account = workspace.chat_creation_account(&create)?;
            let has_receipt = saved_account.is_some();
            // A retry already has its Chat, which may itself be the Home by now.
            if let Some(home) = input.home.as_ref().filter(|_| !has_receipt) {
                workspace.check_agent_home_start(&home.agent_id, home.replaces.as_deref())?;
            }
            let codex_account = match (saved_account, input.codex_account_id) {
                (Some(account), requested)
                    if account.as_ref().map(|account| account.id) == requested =>
                {
                    account
                }
                (Some(_), _) => return Err(ticketd_core::Error::RequestConflict(create).into()),
                (None, Some(id)) => Some(live_codex_account(id)?),
                (None, None) => None,
            };
            let requested = ChatStartPicks {
                codex_account: codex_account.as_ref(),
                model: picks.model.as_deref(),
                effort: picks.effort.as_deref(),
                permission: picks.permission.as_deref(),
            };
            // Beside the Workspace, one folder per Chat, named by the request.
            let worktree_path = if has_receipt && let Some((source, options)) = &new_worktree {
                let ticket_id = input
                    .links
                    .iter()
                    .find(|link| link.kind == LinkKind::Ticket)
                    .map(|link| link.id.as_str());
                let path = workspace
                    .replay_managed_worktree_path(request_id, source, ticket_id, options)?
                    .ok_or_else(|| ticketd_core::Error::RequestConflict(create.clone()))?;
                Some(path.to_string_lossy().into_owned())
            } else {
                None
            };
            let execution_folder = match (&input.folder, worktree_path) {
                (_, Some(path)) => path,
                (Some(path), None) => path.clone(),
                (None, None) => managed_chat_folders(&workspace)?
                    .join(&command_id)
                    .to_string_lossy()
                    .into_owned(),
            };
            let attachment_title = input.attachments.first().map(|file| file.name.clone());
            let new_limit = (!has_receipt && !input.attachments.is_empty())
                .then(|| workspace.attachment_upload_limit())
                .transpose()?;
            let attachments = Self::decode_message_attachments(
                &input.message,
                input.attachments,
                new_limit.unwrap_or(MAX_BACKUP_FILE_BYTES),
            )?;
            let first_line = named_after
                .or_else(|| chat_view::first_line_of(&input.message))
                .or(attachment_title);
            let previous_title = first_line
                .as_ref()
                .map(|line| line.chars().take(80).collect());
            let mut new_chat = NewChat {
                title: first_line
                    .as_deref()
                    .map(|line| chat_view::cut_at_word(line, chat_view::TITLE_LIMIT)),
                harness: input.harness_id.clone(),
                execution_folder,
                folder_managed: input.folder.is_none(),
                links: input.links.into_iter().map(ChatLink::from).collect(),
            };
            let receipt = if has_receipt {
                let replay = |chat: &NewChat| {
                    workspace.replay_chat_creation(
                        &create,
                        chat,
                        requested,
                        &input.message,
                        &attachments,
                    )
                };
                match replay(&new_chat) {
                    Err(ticketd_core::Error::RequestConflict(_))
                        if new_chat.title != previous_title =>
                    {
                        // Earlier receipts include the title cut at the character limit.
                        new_chat.title = previous_title;
                        replay(&new_chat)?
                    }
                    result => result?,
                }
            } else {
                None
            };
            let mut legacy_saved = None;
            let mut worktree_replay = None;
            if let Some(receipt) = receipt {
                let (chat, exact) = match receipt {
                    ChatCreationReplay::Exact(chat) => (chat, true),
                    ChatCreationReplay::Legacy(chat) => (chat, false),
                };
                if workspace.chat_worktree_id(&chat.id)? != worktree_id {
                    return Err(ticketd_core::Error::RequestConflict(create).into());
                }
                if workspace
                    .replay_chat_input_replacing(
                        &first,
                        &chat.id,
                        &input.message,
                        &attachments,
                        &[],
                    )?
                    .is_some()
                {
                    let created = Created {
                        chat_id: chat.id.clone(),
                        send_error: None,
                    };
                    if exact || picks.is_empty() {
                        chats.check_new_chat_generation(generation)?;
                        return Ok(CreatePrecheck::Done(created));
                    }
                    legacy_saved = Some(created);
                }
                if worktree_id.is_some() {
                    worktree_replay = Some(chat);
                }
            }
            if legacy_saved.is_none() && new_limit.is_none() && !attachments.is_empty() {
                let limit = workspace.attachment_upload_limit()?;
                if attachments
                    .iter()
                    .any(|file| file.bytes().len() as u64 > limit)
                {
                    return Err(ticketd_core::Error::UploadLimit { limit }.into());
                }
            }
            if input.template_draft.is_some()
                && (!new_chat.folder_managed || input.harness_id == "antigravity")
            {
                return Err(failed(
                    "A template is built with Claude Code or Codex, in a folder ticketd keeps.",
                ));
            }
            if legacy_saved.is_none() && !new_chat.folder_managed && worktree_id.is_none() {
                folder_argument(&new_chat.execution_folder)?;
            }
            drop(workspace);
            if has_receipt
                && legacy_saved.is_none()
                && let Some(id) = input.codex_account_id
            {
                live_codex_account(id)?;
            }
            if legacy_saved.is_none() {
                let served = |adapter: &Arc<dyn HarnessAdapter>| adapter.harness().key.as_str();
                if !chats.adapters.iter().any(|a| served(a) == input.harness_id) {
                    return Err(failed(chats.unavailable(&input.harness_id)));
                }
                host.check_attachment_input(&input.harness_id, &attachments)?;
            }
            Ok(CreatePrecheck::Ready(Box::new(CreatePrepared {
                host,
                request_id,
                create,
                first,
                harness_id: input.harness_id,
                codex_account_id: input.codex_account_id,
                picks,
                worktree_id,
                new_worktree,
                new_chat,
                attachments,
                codex_account,
                legacy_saved,
                worktree_replay,
                message: input.message,
                home: input.home,
                notes: input.notes,
                board: input.board,
                new_design: input.new_design,
                template_draft: input.template_draft,
            })))
        })
        .await
        .map_err(|error| failed(error.to_string()))??;

        let CreatePrepared {
            host,
            request_id,
            create,
            first,
            harness_id,
            codex_account_id,
            picks,
            worktree_id,
            new_worktree,
            new_chat,
            attachments,
            codex_account,
            legacy_saved,
            worktree_replay,
            message,
            home,
            notes,
            board,
            new_design,
            template_draft,
        } = match prechecked {
            CreatePrecheck::Done(created) => return Ok(created),
            CreatePrecheck::Ready(prepared) => *prepared,
        };

        if !picks.is_empty() {
            // Only what the harness offered and allows.
            let offered = self.chat_options(&harness_id, codex_account_id).await?;
            if let Some(reason) = offered.refusal(
                picks.model.as_deref(),
                picks.effort.as_deref(),
                picks.permission.as_deref(),
            ) {
                return Err(failed(format!(
                    "{} can't start with that: {reason}",
                    harness_name(&harness_id)
                )));
            }
        }
        if worktree_replay.is_none()
            && worktree_id.is_none()
            && let Some(created) = legacy_saved
        {
            self.check_new_chat_generation(generation)?;
            return Ok(created);
        }
        let ticket_start = match &follows {
            Some(participation::Follows::Ticket {
                ticket_id,
                agent_id,
                expected_status,
                visit,
            }) => Some((
                ticket_id.clone(),
                agent_id.clone(),
                *expected_status,
                visit.clone(),
            )),
            _ => None,
        };
        let is_worktree_create = worktree_replay.is_none() && worktree_id.is_some();
        let chats = Arc::clone(self);
        let settings = picks.clone();
        let first_for_create = first.clone();
        let today_for_create = today.clone();
        let (chat, attachments, message, folder_error) = blocking(move || -> Outcome<_> {
            if let Some(participation::Follows::Chat {
                chat_id,
                agent_id,
                comment_guard: Some(guard),
                ..
            }) = &follows
            {
                chats.validate_comment_send(
                    chat_id,
                    CommentSendAction::Continue,
                    Some(agent_id),
                    guard,
                )?;
            }
            let bindings = PostCreateBindings {
                first: &first_for_create,
                home,
                notes: &notes,
                board: board.as_deref(),
                follows,
                today: today_for_create.as_ref(),
                new_design,
                template_draft: template_draft.as_deref(),
            };
            let chat = if let Some(chat) = worktree_replay {
                // The receipt already binds the checkout and links. Only the first input
                // still needs to be sent.
                chats.check_new_chat_generation(generation)?;
                if !bindings.is_empty() {
                    let mut workspace = chats.workspace()?;
                    Self::apply_post_create_bindings(&mut workspace, &chat.id, bindings)?;
                }
                chat
            } else if let Some(worktree_id) = worktree_id {
                let _worktrees = chats.worktree_creations.blocking_read();
                chats.check_new_chat_generation(generation)?;
                let mut workspace = chats.workspace()?;
                let mut new_chat = new_chat;
                workspace.validate_chat_links(&new_chat.links)?;
                if message.trim().is_empty() && attachments.is_empty() {
                    return Err(failed("Enter a message or attach a file before sending."));
                }
                let checkout = if let Some((source, options)) = new_worktree {
                    let ticket = new_chat
                        .links
                        .iter()
                        .find(|link| link.kind == ChatLinkKind::Ticket);
                    workspace.create_managed_worktree(
                        request_id,
                        &source,
                        ticket.map(|link| link.id.as_str()),
                        &options,
                    )?
                } else {
                    workspace.reuse_managed_worktree(
                        worktree_id,
                        Path::new(&new_chat.execution_folder),
                    )?
                };
                new_chat.execution_folder = checkout.path.to_string_lossy().into_owned();
                let chat = workspace
                    .create_chat_for_first_message_in_worktree(
                        &create,
                        new_chat,
                        ChatStartPicks {
                            codex_account: codex_account.as_ref(),
                            model: settings.model.as_deref(),
                            effort: settings.effort.as_deref(),
                            permission: settings.permission.as_deref(),
                        },
                        &message,
                        &attachments,
                        checkout.id,
                    )
                    .map_err(|error| {
                        ChatFailure::from(error)
                            .with_worktree(checkout.id, &checkout.path.to_string_lossy())
                    })?;
                Self::apply_post_create_bindings(&mut workspace, &chat.id, bindings)?;
                chat
            } else {
                let _worktrees = chats.worktree_creations.blocking_read();
                chats.check_new_chat_generation(generation)?;
                // The Chat is stored first, so a refused request leaves no scratch folder.
                let mut workspace = chats.workspace()?;
                let chat = workspace.create_chat_for_first_message(
                    &create,
                    new_chat,
                    ChatStartPicks {
                        codex_account: codex_account.as_ref(),
                        model: settings.model.as_deref(),
                        effort: settings.effort.as_deref(),
                        permission: settings.permission.as_deref(),
                    },
                    &message,
                    &attachments,
                )?;
                Self::apply_post_create_bindings(&mut workspace, &chat.id, bindings)?;
                chat
            };
            let folder_error = if chat.folder_managed {
                std::fs::create_dir_all(&chat.execution_folder)
                    .err()
                    .map(|error| {
                        format!(
                            "could not create the Chat's folder {}: {error}",
                            chat.execution_folder
                        )
                    })
            } else {
                None
            };
            Ok((chat, attachments, message, folder_error))
        })
        .await
        .map_err(|error| {
            if is_worktree_create {
                failed("Preparing the worktree stopped. Try again.")
            } else {
                failed(error.to_string())
            }
        })??;
        let created = |send_error| Created {
            chat_id: chat.id.clone(),
            send_error,
        };
        if let Some(folder_error) = folder_error {
            // The Chat stays readable and offers "pick another folder".
            return Ok(created(Some(folder_error)));
        }
        if let Some(id) = worktree_id {
            host.prepare_first_send(&chat.id, picks)
                .await
                .map_err(|error| {
                    failed(format!("The agent couldn’t start. {error}"))
                        .with_worktree(id, &chat.execution_folder)
                })?;
        } else if ticket_start.is_some() || today.is_some() {
            // A start says why the Agent couldn't start, so its app opens first.
            host.prepare_first_send(&chat.id, picks)
                .await
                .map_err(ChatFailure::from)?;
        } else if !picks.is_empty() {
            host.start_with(&chat.id, picks)
                .await
                .map_err(ChatFailure::from)?;
        }
        self.check_new_chat_generation(generation)?;
        let admission = match (today, ticket_start) {
            (Some(today), _) => Some(today.admission(chat.id.clone())),
            (_, Some((ticket, agent, expected_status, visit))) => {
                Some(participation::ticket_start_admission(
                    ticket,
                    agent,
                    chat.id.clone(),
                    expected_status,
                    visit,
                ))
            }
            _ => None,
        };
        let sent = match admission {
            Some(check) => {
                host.send_start(&chat.id, &first, &message, attachments, check)
                    .await
            }
            None => {
                host.send_with_attachments(
                    &chat.id,
                    Some(&first),
                    &message,
                    SendMode::Auto,
                    attachments,
                )
                .await
            }
        };
        if let Some(id) = worktree_id {
            sent.map_err(|error| {
                ChatFailure::from(error).with_worktree(id, &chat.execution_folder)
            })?;
            return Ok(created(None));
        }
        Ok(created(
            sent.err().map(|error| ChatFailure::from(error).message),
        ))
    }

    /// Creates a new Chat branching from an earlier turn-starting message. The native fork
    /// runs before the new Chat row is created, so a failure leaves no broken Chat behind
    /// and never modifies the source Chat.
    pub async fn branch_from_message(self: &Arc<Self>, input: BranchChatInput) -> Outcome<Created> {
        struct BranchPrepared {
            host: ChatHost,
            create: String,
            first: String,
            source: Chat,
            target: ticketd_core::ChatBranchTarget,
            on: ticketd_core::ChatBranchHome,
            effective_settings: Option<String>,
            worktree_id: Option<uuid::Uuid>,
            all_attachments: Vec<ChatAttachmentContent>,
            new_chat: NewChat,
            picks: StartSettings,
            message_id: String,
            message: String,
            notes: Vec<String>,
        }
        let generation = lock(&self.restore_state).generation;
        let chats = Arc::clone(self);
        let BranchPrepared {
            host,
            create,
            first,
            source,
            target,
            on,
            effective_settings,
            worktree_id,
            all_attachments,
            new_chat,
            picks,
            message_id,
            message,
            notes,
        } = blocking(move || -> Outcome<BranchPrepared> {
            let host = chats.host()?;
            let request_id = uuid::Uuid::parse_str(&input.command_id)
                .map_err(|_| failed("the request id must be a UUID"))?;
            let command_id = request_id.to_string();
            let create = format!("{command_id}:chat");
            let first = format!("{command_id}:first");
            let workspace = chats.workspace()?;
            let source = workspace.chat(&input.source_chat_id)?;
            if workspace.is_today_planning_chat(&source.id)? {
                return Err(failed("A planning Chat stays with its day and helper."));
            }
            let targets = workspace.chat_branch_targets(&source.id)?;
            let target = targets.get(&input.message_id).cloned().ok_or_else(|| {
                failed("This message can't be edited in a new Chat. Send a new message instead.")
            })?;
            let source_message = match workspace.chat_history_item(&source.id, &input.message_id)? {
                Some(ChatItem::Message(message)) => message,
                _ => return Err(failed("That message could not be found in the Chat.")),
            };
            let mut kept_attachments = Vec::with_capacity(input.source_attachment_ids.len());
            for att_id in &input.source_attachment_ids {
                if !source_message
                    .attachments
                    .iter()
                    .any(|file| &file.id == att_id)
                {
                    return Err(failed(
                        "One of the original attachments could not be found on that message.",
                    ));
                }
                kept_attachments.push(workspace.chat_attachment_content(&source.id, att_id)?);
            }
            let new_limit = if input.attachments.is_empty() {
                0
            } else {
                workspace.attachment_upload_limit()?
            };
            let added_attachments =
                Self::decode_message_attachments(&input.message, input.attachments, new_limit)?;
            let mut all_attachments = kept_attachments;
            all_attachments.extend(added_attachments);
            if input.message.trim().is_empty() && all_attachments.is_empty() {
                return Err(failed("Enter a message or attach a file before sending."));
            }
            let worktree_id = workspace.chat_worktree_id(&source.id)?;
            if worktree_id.is_some() && !workspace.chat_can_request_execution_folder(&source)? {
                return Err(failed(
                    "The Chat's folder is unavailable. Restore it, or pick another folder.",
                ));
            }
            if !source.folder_managed && worktree_id.is_none() {
                folder_argument(&source.execution_folder)?;
            }
            let mut merged_links = workspace.chat_links_to_carry(&source, &input.message_id)?;
            for link in input.links.into_iter().map(ChatLink::from) {
                if !merged_links.contains(&link) {
                    merged_links.push(link);
                }
            }
            workspace.validate_chat_links(&merged_links)?;
            workspace.prepare_chat_execution_folder(&source)?;
            drop(workspace);
            let attachment_title = all_attachments.first().map(|file| file.name().to_owned());
            let first_line = chat_view::first_line_of(&input.message).or(attachment_title);
            // The new Chat runs where the work it continues ran.
            let on = match &target {
                ticketd_core::ChatBranchTarget::NewSession { on }
                | ticketd_core::ChatBranchTarget::Fork { on, .. } => on.clone(),
            };
            let new_chat = NewChat {
                title: first_line
                    .as_deref()
                    .map(|line| chat_view::cut_at_word(line, chat_view::TITLE_LIMIT)),
                harness: on.harness.clone(),
                execution_folder: source.execution_folder.clone(),
                folder_managed: source.folder_managed,
                links: merged_links,
            };
            // The Chat's recorded settings, and what the composer shows, are those of the
            // Harness it is on now.
            let same_harness = on.harness == source.harness;
            let effective_settings = source.effective_settings.clone().filter(|_| same_harness);
            let recorded = recorded_start_settings(effective_settings.as_deref());
            let asking = (!same_harness)
                .then(|| ticketd_core::harnesses::descriptor(&on.harness)?.asking_permission())
                .flatten()
                .map(str::to_owned);
            let model = input.model.filter(|_| same_harness);
            let model_changed = model.is_some() && model != recorded.model;
            let picks = StartSettings {
                model: model.or(recorded.model),
                effort: input.effort.filter(|_| same_harness).or(if model_changed {
                    None
                } else {
                    recorded.effort
                }),
                permission: input
                    .permission
                    .filter(|_| same_harness)
                    .or(recorded.permission)
                    .or(asking),
                ..StartSettings::default()
            };
            chats.check_agent_app(&on.harness)?;
            host.check_attachment_input(&on.harness, &all_attachments)?;
            chats.check_new_chat_generation(generation)?;
            Ok(BranchPrepared {
                host,
                create,
                first,
                source,
                target,
                on,
                effective_settings,
                worktree_id,
                all_attachments,
                new_chat,
                picks,
                message_id: input.message_id,
                message: input.message,
                notes: input.notes,
            })
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        let forked_session = match target {
            ticketd_core::ChatBranchTarget::NewSession { .. } => None,
            ticketd_core::ChatBranchTarget::Fork { session, up_to, .. } => Some(
                host.branch_session(ticketd_chat_host::BranchSessionRequest {
                    source_chat_id: source.id.clone(),
                    harness: on.harness.clone(),
                    codex_account: on.codex_account.clone(),
                    working_directory: PathBuf::from(&source.execution_folder),
                    source_session: ticketd_chat_host::NativeSessionId::new(session),
                    up_to,
                    settings: picks.clone(),
                    recorded_settings: effective_settings.clone(),
                })
                .await
                .map_err(ChatFailure::from)?,
            ),
        };
        let chats = Arc::clone(self);
        let codex_account = on.codex_account;
        let source_chat_id = source.id.clone();
        let source_message_id = message_id.clone();
        let first_for_create = first.clone();
        let forked_id = forked_session.as_ref().map(|id| id.0.clone());
        let chat = blocking(move || -> Outcome<Chat> {
            chats.check_new_chat_generation(generation)?;
            let mut workspace = chats.workspace()?;
            let chat = workspace.create_chat_for_branch(
                &create,
                ticketd_core::NewBranchChat {
                    chat: new_chat,
                    source_chat_id: &source_chat_id,
                    source_message_id: &source_message_id,
                    forked_native_session_id: forked_id.as_deref(),
                    codex_account: codex_account.as_ref(),
                    effective_settings: effective_settings.as_deref(),
                    worktree_id,
                },
            )?;
            if !notes.is_empty() {
                // A note the edited message shared stays as it was then.
                workspace.prepare_edited_input_notes(
                    &first_for_create,
                    &chat.id,
                    &notes,
                    &source_chat_id,
                    std::slice::from_ref(&source_message_id),
                )?;
            }
            Ok(chat)
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        if !picks.is_empty() {
            host.start_with(&chat.id, picks)
                .await
                .map_err(ChatFailure::from)?;
        }
        let note = ticketd_core::ChatMessageNote {
            kind: ticketd_core::ChatMessageNoteKind::BranchedFilesChanged,
            sub_agents: Vec::new(),
            background_tasks: Vec::new(),
            text: "Note from ticketd: This Chat continues from an earlier message in another Chat. Files in the working folder may have changed since then.".to_owned(),
        };
        let sent = host
            .send_branched(
                &chat.id,
                Some(&first),
                &message,
                all_attachments,
                Vec::new(),
                Some(note),
            )
            .await;
        Ok(Created {
            chat_id: chat.id,
            send_error: sent.err().map(|error| ChatFailure::from(error).message),
        })
    }

    fn fresh(&self, chat_id: &str) -> Option<FreshHistory> {
        lock(&self.fresh).get(chat_id).copied()
    }

    fn checked(&self, chat_id: &str) -> Option<String> {
        lock(&self.checked).get(chat_id).cloned()
    }

    fn live_surroundings(&self, chat: &Chat) -> Surroundings {
        Surroundings {
            checked_turn: self.checked(&chat.id),
            // A folder ticketd made is only missing when the last read said so: it
            // makes a tidied one again.
            folder_missing: if chat.folder_managed {
                lock(&self.missing_folders).contains(&chat.id)
            } else {
                !Path::new(&chat.execution_folder).is_dir()
            },
            project: chat_project(chat, &self.projects.borrow()),
            ..Surroundings::default()
        }
    }

    /// Attaches a view: a snapshot now, then every change after it through `sink`,
    /// numbered one apart from the snapshot's cursor. Attaching starts no harness.
    pub async fn open(
        self: &Arc<Self>,
        chat_id: &str,
        history_start: Option<i64>,
        load_earlier: bool,
        sink: Sink,
    ) -> Outcome<Opened> {
        let (host, restore_generation) = self.host_with_generation_async().await?;
        let projects = self.projects.subscribe();
        let workspace_changes = crate::wake::CHANGED.subscribe();
        let (attached, subscription) = host
            .attach_with_history(chat_id, history_start, load_earlier)
            .await?;
        let chats = Arc::clone(self);
        let chat_id_owned = chat_id.to_owned();
        let (view, opened_snapshot, seen) = blocking(move || -> Outcome<_> {
            chats.check_restore_generation(restore_generation)?;
            let history_start = attached.snapshot.items.first().map(ChatItem::position);
            let mut tracker =
                Tracker::from_snapshot(&attached.snapshot.items, &attached.snapshot.sub_agents)
                    .with_turn_harnesses(&attached.snapshot.turn_harnesses)
                    .with_background_tasks(&attached.snapshot.background_tasks);
            let mut chat = attached.snapshot.chat;
            let mut workspace = chats.workspace();
            chats.check_restore_generation(restore_generation)?;
            let stored = match &workspace {
                Ok(workspace) => Some(workspace),
                Err(failure)
                    if seen_workspace_locked(failure)
                        && (attached.live.running || attached.live.saving) =>
                {
                    None
                }
                Err(failure) => return Err(failure.clone()),
            };
            let around_stale = stored.is_none();
            let branch_stale = stored.is_none();
            // The Steps sub-agents ran before this history only add to counts, so the feed reads
            // them once the view has its answer.
            tracker.steps_unread_before = history_start
                .filter(|_| attached.snapshot.earlier && !attached.snapshot.sub_agents.is_empty());
            let (mut around, around_cursor) = if let Some(workspace) = stored {
                let cached_projects = chats.cached_projects();
                let (around, cursor) = chats.surroundings(
                    workspace,
                    &chat,
                    &attached.live,
                    SurroundingsHints {
                        projects: cached_projects.as_deref().map(Vec::as_slice),
                        checked_turn: chats.checked(&chat_id_owned),
                        reuse: None,
                        cached_folder_missing: None,
                    },
                )?;
                (around, Some(cursor))
            } else {
                let messages = attached.snapshot.items.iter().filter_map(|item| {
                    let ChatItem::Message(message) = item else {
                        return None;
                    };
                    Some(message.clone())
                });
                (
                    Surroundings {
                        // The Workspace is locked, so nothing says which came from a
                        // Design; an edit of one is refused anyway.
                        queue: visible_queue(messages, &attached.live, &HashSet::new()),
                        ..chats.live_surroundings(&chat)
                    },
                    None,
                )
            };
            let fresh = chats.fresh(&chat_id_owned);
            let mut records: HashMap<String, ChatItem> = HashMap::with_capacity(attached.snapshot.items.len());
            let mut items: Vec<Item> = Vec::new();
            for mut record in attached.snapshot.items {
                let is_preview = matches!(&record, ChatItem::Tool(tool) if attached.preview_tool_ids.contains(&tool.id));
                let shown = chat_view::items(&record, &chat, &attached.live, fresh, &tracker);
                if !is_preview {
                    tracker.release_saved_output(&record, &shown);
                    if chat_view::can_release_record_output(&record, &shown)
                        && let ChatItem::Tool(tool) = &mut record
                    {
                        tool.output = None;
                    }
                }
                records.insert(record.id().to_owned(), record);
                items.extend(shown);
            }
            if let Some(workspace) = stored {
                enrich_items(workspace, &chat_id_owned, &mut items);
            }
            let sent = items
                .iter()
                .filter_map(|item| Some((item.id().to_owned(), item_digest(item)?)))
                .collect();
            let id = chats.next_feed.fetch_add(1, Ordering::SeqCst);
            let (resync, resynced) = oneshot::channel();
            let (earlier, earlier_pages) = mpsc::channel(1);
            let (seen, seen_pending) = {
                let restore = lock(&chats.restore_state);
                if restore.replacing || restore.generation != restore_generation {
                    return Err(failed(RESTORING_WORKSPACE));
                }
                let mut feeds = lock(&chats.feeds);
                // Opening always marks the Chat seen. Any retry is registered with the
                // feed before an explicit read-state change can cancel it.
                let seen = Self::try_mark_seen(&mut workspace, &chat_id_owned);
                let retry = chats.is_focused() && seen.as_ref().is_err_and(seen_workspace_locked);
                let (seen_retry, seen_pending) = watch::channel(retry);
                feeds.insert(
                    id,
                    Feed {
                        chat_id: chat_id_owned.clone(),
                        #[cfg(test)]
                        retained_output_capacity: tracker.retained_output_capacity(),
                        seen_retry,
                        _end: resync,
                        earlier,
                    },
                );
                (seen, seen_pending)
            };
            drop(workspace);
            if !around_stale {
                around.branch = folder_probe::branch(Path::new(&chat.execution_folder));
            }
            if let Ok(Some(updated)) = &seen {
                chat.seen_through = updated.seen_through;
                chat.marked_unread = updated.marked_unread;
            }
            tracker.tally_steps(&chat);
            let mut state = chat_view::chat_state(&chat, &attached.live, &tracker, &around);
            let saving = Saving::No.now(attached.live.saving);
            state.saving_history = false;
            let view = View {
                id,
                chat,
                preview_active_turn: None,
                seen_retry: seen_pending,
                live: attached.live,
                tracker,
                history_start,
                records,
                state: state.clone(),
                sequence: 0,
                sent,
                around,
                around_stale,
                around_chat_stale: around_stale,
                around_cursor,
                branch_stale,
                folder_stale: around_stale,
                folder_checked_at: Instant::now(),
                state_dirty: false,
                saving,
            };
            let snapshot = Snapshot {
                chat: state,
                items,
                earlier: attached.snapshot.earlier,
                history_start,
                cursor: 0,
            };
            Ok(((view, resynced, earlier_pages), snapshot, seen))
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        let (view, resynced, earlier_pages) = view;
        let id = view.id;
        let chats = self.clone();
        tokio::spawn(async move {
            chats.publish_seen(&view.chat.id, seen).await;
            chats
                .feed(
                    view,
                    subscription,
                    projects,
                    workspace_changes,
                    (resynced, earlier_pages),
                    sink,
                )
                .await;
            lock(&chats.feeds).remove(&id);
        });
        Ok(Opened {
            subscription: id,
            snapshot: opened_snapshot,
        })
    }

    /// Reads one bounded page without interrupting the view's live subscription.
    pub async fn earlier(
        self: &Arc<Self>,
        chat_id: &str,
        subscription: u64,
        before: i64,
    ) -> Outcome<()> {
        let (_, generation) = self.host_with_generation_async().await?;
        let sender = lock(&self.feeds)
            .get(&subscription)
            .filter(|feed| feed.chat_id == chat_id)
            .map(|feed| feed.earlier.clone())
            .ok_or_else(|| failed("This Chat view has closed."))?;
        let chats = self.clone();
        let chat_id = chat_id.to_owned();
        let page = blocking(move || -> Outcome<ChatHistoryPage> {
            Ok(chats.workspace()?.chat_history(
                &chat_id,
                before,
                ticketd_chat_host::SNAPSHOT_ITEMS,
            )?)
        })
        .await
        .map_err(|_| failed("Could not read earlier messages."))??;
        self.check_restore_generation(generation)?;
        let (done, response) = oneshot::channel();
        sender
            .send(EarlierPage {
                before,
                generation,
                page,
                done,
            })
            .await
            .map_err(|_| failed("This Chat view has closed."))?;
        response
            .await
            .map_err(|_| failed("This Chat view has closed."))?
    }

    async fn prepend_history(
        self: &Arc<Self>,
        view: &mut View,
        before: i64,
        page: ChatHistoryPage,
    ) -> Value {
        let start = page.items.first().map_or(before, ChatItem::position);
        let mut prefix = Vec::with_capacity(page.items.len());
        let mut updated_approvals = HashSet::new();
        for mut record in page.items {
            let id = record.id().to_owned();
            // The live feed can already have sent a change for a record on
            // this page. Keep that value and put it in its historical place.
            if let ChatItem::Interaction(interaction) = &record
                && let Some(tool_id) = &interaction.tool_id
            {
                updated_approvals.insert(tool_id.clone());
            }
            prefix.push(id.clone());
            match view.records.entry(id) {
                std::collections::hash_map::Entry::Occupied(mut existing) => {
                    // A journal change already carries the saved position. A preview
                    // for an unseen item can only supply its mutable fields.
                    if existing.get().position() != record.position() {
                        ticketd_chat_host::overlay_live_item(&mut record, existing.get());
                        existing.insert(record);
                    }
                }
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(record);
                }
            }
        }
        view.history_start = Some(start);

        // An earlier page can split a Turn or a Sub-agent run. Rebuild the
        // projection context from records already held by the view, plus that page.
        let mut all: Vec<_> = view.records.values().collect();
        all.sort_unstable_by_key(|record| (record.position(), record.id()));
        let start_at = view.history_start;
        view.tracker.include_earlier(all, start_at);
        let fresh = self.fresh(&view.chat.id);
        let mut items: Vec<_> = prefix
            .iter()
            .filter_map(|id| view.records.get(id))
            .flat_map(|record| {
                chat_view::items(record, &view.chat, &view.live, fresh, &view.tracker)
            })
            .collect();
        let prefix_ids: HashSet<String> = items.iter().map(|item| item.id().to_owned()).collect();
        let mut pending_changes = Vec::new();
        for record in view.records.values().filter(|record| {
            let id = record.id();
            !prefix_ids.contains(id)
                && (updated_approvals.contains(id) || chat_view::depends_on_history(record))
        }) {
            pending_changes.extend(chat_view::items(
                record,
                &view.chat,
                &view.live,
                fresh,
                &view.tracker,
            ));
        }

        let enrich_page = items.iter().any(item_needs_workspace);
        let enrich_changes = pending_changes.iter().any(item_needs_workspace);
        let needs_around = view.around_stale && !view.live.saving;
        let probe_branch = needs_around && view.branch_stale;
        let check_folder = needs_around
            && (view.folder_stale || view.folder_checked_at.elapsed() >= FEED_FOLDER_CHECK_TTL);
        if enrich_page || enrich_changes || needs_around {
            let chats = Arc::clone(self);
            let chat_id = view.chat.id.clone();
            let chat_snapshot = needs_around.then(|| view.chat.clone());
            let live_snapshot = needs_around.then(|| view.live.clone());
            let cached_folder_missing = (!check_folder).then_some(view.around.folder_missing);
            let reuse_local = if needs_around && !view.around_chat_stale {
                view.around_cursor
                    .clone()
                    .map(|cursor| ChatLocalSurroundings::from_surroundings(cursor, &view.around))
            } else {
                None
            };
            if let Ok((updated_items, updated_pending, refreshed_around)) = blocking(move || {
                if let Ok(workspace) = chats.workspace() {
                    if enrich_page {
                        enrich_items(&workspace, &chat_id, &mut items);
                    }
                    if enrich_changes {
                        enrich_items(&workspace, &chat_id, &mut pending_changes);
                    }
                    let refreshed_around = if let (Some(chat_snapshot), Some(live_snapshot)) =
                        (chat_snapshot, live_snapshot)
                    {
                        let cached_projects = chats.cached_projects();
                        let around = chats
                            .surroundings(
                                &workspace,
                                &chat_snapshot,
                                &live_snapshot,
                                SurroundingsHints {
                                    projects: cached_projects.as_deref().map(Vec::as_slice),
                                    checked_turn: chats.checked(&chat_snapshot.id),
                                    reuse: reuse_local,
                                    cached_folder_missing,
                                },
                            )
                            .ok();
                        drop(workspace);
                        around.map(|(mut around, cursor)| {
                            if probe_branch {
                                around.branch = folder_probe::branch(Path::new(
                                    &chat_snapshot.execution_folder,
                                ));
                            }
                            (around, cursor)
                        })
                    } else {
                        None
                    };
                    return (items, pending_changes, refreshed_around);
                }
                (items, pending_changes, None)
            })
            .await
            {
                items = updated_items;
                pending_changes = updated_pending;
                if let Some((mut around, cursor)) = refreshed_around {
                    if !probe_branch {
                        around.branch = view.around.branch.take();
                    } else {
                        view.branch_stale = false;
                    }
                    if check_folder {
                        view.folder_stale = false;
                        view.folder_checked_at = Instant::now();
                    }
                    view.around = around;
                    view.around_cursor = Some(cursor);
                    view.around_stale = false;
                    view.around_chat_stale = false;
                }
            } else {
                items = Vec::new();
                pending_changes = Vec::new();
            }
        }

        for item in &items {
            if let Some(digest) = item_digest(item) {
                view.sent.insert(item.id().to_owned(), digest);
            }
        }
        view.sequence += 1;
        let history = json!(ChatHistoryChange::History {
            seq: view.sequence,
            history_start: start,
            earlier: page.earlier,
            items,
        });
        // Only rows with cross-record context can read differently after a
        // prepend. Emit those changes in the normal format, on the same feed.
        let mut changes = Vec::new();
        for item in pending_changes {
            let Some(digest) = item_digest(&item) else {
                continue;
            };
            let id = item.id();
            if view.sent.get(id).is_none_or(|previous| *previous == digest) {
                continue;
            }
            view.sent.insert(id.to_owned(), digest);
            view.sequence += 1;
            changes.push(json!({"kind": "item", "seq": view.sequence, "item": item}));
        }
        view.tracker.tally_steps(&view.chat);
        view.state_dirty = false;
        let mut state = chat_view::chat_state(&view.chat, &view.live, &view.tracker, &view.around);
        state.saving_history &= view.saving == Saving::Slow;
        if chat_view::chat_state_changed(&view.state, &state) {
            view.state = state;
            view.sequence += 1;
            changes.push(json!({"kind": "chat", "seq": view.sequence, "chat": view.state}));
        }
        changes.insert(0, history);
        Value::Array(changes)
    }

    /// Detaches a view. The Chat's work continues.
    pub fn close(&self, subscription: u64) {
        // Dropping the sender ends the feed, which drops the host subscription.
        lock(&self.feeds).remove(&subscription);
    }

    /// Tells every view of the Chat to read a new snapshot, after a change the feed
    /// cannot express, such as a row that no longer exists.
    fn resync(&self, chat_id: &str) {
        lock(&self.feeds).retain(|_, feed| feed.chat_id != chat_id);
    }

    /// The Steps sub-agents ran before a position. Only counts wait for them, so a
    /// Workspace that cannot be read now is asked again.
    async fn older_steps(self: &Arc<Self>, chat: Chat, before: i64) -> OlderSteps {
        let mut logged_failure = false;
        loop {
            let (chats, chat_copy) = (Arc::clone(self), chat.clone());
            let read = blocking(move || -> Outcome<_> {
                let workspace = chats.workspace()?;
                let tools = workspace.chat_sub_agent_tools_before(&chat_copy.id, before)?;
                let harnesses = workspace.chat_turn_harnesses(&chat_copy.id)?;
                Ok(OlderSteps::read(tools, &chat_copy, &harnesses))
            });
            match read.await {
                Ok(Ok(steps)) => {
                    if logged_failure {
                        tracing::info!(
                            chat_id = %chat.id,
                            "reading older sub-agent step counts recovered"
                        );
                    }
                    return steps;
                }
                Ok(Err(failure)) => {
                    if !logged_failure {
                        tracing::warn!(
                            chat_id = %chat.id,
                            error_kind = failure.code,
                            "reading older sub-agent step counts failed; retrying"
                        );
                        logged_failure = true;
                    }
                    tokio::time::sleep(SEEN_RETRY_INTERVAL).await;
                }
                Err(join_error) => {
                    let panicked =
                        matches!(join_error, tauri::Error::JoinError(err) if err.is_panic());
                    tracing::error!(
                        chat_id = %chat.id,
                        panicked,
                        "reading older sub-agent step counts stopped; counts stay unknown"
                    );
                    return std::future::pending().await;
                }
            }
        }
    }

    async fn feed(
        self: &Arc<Self>,
        mut view: View,
        mut subscription: Subscription,
        mut projects: watch::Receiver<Arc<Vec<Project>>>,
        mut workspace_changes: watch::Receiver<()>,
        (mut resynced, mut earlier): (oneshot::Receiver<()>, mpsc::Receiver<EarlierPage>),
        sink: Sink,
    ) {
        let number = |view: &mut View, mut change: Value| {
            view.sequence += 1;
            change["seq"] = json!(view.sequence);
            change
        };
        let mut retry_seen =
            tokio::time::interval_at(Instant::now() + SEEN_RETRY_INTERVAL, SEEN_RETRY_INTERVAL);
        retry_seen.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // Waited for only while some are unread.
        let unread_before = view.tracker.steps_unread_before.unwrap_or_default();
        let older_steps = self.older_steps(view.chat.clone(), unread_before);
        tokio::pin!(older_steps);
        let mut workspace_wake_at: Option<Instant> = None;
        loop {
            enum Update {
                Chat(Option<ChatUpdate>),
                Projects,
                Workspace,
                Earlier(EarlierPage),
                OlderSteps(OlderSteps),
                SlowSave,
            }
            let pending = *view.seen_retry.borrow();
            let slow_save = view.saving.slow_at();
            let update = tokio::select! {
                update = subscription.next() => Update::Chat(update),
                Ok(()) = projects.changed() => Update::Projects,
                Ok(()) = workspace_changes.changed(), if workspace_wake_at.is_none() => {
                    workspace_changes.borrow_and_update();
                    workspace_wake_at = Some(Instant::now() + WORKSPACE_WAKE_COALESCE);
                    continue;
                }
                () = async { tokio::time::sleep_until(workspace_wake_at.unwrap_or_else(Instant::now)).await },
                    if workspace_wake_at.is_some() =>
                {
                    workspace_wake_at = None;
                    workspace_changes.borrow_and_update();
                    Update::Workspace
                }
                // Closed by the view (nobody is listening) or asked to resync.
                _ = &mut resynced => Update::Chat(None),
                Some(page) = earlier.recv() => Update::Earlier(page),
                steps = &mut older_steps, if view.tracker.steps_unread_before.is_some() =>
                    Update::OlderSteps(steps),
                () = async { tokio::time::sleep_until(slow_save.unwrap_or_else(Instant::now)).await },
                    if slow_save.is_some() => Update::SlowSave,
                Ok(()) = view.seen_retry.changed() => {
                    retry_seen.reset();
                    continue;
                }
                _ = retry_seen.tick(), if pending => {
                    self.retry_seen(view.id, &view.chat.id).await;
                    continue;
                }
            };
            let mut ended = false;
            // A Step the view shows that its sub-agent's row now replaces: a change
            // cannot remove it, so the view reads the history again.
            let mut hidden = false;
            let mut refresh_while_saving = false;
            let mut saved_records = 0;
            // Flush a pending coalesced workspace wake when a direct non-text Chat
            // update arrives so surroundings update in the same pass.
            if matches!(
                &update,
                Update::Chat(Some(
                    ChatUpdate::Changes(_) | ChatUpdate::Preview(_) | ChatUpdate::Live(_)
                ))
            ) && workspace_wake_at.take().is_some()
            {
                workspace_changes.borrow_and_update();
                view.around_stale = true;
                view.state_dirty = true;
                refresh_while_saving = true;
            }
            let records = match update {
                Update::Earlier(EarlierPage {
                    before,
                    generation,
                    page,
                    done,
                }) => {
                    if let Err(error) = self.check_restore_generation(generation) {
                        let _ = done.send(Err(error));
                        continue;
                    }
                    if view.history_start != Some(before) {
                        let _ = done.send(Err(failed("This Chat view has already moved.")));
                        continue;
                    }
                    if done.is_closed() {
                        continue;
                    }
                    let changes = self.prepend_history(&mut view, before, page).await;
                    if !sink(changes) {
                        return;
                    }
                    let _ = done.send(Ok(()));
                    continue;
                }
                Update::Projects => {
                    let projects = projects.borrow_and_update().clone();
                    refresh_project_surroundings(&mut view.around, &view.chat, &projects);
                    view.state_dirty = true;
                    Vec::new()
                }
                Update::SlowSave => {
                    view.saving = Saving::Slow;
                    view.state_dirty = true;
                    Vec::new()
                }
                Update::OlderSteps(steps) => {
                    let start = view.history_start;
                    view.tracker.include_older_steps(steps, start);
                    view.state_dirty = true;
                    Vec::new()
                }
                Update::Workspace => {
                    // Autonomous links can change what surrounds the Chat. Unrelated
                    // SQLite writes do not change `.git/HEAD`, so leave `branch_stale`
                    // untouched (focus return and `ChatRecord::Chat` re-probe it).
                    view.around_stale = true;
                    view.state_dirty = true;
                    refresh_while_saving = true;
                    Vec::new()
                }
                Update::Chat(Some(ChatUpdate::Changes(changes))) => {
                    let active = view.chat.active_turn.as_ref().map(|turn| turn.id.clone());
                    let mut records = Vec::new();
                    // A sub-agent's record first: its runs and Steps are read by it.
                    for change in &changes {
                        if let ChatRecord::SubAgent(record) = &change.record {
                            view.tracker.note_sub_agent(record);
                            view.around_stale = true;
                            view.around_chat_stale = true;
                            view.state_dirty = true;
                            refresh_while_saving = true;
                            hidden |= std::iter::once(record.tool_id.as_deref())
                                .chain(record.runs.iter().map(|run| run.tool_id.as_deref()))
                                .flatten()
                                .any(|tool_id| view.sent.contains_key(tool_id));
                        }
                    }
                    for change in changes {
                        match change.record {
                            // Read above; what shows of it is told with the Chat's state.
                            ChatRecord::SubAgent(_) => {}
                            // Told with the Chat's state, which is read again after every update.
                            ChatRecord::BackgroundTask(record) => {
                                // A task that lost contact joins the notice read from the store.
                                if record.state == BackgroundTaskState::Lost {
                                    view.around_stale = true;
                                    view.around_chat_stale = true;
                                }
                                view.tracker.note_background_task(&record);
                                view.state_dirty = true;
                            }
                            ChatRecord::Chat(mut chat) => {
                                if chat.active_turn.is_none()
                                    && let Some(preview) = &view.preview_active_turn
                                {
                                    chat.active_turn = Some(preview.clone());
                                }
                                view.chat = chat;
                                view.around_stale = true;
                                view.around_chat_stale = true;
                                view.branch_stale = true;
                                view.folder_stale = true;
                                view.state_dirty = true;
                                refresh_while_saving = true;
                            }
                            ChatRecord::Item(mut item) => {
                                // A turn starting or ending changes no Chat record, so the
                                // Chat's active turn is followed from the turn itself.
                                if let ChatItem::Turn(turn) = &item {
                                    if view
                                        .preview_active_turn
                                        .as_ref()
                                        .is_some_and(|preview| preview.id == turn.id)
                                    {
                                        view.preview_active_turn = None;
                                    }
                                    ended |= turn.state != ChatTurnState::Active;
                                    let ends_active = view.chat.active_turn.as_ref().map(|t| &t.id)
                                        == Some(&turn.id);
                                    if turn.state == ChatTurnState::Active {
                                        view.chat.active_turn = Some(turn.clone());
                                    } else if ends_active {
                                        view.chat.active_turn = None;
                                    }
                                }
                                // Only turns, user input, and interactions can affect
                                // `Surroundings` (queue, editable targets, first line).
                                if matches!(
                                    &item,
                                    ChatItem::Turn(_)
                                        | ChatItem::Interaction(_)
                                        | ChatItem::Message(ChatMessage {
                                            role: ChatRole::User,
                                            ..
                                        })
                                ) {
                                    view.around_stale = true;
                                    view.around_chat_stale = true;
                                    refresh_while_saving = true;
                                }
                                if item_may_affect_chat_state(&item) {
                                    view.state_dirty = true;
                                }
                                let affects_steps = matches!(
                                    &item,
                                    ChatItem::SubAgentRun(run)
                                        if view.tracker.sub_agent_run_affects_steps(run)
                                );
                                view.tracker.note_for_feed(&mut item);
                                view.records.insert(item.id().to_owned(), item.clone());
                                // A run that moved changes how the Steps it ran read.
                                if affects_steps && let ChatItem::SubAgentRun(run) = &item {
                                    records.extend(view.tracker.sub_agent_steps(&run.sub_agent));
                                }
                                records.push(item);
                            }
                        }
                    }
                    saved_records = records.len();
                    // A turn that ended changes how its unfinished responses read.
                    if active != view.chat.active_turn.as_ref().map(|turn| turn.id.clone()) {
                        records.extend(view.tracker.dependents());
                    }
                    // A decided approval is told on the step it was asked for.
                    records.extend(view.tracker.refolded());
                    records
                }
                Update::Chat(Some(ChatUpdate::Preview(mut records))) => {
                    for item in &mut records {
                        if let Some(saved) = view.records.get(item.id()) {
                            let mut merged = saved.clone();
                            if ticketd_chat_host::overlay_live_item(&mut merged, item) {
                                *item = merged;
                            }
                        }
                        if let ChatItem::Turn(turn) = item {
                            if turn.state == ChatTurnState::Active {
                                view.preview_active_turn = Some(turn.clone());
                                view.chat.active_turn = Some(turn.clone());
                            } else if view.chat.active_turn.as_ref().map(|t| &t.id)
                                == Some(&turn.id)
                            {
                                view.preview_active_turn = None;
                                view.chat.active_turn = None;
                            }
                        }
                        if item_may_affect_chat_state(item) {
                            view.state_dirty = true;
                        }
                        view.tracker.note_for_feed(item);
                        view.records.insert(item.id().to_owned(), item.clone());
                    }
                    records.extend(view.tracker.refolded());
                    records
                }
                Update::Chat(Some(ChatUpdate::Text {
                    message_id,
                    turn_id,
                    delta,
                })) => {
                    if let Some(ChatItem::Message(message)) = view.records.get_mut(&message_id) {
                        message.text.push_str(&delta);
                    }
                    // The view's text grows past what was last sent for it.
                    view.sent.remove(&message_id);
                    let change = if view.tracker.stream_text(&message_id, &turn_id, &delta) {
                        let item = Item::Response {
                            id: message_id,
                            at: String::new(),
                            text: delta,
                            state: "streaming",
                            turn_id: Some(turn_id),
                            owner: None,
                        };
                        json!({ "kind": "item", "item": item })
                    } else {
                        json!({ "kind": "text", "item_id": message_id, "text": delta })
                    };
                    let change = number(&mut view, change);
                    if !sink(change) {
                        return;
                    }
                    continue;
                }
                Update::Chat(Some(ChatUpdate::Live(live))) => {
                    view.state_dirty = true;
                    let before = std::mem::replace(&mut view.live, *live);
                    view.saving = view.saving.now(view.live.saving);
                    // Codex reports its context after every model call, stamped with the
                    // time; nothing the records show depends on it.
                    let context_only = before != view.live
                        && ChatLive {
                            context: before.context.clone(),
                            ..view.live.clone()
                        } == before;
                    if context_only {
                        Vec::new()
                    } else {
                        // An identical Live frame is only sent after `Command::Changed`
                        // (`invalidate_live()`), e.g., on focus return or an explicit reread,
                        // which must refresh surroundings and the git branch. For normal
                        // live transitions, only sending/problem changes affect surroundings.
                        if before == view.live {
                            if !view.live.saving {
                                view.around_stale = true;
                                view.around_chat_stale = true;
                                view.branch_stale = true;
                                view.folder_stale = true;
                            }
                        } else if !view.live.saving
                            && (before.sending != view.live.sending
                                || before.problem != view.live.problem
                                || before.held != view.live.held)
                        {
                            view.around_stale = true;
                            view.around_chat_stale = true;
                        }
                        // Whether a stored request can still be answered is live state.
                        let mut records = view.tracker.dependents();
                        // Input the host began or stopped holding to send reads differently.
                        let (held_before, sending) = (&before.sending, &view.live.sending);
                        let moved: Vec<&String> = held_before
                            .iter()
                            .filter(|id| !sending.contains(id))
                            .chain(sending.iter().filter(|id| !held_before.contains(id)))
                            .collect();
                        if !moved.is_empty() {
                            let chats = Arc::clone(self);
                            let chat_id = view.chat.id.clone();
                            let moved_ids: Vec<String> = moved.into_iter().cloned().collect();
                            let Ok(Ok(mut moved)) = blocking(move || {
                                chats.workspace().and_then(|workspace| {
                                    moved_ids.iter().try_fold(Vec::new(), |mut messages, id| {
                                        if let Some(ChatItem::Message(message)) =
                                            workspace.chat_history_item(&chat_id, id)?
                                        {
                                            messages.push(message);
                                        }
                                        Ok(messages)
                                    })
                                })
                            })
                            .await
                            else {
                                break;
                            };
                            // Back in the queue, it has no row; a change cannot remove one.
                            if moved.iter().any(|message| {
                                !sending.contains(&message.id)
                                    && message.standing() == ChatInputStanding::Queued
                            }) {
                                break;
                            }
                            moved.sort_by_key(|message| message.position);
                            records.extend(moved.into_iter().map(|message| {
                                let id = message.id.clone();
                                let item = ChatItem::Message(message);
                                view.records.insert(id, item.clone());
                                item
                            }));
                        }
                        records
                    }
                }
                Update::Chat(Some(ChatUpdate::Resync) | None) => break,
            };
            // A turn that ends while its Chat is in view is seen.
            if ended && self.request_seen(view.id) {
                self.retry_seen(view.id, &view.chat.id).await;
            }
            // At most one workspace use per update, and only when something needs it.
            let mut batch = Vec::new();
            let fresh = self.fresh(&view.chat.id);
            let mut pending_items = Vec::new();
            for (index, record) in records.into_iter().enumerate() {
                // A run that began before the displayed history keeps its earlier
                // place when it finishes. The view can reveal it with Load earlier.
                if matches!(record, ChatItem::SubAgentRun(_))
                    && view
                        .history_start
                        .is_some_and(|start| record.position() < start)
                {
                    continue;
                }
                let shown = chat_view::items(&record, &view.chat, &view.live, fresh, &view.tracker);
                if index < saved_records {
                    view.tracker.release_saved_output(&record, &shown);
                    if chat_view::can_release_record_output(&record, &shown)
                        && let Some(ChatItem::Tool(tool)) = view.records.get_mut(record.id())
                    {
                        tool.output = None;
                    }
                }
                if let ChatItem::Tool(tool) = &record
                    && shown.is_empty()
                    && view.sent.contains_key(&tool.id)
                {
                    hidden = true;
                }
                pending_items.extend(shown);
            }
            let enrich_changes = pending_items.iter().any(item_needs_workspace);
            let needs_around =
                !hidden && view.around_stale && (!view.live.saving || refresh_while_saving);
            let probe_branch = needs_around && view.branch_stale;
            let check_folder = needs_around
                && (view.folder_stale || view.folder_checked_at.elapsed() >= FEED_FOLDER_CHECK_TTL);
            let (pending_items, refreshed_around) = if enrich_changes || needs_around {
                let chats = Arc::clone(self);
                let chat_id = view.chat.id.clone();
                let chat_snapshot = needs_around.then(|| view.chat.clone());
                let live_snapshot = needs_around.then(|| view.live.clone());
                let cached_folder_missing = (!check_folder).then_some(view.around.folder_missing);
                let reuse_local = if needs_around && !view.around_chat_stale {
                    view.around_cursor.clone().map(|cursor| {
                        ChatLocalSurroundings::from_surroundings(cursor, &view.around)
                    })
                } else {
                    None
                };
                blocking(move || {
                    if let Ok(workspace) = chats.workspace() {
                        if enrich_changes {
                            enrich_items(&workspace, &chat_id, &mut pending_items);
                        }
                        let refreshed_around = if let (Some(chat_snapshot), Some(live_snapshot)) =
                            (chat_snapshot, live_snapshot)
                        {
                            let cached_projects = chats.cached_projects();
                            let around = chats
                                .surroundings(
                                    &workspace,
                                    &chat_snapshot,
                                    &live_snapshot,
                                    SurroundingsHints {
                                        projects: cached_projects.as_deref().map(Vec::as_slice),
                                        checked_turn: chats.checked(&chat_snapshot.id),
                                        reuse: reuse_local,
                                        cached_folder_missing,
                                    },
                                )
                                .ok();
                            drop(workspace);
                            around.map(|(mut around, cursor)| {
                                if probe_branch {
                                    around.branch = folder_probe::branch(Path::new(
                                        &chat_snapshot.execution_folder,
                                    ));
                                }
                                (around, cursor)
                            })
                        } else {
                            None
                        };
                        return (pending_items, refreshed_around);
                    }
                    (pending_items, None)
                })
                .await
                .unwrap_or_default()
            } else {
                (pending_items, None)
            };
            for item in pending_items {
                let Some(digest) = item_digest(&item) else {
                    continue;
                };
                let id = item.id().to_owned();
                // An item the view already has as it is now is not sent again.
                if view.sent.get(&id) == Some(&digest) {
                    continue;
                }
                let before = handover_view::place_before(&item, &view.records, &view.sent, |row| {
                    chat_view::items(row, &view.chat, &view.live, fresh, &view.tracker)
                });
                view.sent.insert(id, digest);
                let mut change = json!({ "kind": "item", "item": item });
                if let Some(before) = before {
                    change["before"] = json!(before);
                }
                batch.push(number(&mut view, change));
            }
            if hidden {
                break;
            }
            if let Some((mut around, cursor)) = refreshed_around {
                if !probe_branch {
                    around.branch = view.around.branch.take();
                } else {
                    view.branch_stale = false;
                }
                if check_folder {
                    view.folder_stale = false;
                    view.folder_checked_at = Instant::now();
                }
                view.around = around;
                view.around_cursor = Some(cursor);
                view.around_stale = false;
                view.around_chat_stale = false;
                view.state_dirty = true;
            }
            if view.tracker.tally_steps(&view.chat) {
                view.state_dirty = true;
            }
            if view.state_dirty {
                view.state_dirty = false;
                let mut state =
                    chat_view::chat_state(&view.chat, &view.live, &view.tracker, &view.around);
                state.saving_history &= view.saving == Saving::Slow;
                if chat_view::chat_state_changed(&view.state, &state) {
                    view.state = state;
                    let change = json!({ "kind": "chat", "chat": view.state });
                    batch.push(number(&mut view, change));
                }
            }
            #[cfg(test)]
            if let Some(feed) = lock(&self.feeds).get_mut(&view.id) {
                feed.retained_output_capacity = view.tracker.retained_output_capacity();
            }
            // An update's changes arrive together, so the view draws once for them.
            if !batch.is_empty() && !sink(Value::Array(batch)) {
                return;
            }
        }
        let restoring = lock(&self.restore_state).replacing;
        if restoring {
            // Restore ends the host subscription even if replacement fails. Retire
            // the feed before waiting for admission to reopen.
            lock(&self.feeds).remove(&view.id);
            drop(subscription);
            drop(self.restore_owner.lock().await);
        }
        let change = number(&mut view, json!({ "kind": "resync" }));
        sink(change);
    }

    pub async fn schedule_review_handoff(
        self: &Arc<Self>,
        reference: &str,
        send_request_id: &str,
    ) -> ReviewDelivery {
        let chats = Arc::clone(self);
        let reference = reference.to_owned();
        let send_request_id = send_request_id.to_owned();
        let status = blocking(move || {
            Ok(chats
                .workspace()?
                .queue_review_handoff(&reference, &send_request_id)?)
        })
        .await
        .map_err(|error| failed(error.to_string()))
        .and_then(std::convert::identity);
        let status = match status {
            Ok(status) => status,
            Err(error) => return ReviewDelivery::failed(None, error),
        };
        if let ReviewHandoff::Queued { chat_id } = &status {
            let scheduled = async {
                self.host_async()
                    .await?
                    .schedule_review_handoff(chat_id)
                    .await?;
                Ok(())
            }
            .await;
            if let Err(error) = scheduled {
                return ReviewDelivery::failed(Some(status), error);
            }
        }
        self.review_delivery(Some(status))
    }

    pub fn review_handoff_status(
        &self,
        reference: &str,
        send_request_id: &str,
    ) -> Outcome<ReviewDelivery> {
        let status = self
            .workspace()?
            .review_handoff_status(reference, send_request_id)?;
        Ok(self.review_delivery(status))
    }

    fn review_delivery(&self, status: Option<ReviewHandoff>) -> ReviewDelivery {
        let problem = match &status {
            Some(ReviewHandoff::Queued { chat_id }) => self
                .started_host()
                .map(|host| host.live_for(chat_id))
                .and_then(|live| match live.problem? {
                    ChatProblem::OpenFailed { problem, .. } => Some(problem.message),
                    ChatProblem::DispatchRefused { detail }
                    | ChatProblem::RuntimeLost { detail }
                    | ChatProblem::StorageFailed { detail } => Some(detail),
                    ChatProblem::CleanupUnconfirmed { reason } => Some(reason),
                }),
            _ => None,
        };
        ReviewDelivery {
            status,
            problem,
            can_retry: false,
        }
    }

    pub async fn review_handoff_after_undo(
        self: &Arc<Self>,
        reference: &str,
        send_request_id: &str,
    ) -> Outcome<Option<String>> {
        let chats = Arc::clone(self);
        let reference = reference.to_owned();
        let send_request_id = send_request_id.to_owned();
        let status = blocking(move || -> Outcome<_> {
            Ok(chats
                .workspace()?
                .review_handoff_status(&reference, &send_request_id)?)
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        Ok(match status {
            Some(
                ReviewHandoff::Sent { chat_id }
                | ReviewHandoff::Sending { chat_id }
                | ReviewHandoff::Uncertain { chat_id },
            ) => Some(chat_id),
            Some(ReviewHandoff::Withdrawn { chat_id }) => {
                if let Some(host) = self.started_host() {
                    let _ = host.notify_changed(&chat_id).await;
                }
                None
            }
            _ => None,
        })
    }

    pub async fn send(self: &Arc<Self>, chat_id: &str, text: &str, mode: SendMode) -> Outcome<()> {
        text_argument(text, "The message")?;
        self.host_async()
            .await?
            .send(chat_id, None, text, mode)
            .await?;
        Ok(())
    }

    /// Send a fresh copy of the failed turn's input using the original attachment bytes.
    pub async fn retry_message(
        &self,
        chat_id: &str,
        turn_id: &str,
        message_id: &str,
        attachment_ids: &[String],
    ) -> Outcome<()> {
        let host = self.host()?;
        let (text, attachments) = {
            let workspace = self.workspace()?;
            let chat = workspace.chat(chat_id)?;
            let since = workspace.chat_program_position(chat_id)?;
            if chat.archived
                || chat.trashed
                || workspace.chat_latest_turn(chat_id)?.is_none_or(|turn| {
                    turn.id != turn_id
                        || turn.state != ChatTurnState::Failed
                        || turn.position < since
                })
            {
                return Err(stale(
                    "The Chat moved on. Open the Chat to see its latest turn.",
                ));
            }
            let Some(ChatItem::Message(message)) =
                workspace.chat_history_item(chat_id, message_id)?
            else {
                return Err(stale(
                    "Open the Chat to find the message you want to send again.",
                ));
            };
            if message.role != ChatRole::User || message.owner != ChatOwner::Main || message.queued
            {
                return Err(stale(
                    "Open the Chat to find the message you want to send again.",
                ));
            }
            let unavailable = || {
                ChatFailure {
                code: "gone",
                message: "An original attachment is unavailable. Open Chat and attach the file before sending again.".into(),
                prepared_worktree: None,
                restart_at: None,
            }
            };
            if message
                .attachments
                .iter()
                .map(|file| &file.id)
                .ne(attachment_ids.iter())
            {
                return Err(unavailable());
            }
            let attachments = attachment_ids
                .iter()
                .map(|id| {
                    workspace
                        .chat_attachment_content(chat_id, id)
                        .map_err(|_| unavailable())
                })
                .collect::<Outcome<Vec<_>>>()?;
            (message.text, attachments)
        };
        host.send_linking(chat_id, &text, SendMode::Auto, attachments, Vec::new())
            .await?;
        Ok(())
    }

    fn decode_message_attachments(
        text: &str,
        files: Vec<AttachmentInput>,
        limit: u64,
    ) -> Outcome<Vec<ChatAttachmentContent>> {
        if files.is_empty() {
            text_argument(text, "The message")?;
            return Ok(Vec::new());
        }
        text_byte_limit(text, "The message")?;
        files
            .into_iter()
            .map(|file| {
                ChatAttachmentContent::from_data_url(&file.name, &file.data_url, limit)
                    .map_err(ChatFailure::from)
            })
            .collect()
    }

    /// Saves a message or queued edit with the records it mentions or quotes, so the
    /// harness is told about the links with this message (spec 21.4).
    ///
    /// Sends a message, for a saved Agent when `recipient` names one. Who it is
    /// for, and the context it leaves out, are recorded with the input's ID before
    /// the input exists, so it cannot be sent otherwise.
    #[allow(clippy::too_many_arguments)]
    #[cfg(test)]
    pub async fn send_linking_to(
        self: &Arc<Self>,
        chat_id: &str,
        text: &str,
        mode: SendMode,
        links: &[LinkRef],
        files: Vec<AttachmentInput>,
        queue_edit: Option<QueueEditSave>,
        recipient: Option<&str>,
        excluded: &[String],
    ) -> Outcome<()> {
        self.send_sharing(
            chat_id,
            text,
            mode,
            links,
            files,
            queue_edit,
            recipient,
            excluded,
            &[],
            None,
        )
        .await
    }

    /// [`Chats::send_linking_to`] with the Whiteboard notes the message shares,
    /// kept as they are now.
    #[allow(clippy::too_many_arguments)]
    pub async fn send_sharing(
        self: &Arc<Self>,
        chat_id: &str,
        text: &str,
        mode: SendMode,
        links: &[LinkRef],
        files: Vec<AttachmentInput>,
        queue_edit: Option<QueueEditSave>,
        recipient: Option<&str>,
        excluded: &[String],
        notes: &[String],
        comment_guard: Option<CommentSendGuard>,
    ) -> Outcome<()> {
        let action = match mode {
            SendMode::Auto => CommentSendAction::Send,
            SendMode::Queue | SendMode::AfterTurn => CommentSendAction::Queue,
        };
        let prepared = recipient.is_some() || !excluded.is_empty() || !notes.is_empty();
        let links: Vec<_> = links.iter().cloned().map(ChatLink::from).collect();
        if let Some(edit) = queue_edit {
            if edit.message_ids.is_empty() {
                return Err(failed("choose a queued message to edit"));
            }
            let command_id = queue_edit_save_id(&edit.command_id)?;
            let chats = Arc::clone(self);
            let chat_id_owned = chat_id.to_owned();
            let text_owned = text.to_owned();
            let recipient_owned = recipient.map(str::to_owned);
            let excluded_owned = excluded.to_vec();
            let notes_owned = notes.to_vec();
            let command_id_for_task = command_id.clone();
            let (host, replayed, attachments, edit) = blocking(move || -> Outcome<_> {
                let host = chats.host()?;
                let edit = ChatQueueEdit {
                    replaces: edit.message_ids,
                    links,
                };
                // A saved edit can replay after the current upload limit changed.
                // Core checks that limit in the transaction for a new edit.
                let attachments =
                    Self::decode_message_attachments(&text_owned, files, MAX_BACKUP_FILE_BYTES)?;
                if let Some(guard) = &comment_guard
                    && !chats
                        .workspace()?
                        .chat_queue_edit_saved(&chat_id_owned, &command_id_for_task)?
                {
                    chats.validate_comment_send(
                        &chat_id_owned,
                        action,
                        recipient_owned.as_deref(),
                        guard,
                    )?;
                }
                let mut workspace = chats.workspace()?;
                if prepared {
                    workspace.prepare_chat_input(
                        &command_id_for_task,
                        &chat_id_owned,
                        recipient_owned.as_deref(),
                        &excluded_owned,
                    )?;
                }
                if !notes_owned.is_empty() {
                    // A note the queued message shared stays as it was queued.
                    workspace.prepare_edited_input_notes(
                        &command_id_for_task,
                        &chat_id_owned,
                        &notes_owned,
                        &chat_id_owned,
                        &edit.replaces,
                    )?;
                }
                let replayed = workspace
                    .chat_queue_edit_saved(&chat_id_owned, &command_id_for_task)?
                    && workspace
                        .replay_chat_input_with_edit(
                            &command_id_for_task,
                            &chat_id_owned,
                            &text_owned,
                            &attachments,
                            Some(&edit),
                        )?
                        .is_some();
                Ok((host, replayed, attachments, edit))
            })
            .await
            .map_err(|error| failed(error.to_string()))??;
            if replayed {
                self.resync(chat_id);
                return Ok(());
            }
            host.send_with_edit(
                chat_id,
                Some(&command_id),
                text,
                mode,
                attachments,
                Some(edit),
            )
            .await?;
            self.resync(chat_id);
            return Ok(());
        }

        if files.is_empty() && !prepared && links.is_empty() && comment_guard.is_none() {
            return self.send(chat_id, text, mode).await;
        }
        let chats = Arc::clone(self);
        let chat_id_owned = chat_id.to_owned();
        let text_owned = text.to_owned();
        let recipient_owned = recipient.map(str::to_owned);
        let excluded_owned = excluded.to_vec();
        let notes_owned = notes.to_vec();
        let (host, attachments, command_id) = blocking(move || -> Outcome<_> {
            let host = chats.host()?;
            if files.is_empty() && !prepared && comment_guard.is_none() {
                let attachments = Self::decode_message_attachments(&text_owned, files, 0)?;
                return Ok((host, attachments, None));
            }
            let limit = if files.is_empty() {
                0
            } else {
                chats.workspace()?.attachment_upload_limit()?
            };
            let attachments = Self::decode_message_attachments(&text_owned, files, limit)?;
            if let Some(guard) = &comment_guard {
                chats.validate_comment_send(
                    &chat_id_owned,
                    action,
                    recipient_owned.as_deref(),
                    guard,
                )?;
            }
            let command_id = if prepared {
                let mut workspace = chats.workspace()?;
                let command_id = uuid::Uuid::new_v4().to_string();
                workspace.prepare_chat_input(
                    &command_id,
                    &chat_id_owned,
                    recipient_owned.as_deref(),
                    &excluded_owned,
                )?;
                if !notes_owned.is_empty() {
                    workspace.prepare_chat_input_notes(
                        &command_id,
                        &chat_id_owned,
                        &notes_owned,
                    )?;
                }
                Some(command_id)
            } else {
                None
            };
            Ok((host, attachments, command_id))
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        if let Some(command_id) = command_id {
            host.send_identified(chat_id, &command_id, text, mode, attachments, links)
                .await?;
            return Ok(());
        }
        if attachments.is_empty() && links.is_empty() {
            return self.send(chat_id, text, mode).await;
        }
        host.send_linking(chat_id, text, mode, attachments, links)
            .await?;
        Ok(())
    }

    pub fn attachment_preview(
        &self,
        chat_id: &str,
        id: &str,
    ) -> Outcome<ticketd_core::ChatAttachmentPreview> {
        Ok(self.workspace()?.chat_attachment_preview(chat_id, id)?)
    }

    pub fn attachment_zip_entry(
        &self,
        chat_id: &str,
        id: &str,
        path: &str,
    ) -> Outcome<ticketd_core::ChatLocalFilePreview> {
        Ok(self
            .workspace()?
            .chat_attachment_zip_entry(chat_id, id, path)?)
    }

    pub fn attachment_pdf(&self, chat_id: &str, id: &str) -> Outcome<Vec<u8>> {
        Ok(self.workspace()?.chat_attachment_pdf(chat_id, id)?)
    }

    pub fn export_attachment(&self, chat_id: &str, id: &str, destination: &Path) -> Outcome<()> {
        self.host()?;
        self.workspace()?
            .export_chat_attachment(chat_id, id, destination)?;
        Ok(())
    }

    pub fn capture_attachment(&self, file: AttachmentInput) -> Outcome<String> {
        let limit = self.workspace()?.attachment_upload_limit()?;
        let content = ChatAttachmentContent::from_data_url(&file.name, &file.data_url, limit)
            .map_err(|error| ChatFailure {
                code: "invalid_attachment",
                message: error.to_string(),
                prepared_worktree: None,
                restart_at: None,
            })?;
        Ok(content.media_type().to_owned())
    }

    fn cached_folder_files(&self, root: &Path) -> Arc<Vec<FolderFile>> {
        {
            let mut cache = lock(&self.folder_files_cache);
            cache.retain(|entry| entry.captured_at.elapsed() < FOLDER_FILES_CACHE_TTL);
            if let Some(entry) = cache.iter().find(|entry| entry.root == root) {
                return Arc::clone(&entry.files);
            }
        }
        let files = Arc::new(collect_folder_files(root));
        let mut cache = lock(&self.folder_files_cache);
        cache.retain(|entry| {
            entry.captured_at.elapsed() < FOLDER_FILES_CACHE_TTL && entry.root != root
        });
        if cache.len() >= FOLDER_FILES_CACHE_MAX_ROOTS {
            cache.remove(0);
        }
        cache.push(CachedFolderFiles {
            root: root.to_path_buf(),
            files: Arc::clone(&files),
            captured_at: std::time::Instant::now(),
        });
        files
    }

    /// What the composer's `@` menu offers from a Chat's folder.
    pub fn files(&self, path: &str, query: &str) -> Outcome<Vec<FolderFile>> {
        self.host()?;
        let folder = folder_argument(path)?;
        let snapshot = self.cached_folder_files(Path::new(&folder));
        Ok(filter_folder_files(&snapshot, query))
    }

    /// The Chats (and, for a ticket, linked sub-agents) outside the trash linked to
    /// one record, for the record's own page.
    pub fn linked_to(&self, link: &LinkRef) -> Outcome<Vec<Summary>> {
        self.host()?;
        let link = ChatLink::from(link.clone());
        let workspace = self.workspace()?;
        let mut relevant_chats = workspace.chats_linked_to(&link)?;
        let direct_ids: HashSet<String> =
            relevant_chats.iter().map(|chat| chat.id.clone()).collect();
        let linked_subs = if link.kind == ChatLinkKind::Ticket {
            workspace.ticket_linked_sub_agents(&link.id)?
        } else {
            Vec::new()
        };
        if direct_ids.is_empty() && linked_subs.is_empty() {
            return Ok(Vec::new());
        }
        let mut seen_ids = direct_ids.clone();
        let extra_ids: Vec<String> = linked_subs
            .iter()
            .filter(|linked_sub| seen_ids.insert(linked_sub.chat_id.clone()))
            .map(|linked_sub| linked_sub.chat_id.clone())
            .collect();
        if !extra_ids.is_empty() {
            relevant_chats.extend(workspace.visible_chats_by_ids(&extra_ids)?);
        }
        if relevant_chats.is_empty() {
            return Ok(Vec::new());
        }
        let live_map = self
            .started_host()
            .map(|host| host.live())
            .unwrap_or_default();
        let projects = self.projects_for(&workspace)?;
        let today = workspace.today_chat_rows()?;
        let relevant_chats: Vec<_> = relevant_chats
            .into_iter()
            .filter(|chat| visible_today_chat(chat, &today, &live_map))
            .collect();
        if relevant_chats.is_empty() {
            return Ok(Vec::new());
        }
        let summaries =
            self.summaries_for(&workspace, &relevant_chats, &projects, &live_map, &today)?;
        let by_id: HashMap<String, Summary> = summaries
            .iter()
            .map(|row| (row.id.clone(), row.clone()))
            .collect();
        let mut rows: Vec<Summary> = summaries
            .into_iter()
            .filter(|row| direct_ids.contains(&row.id))
            .collect();

        if !linked_subs.is_empty() {
            let (generation, sequence) = workspace.chat_change_cursor()?;
            let mut snapshots = HashMap::new();
            for linked_sub in linked_subs {
                let Some(parent) = by_id.get(&linked_sub.chat_id) else {
                    continue;
                };
                let live = live_map
                    .get(&linked_sub.chat_id)
                    .cloned()
                    .unwrap_or_else(ChatLive::idle);
                if !snapshots.contains_key(&linked_sub.chat_id) {
                    let snapshot = self.active_snapshot_with_cursor(
                        &workspace,
                        &linked_sub.chat_id,
                        &generation,
                        sequence,
                    )?;
                    let outside = live_requests_outside(
                        &workspace,
                        &linked_sub.chat_id,
                        &live,
                        &snapshot.items,
                    )?;
                    snapshots.insert(linked_sub.chat_id.clone(), (snapshot, outside));
                }
                let Some((snapshot, outside)) = snapshots.get(&linked_sub.chat_id) else {
                    continue;
                };
                let Some(sub_agent) = snapshot
                    .sub_agents
                    .iter()
                    .find(|record| record.native_id == linked_sub.sub_agent_id)
                else {
                    continue;
                };
                if let Some(sub_row) = chat_view::sub_agent_summary(
                    parent,
                    &live,
                    sub_agent,
                    snapshot.items.iter().chain(outside),
                ) {
                    rows.push(sub_row);
                }
            }
        }

        let mut seen = HashSet::new();
        rows.retain(|row| {
            seen.insert((
                row.id.clone(),
                row.sub_agent.as_ref().map(|sub| sub.id.clone()),
            ))
        });
        rows.sort_by(|a, b| {
            a.status
                .rank
                .cmp(&b.status.rank)
                .then_with(|| b.updated_at.cmp(&a.updated_at))
                .then_with(|| a.id.cmp(&b.id))
                .then_with(|| {
                    a.sub_agent
                        .as_ref()
                        .map(|sub| sub.id.as_str())
                        .cmp(&b.sub_agent.as_ref().map(|sub| sub.id.as_str()))
                })
        });
        Ok(rows)
    }

    pub async fn remove_queued(self: &Arc<Self>, chat_id: &str, message_id: &str) -> Outcome<()> {
        let message_id = message_id.to_owned();
        let (host, _) = self
            .save_workspace_change(chat_id, move |_, workspace, id| {
                Ok(workspace.withdraw_chat_input(id, &message_id)?)
            })
            .await?;
        host.notify_changed(chat_id).await?;
        // A withdrawn message that was tried before has a transcript row to remove.
        self.resync(chat_id);
        Ok(())
    }

    pub async fn reorder_queued(
        self: &Arc<Self>,
        chat_id: &str,
        expected_order: Vec<String>,
        order: Vec<String>,
    ) -> Outcome<()> {
        Ok(self
            .host_async()
            .await?
            .reorder_queued(chat_id, expected_order, order)
            .await?)
    }

    pub async fn edit_queued(
        self: &Arc<Self>,
        chat_id: &str,
        message_id: &str,
    ) -> Outcome<QueuedDraft> {
        let (text, attachments) = self
            .host_async()
            .await?
            .prepare_queue_edit(chat_id, message_id)
            .await?;
        Ok(QueuedDraft {
            text,
            attachments: attachments
                .into_iter()
                .map(AttachmentInput::from_content)
                .collect(),
        })
    }

    pub async fn confirm_queue_edit(
        self: &Arc<Self>,
        chat_id: &str,
        message_id: &str,
        transfer_id: &str,
    ) -> Outcome<bool> {
        let transfer_id = uuid::Uuid::parse_str(transfer_id)
            .map_err(|_| failed("the transfer id must be a UUID"))?;
        let held = self
            .host_async()
            .await?
            .confirm_queue_edit(chat_id, message_id, &format!("{transfer_id}:queue-edit"))
            .await?;
        if held {
            self.resync(chat_id);
        }
        Ok(held)
    }

    pub fn check_queue_edits(
        &self,
        chat_id: &str,
        saves: Vec<String>,
        removals: Vec<String>,
    ) -> Outcome<QueueEditStatus> {
        self.host()?;
        let saves = saves
            .into_iter()
            .map(|id| queue_edit_save_id(&id).map(|key| (id, key)))
            .collect::<Outcome<Vec<_>>>()?;
        let result = self.workspace()?.read(|workspace| {
            let mut saved = Vec::new();
            for (id, key) in saves {
                if workspace.chat_queue_edit_saved(chat_id, &key)? {
                    saved.push(id);
                }
            }
            let removed = if removals.is_empty() {
                removals
            } else {
                let editing = held::still_editing(workspace, chat_id)?;
                removals
                    .into_iter()
                    .filter(|id| !editing.contains(id))
                    .collect()
            };
            Ok(QueueEditStatus { saved, removed })
        })?;
        Ok(result)
    }

    pub async fn resume_queue(self: &Arc<Self>, chat_id: &str) -> Outcome<()> {
        // Also brings back the advice and discussion requests a quit interrupted.
        let result = self.advice(self.host_async().await?).resume(chat_id).await;
        self.wake_advice();
        Ok(result?)
    }

    /// Sends one queued message now, alone; see `ChatHost::send_queued_now`.
    pub async fn send_queued_now(self: &Arc<Self>, chat_id: &str, message_id: &str) -> Outcome<()> {
        Ok(self
            .host_async()
            .await?
            .send_queued_now(chat_id, message_id)
            .await?)
    }

    pub async fn stop(self: &Arc<Self>, chat_id: &str) -> Outcome<()> {
        // A Stop wins over a late answer: nothing of this Chat publishes after it.
        let result = self.advice(self.host_async().await?).stop(chat_id).await;
        self.wake_advice();
        Ok(result?)
    }

    /// Sends the person's text to one sub-agent in the live session.
    pub async fn send_sub_agent(
        self: &Arc<Self>,
        chat_id: &str,
        sub_agent: &str,
        text: &str,
        comment_guard: Option<CommentSendGuard>,
    ) -> Outcome<()> {
        text_argument(text, "The message")?;
        let host = self.host_async().await?;
        if let Some(guard) = comment_guard {
            let chats = Arc::clone(self);
            let chat_id = chat_id.to_owned();
            let sub_agent = sub_agent.to_owned();
            blocking(move || {
                chats.validate_comment_send(
                    &chat_id,
                    CommentSendAction::SubAgent,
                    Some(&sub_agent),
                    &guard,
                )
            })
            .await
            .map_err(|error| failed(error.to_string()))??;
        }
        Ok(host.send_sub_agent(chat_id, sub_agent, text).await?)
    }

    /// The Chat's task `task_id` (`BackgroundTaskView::id`) and its harness.
    fn background_task(
        &self,
        chat_id: &str,
        task_id: &str,
    ) -> Outcome<(ChatBackgroundTask, String)> {
        let workspace = self.workspace()?;
        let chat = workspace.chat(chat_id)?;
        let task = workspace
            .chat_background_tasks(chat_id)?
            .into_iter()
            .find(|task| task.id == task_id)
            .ok_or_else(|| stale("This background task no longer exists."))?;
        let harness = workspace
            .chat_turn_harnesses(chat_id)?
            .of(task.turn_id.as_deref(), task.position, &chat.harness)
            .to_owned();
        Ok((task, harness))
    }

    /// One read of a task's log: the text ticketd stored, or for a Claude Code task that
    /// ended, the exact file the harness recorded for it (never a path from the caller).
    /// A task with no output yet reads as empty text; a recorded file that is gone reads as
    /// empty and complete; a file that is not safe to read is `failed`.
    pub async fn background_task_output(
        self: &Arc<Self>,
        chat_id: &str,
        task_id: &str,
        offset: Option<u64>,
    ) -> Outcome<TaskOutput> {
        let chats = Arc::clone(self);
        let chat_id = chat_id.to_owned();
        let task_id = task_id.to_owned();
        blocking(move || -> Outcome<TaskOutput> {
            let (task, harness) = chats.background_task(&chat_id, &task_id)?;
            let ended = task.state != BackgroundTaskState::Running;
            match background_task_output::source(&task, &harness).0 {
                OutputSource::Rpc => Ok(background_task_output::stored(&task, offset)),
                OutputSource::None => Ok(TaskOutput::empty(ended)),
                OutputSource::File => {
                    background_task_output::from_file(task.output_file.as_deref(), offset)
                        .map_err(|error| failed(error.message()))
                }
            }
        })
        .await
        .map_err(|_| failed("The log could not be read."))?
    }

    /// Stops one background task and nothing else. `task_id` is `BackgroundTaskView::id`.
    /// Stale when it is unknown or no longer runs; failed when its harness cannot stop one
    /// task alone or refused; unconfirmed when the request was written without an answer.
    pub async fn stop_background_task(
        self: &Arc<Self>,
        chat_id: &str,
        task_id: &str,
    ) -> Outcome<()> {
        let chats = Arc::clone(self);
        let chat_id_owned = chat_id.to_owned();
        let task_id = task_id.to_owned();
        let (host, native_id) = blocking(move || -> Outcome<(ChatHost, String)> {
            let (task, harness) = chats.background_task(&chat_id_owned, &task_id)?;
            if task.state != BackgroundTaskState::Running {
                return Err(stale("This background task is not running."));
            }
            if !chat_view::background_task_stoppable(&task, &harness) {
                return Err(failed("This harness can't stop one task."));
            }
            Ok((chats.host()?, task.native_id))
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        Ok(host.stop_background_task(chat_id, &native_id).await?)
    }

    /// The person stops one sub-agent of the Chat, named as the view names it. It no longer
    /// running is a stale view, not a failure.
    pub async fn stop_sub_agent(self: &Arc<Self>, chat_id: &str, sub_agent: &str) -> Outcome<()> {
        Ok(self
            .host_async()
            .await?
            .stop_sub_agent(chat_id, sub_agent)
            .await?)
    }

    /// Answers a request only while the host holds it as live.
    pub async fn answer(
        self: &Arc<Self>,
        chat_id: &str,
        request_id: &str,
        answer: Answer,
    ) -> Outcome<()> {
        let host = self.host_async().await?;
        let live = self.live(chat_id);
        let Some(request) = live
            .interactions
            .iter()
            .find(|request| request.interaction_id == request_id)
        else {
            return Err(stale(HostError::InteractionExpired.to_string()));
        };
        let answer = match (&request.kind, answer) {
            (InteractionKind::Approval { decisions, .. }, Answer::Choice { option_id }) => {
                let decision = chat_view::approval_decision(&option_id)
                    .filter(|decision| decisions.contains(decision))
                    .ok_or_else(|| failed("that choice was not offered for this request"))?;
                InteractionAnswer::Approval(decision)
            }
            (InteractionKind::NativeApproval { options, .. }, Answer::Choice { option_id }) => {
                if !options.iter().any(|option| option.id == option_id) {
                    return Err(failed("that choice was not offered for this request"));
                }
                InteractionAnswer::NativeApproval(option_id)
            }
            (
                InteractionKind::Approval { .. } | InteractionKind::NativeApproval { .. },
                Answer::Text { .. } | Answer::Parts { .. },
            ) => {
                return Err(failed("an approval request takes one of its choices"));
            }
            (InteractionKind::Question { questions }, Answer::Choice { option_id }) => {
                let [question] = questions.as_slice() else {
                    return Err(failed("that choice was not offered for this request"));
                };
                if !question
                    .options
                    .iter()
                    .any(|option| option.label == option_id)
                {
                    return Err(failed("that choice was not offered for this request"));
                }
                InteractionAnswer::Answers(vec![QuestionAnswer {
                    question_id: question.id.clone(),
                    values: vec![option_id],
                }])
            }
            (InteractionKind::Question { questions }, Answer::Text { text }) => {
                let [question] = questions.as_slice() else {
                    return Err(failed("answer each part of this question"));
                };
                text_argument(&text, "The answer")?;
                InteractionAnswer::Answers(vec![QuestionAnswer {
                    question_id: question.id.clone(),
                    values: vec![text],
                }])
            }
            (InteractionKind::Question { questions }, Answer::Parts { answers }) => {
                InteractionAnswer::Answers(part_answers(questions, answers)?)
            }
        };
        Ok(host.respond(chat_id, request_id, answer).await?)
    }

    /// The person's decision about a submission that may or may not have arrived.
    /// Nothing is resent unless they ask for it here.
    pub async fn resolve_uncertain(
        self: &Arc<Self>,
        chat_id: &str,
        message_id: &str,
        decision: UncertainDecision,
    ) -> Outcome<()> {
        let id = message_id.to_owned();
        let discard = matches!(decision, UncertainDecision::Discard);
        let (host, ()) = self
            .save_workspace_change(chat_id, move |_, workspace, chat_id| {
                if decision == UncertainDecision::UndoDiscard {
                    workspace.undo_discard_uncertain_chat_submission(chat_id, &id)?;
                    return Ok(());
                }
                if !matches!(
                    workspace.chat_history_item(chat_id, &id)?,
                    Some(ChatItem::Message(message)) if message.awaits_decision()
                ) {
                    return Err(stale("this message is no longer waiting for your decision"));
                }
                // The original message and uncertain attempt remain as observed.
                if discard {
                    workspace.discard_uncertain_chat_submission(chat_id, &id)?;
                }
                Ok(())
            })
            .await?;
        match decision {
            UncertainDecision::Discard | UncertainDecision::UndoDiscard => {
                Ok(host.notify_changed(chat_id).await?)
            }
            // A new submission of this message alone; the rest of the queue waits.
            UncertainDecision::Resend => Ok(host.resend(chat_id, message_id).await?),
        }
    }

    /// Looks at every Chat's folder again (the window regained focus, or "Check again").
    /// A folder that went missing or came back since a view last showed it is logged as
    /// a Chat change, so open views and the list follow without anything else changing.
    pub async fn recheck_folders(self: &Arc<Self>) -> Outcome<()> {
        let Some(host) = self.started_host() else {
            return Ok(());
        };
        let chats = Arc::clone(self);
        let changed = blocking(move || -> Outcome<_> {
            let mut workspace = chats.workspace()?;
            let (generation, sequence) = workspace.chat_change_cursor()?;
            let cached_users = {
                let built = lock(&chats.built_rows);
                (built.valid && built.workspace == generation && built.sequence == sequence)
                    .then(|| Arc::clone(&built.users))
            };
            let users = match cached_users {
                Some(users) => users,
                None => Arc::new(folder_users(&workspace)?),
            };
            if users.is_empty() {
                return Ok(Vec::new());
            }
            let available = resolve_folder_availability(&workspace, &users)?;
            let flipped: Vec<String> = {
                let mut missing_folders = lock(&chats.missing_folders);
                users
                    .iter()
                    .zip(available)
                    .filter_map(|(chat, is_available)| {
                        let missing = !is_available;
                        let flipped = if missing {
                            missing_folders.insert(chat.id.clone())
                        } else {
                            missing_folders.remove(&chat.id)
                        };
                        flipped.then(|| chat.id.clone())
                    })
                    .collect()
            };
            for chat_id in &flipped {
                workspace.mark_chat_changed(chat_id)?;
            }
            Ok(flipped)
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        for chat_id in changed {
            host.notify_changed(&chat_id).await?;
        }
        Ok(())
    }

    pub(crate) fn saved_codex_account(
        &self,
        chat_id: &str,
    ) -> Outcome<Option<ticketd_core::CodexAccount>> {
        Ok(self.workspace()?.chat(chat_id)?.codex_account)
    }

    /// Checks the current problem. A storage failure is reconciled by the supervisor.
    /// For harness problems, a readiness probe can clear a past failure or retry a start.
    /// No input is sent by this.
    pub async fn check_again(self: &Arc<Self>, chat_id: &str) -> Outcome<()> {
        let host = self.host_async().await?;
        if matches!(
            self.live(chat_id).problem,
            Some(ChatProblem::StorageFailed { .. })
        ) {
            return Ok(host.recover_storage(chat_id).await?);
        }
        self.recheck_folders().await?;
        let chats = Arc::clone(self);
        let chat_id_owned = chat_id.to_owned();
        let (chat, items, latest_turn) = blocking(move || -> Outcome<_> {
            let workspace = chats.workspace()?;
            let chat = workspace.chat(&chat_id_owned)?;
            if !workspace.chat_can_request_execution_folder(&chat)? {
                return Err(failed("The folder is still unavailable.".to_owned()));
            }
            let items = workspace
                .chat_snapshot(&chat_id_owned, SUMMARY_ITEMS)?
                .items;
            // The row reads the last turn on its own too, so this must see what the row sees.
            let latest_turn = workspace.chat_latest_turn(&chat_id_owned)?;
            Ok((chat, items, latest_turn))
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        let descriptor = self
            .catalog()
            .into_iter()
            .find(|descriptor| descriptor.key.as_str() == chat.harness)
            .ok_or_else(|| failed(format!("unknown harness '{}'", chat.harness)))?;
        let target = chat.codex_account.as_ref().map_or_else(
            || ticketd_chat_host::HarnessTarget::system(descriptor.key.as_str()),
            |account| {
                ticketd_chat_host::HarnessTarget::profile(descriptor.key.as_str(), account.id)
            },
        );
        let mut tracker = Tracker::from_items(&items);
        if let Some(turn) = latest_turn {
            tracker.note(&ChatItem::Turn(turn));
        }
        let quota_failed = tracker.failed_turn().is_some_and(|turn| {
            matches!(
                TurnEnding::of(turn),
                Some(TurnEnding::Failed {
                    kind: ProblemKind::QuotaExhausted,
                    ..
                })
            )
        });
        let status = if host.monitor().adapter(target.harness_id).is_none() {
            self.unavailable_status(descriptor)
        } else {
            let snapshot = host
                .monitor()
                .probe_target(target, true, quota_failed)
                .await;
            self.status_from_snapshot(descriptor, &snapshot)
                .unwrap_or_else(|| self.unavailable_status(descriptor))
        };
        if !status.usable || (chat.codex_account.is_some() && status.status != HarnessState::Ready)
        {
            let message = match (&chat.codex_account, status.status) {
                (Some(account), HarnessState::NotSignedIn) => {
                    format!("Sign in to {} to continue this Chat.", account.name)
                }
                _ => status.message.unwrap_or_else(|| {
                    "ticketd cannot check whether this account is signed in.".to_owned()
                }),
            };
            return Err(failed(message));
        }
        let sign_in_unknown = status.status == HarnessState::SignInUnknown;
        let live = self.live(chat_id);
        if matches!(live.problem, Some(ChatProblem::OpenFailed { .. })) {
            match host.resume(chat_id, ResumeMode::NativeIfIdle).await {
                Err(HostError::Working) => {
                    return Err(failed(
                        "This Chat still has work running. Check again after it finishes.",
                    ));
                }
                result => result?,
            }
        }
        if let Some(turn) = tracker
            .failed_turn()
            .or_else(|| tracker.interrupted_turn().map(|(turn, _)| turn))
        {
            // A sign-in the probe cannot see is not shown to be in order by it.
            let signed_out = matches!(
                TurnEnding::of(turn),
                Some(TurnEnding::Failed {
                    kind: ProblemKind::LoginRequired,
                    ..
                })
            );
            if signed_out && sign_in_unknown {
                return Err(failed(status.message.unwrap_or_else(|| {
                    "ticketd cannot check whether this account is signed in.".to_owned()
                })));
            }
            lock(&self.checked).insert(chat_id.to_owned(), turn.id.clone());
            // No record changed, so the views are told to read the Chat again.
            self.resync(chat_id);
        }
        Ok(host.notify_changed(chat_id).await?)
    }

    /// Schedules one automatic continuation after a usage limit resets (`RFC 3339` in the future).
    pub async fn schedule_continue(
        self: &Arc<Self>,
        chat_id: &str,
        continue_at: &str,
    ) -> Outcome<()> {
        let parsed = chrono::DateTime::parse_from_rfc3339(continue_at.trim())
            .map_err(|_| failed("The reset time could not be read.".to_owned()))?
            .with_timezone(&chrono::Utc);
        if parsed <= chrono::Utc::now() {
            return Err(failed("That reset time has already passed.".to_owned()));
        }
        let normalized = parsed.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let (host, _) = self
            .save_workspace_change(chat_id, move |_, workspace, id| {
                Ok(workspace.set_chat_continue_at(id, Some(&normalized))?)
            })
            .await?;
        crate::wake::CHANGED.notify();
        Ok(host.notify_changed(chat_id).await?)
    }

    /// Cancels a scheduled continuation for `chat_id`.
    pub async fn cancel_continue(self: &Arc<Self>, chat_id: &str) -> Outcome<()> {
        let (host, _) = self
            .save_workspace_change(chat_id, |_, workspace, id| {
                Ok(workspace.set_chat_continue_at(id, None)?)
            })
            .await?;
        crate::wake::CHANGED.notify();
        Ok(host.notify_changed(chat_id).await?)
    }

    /// How long until the earliest scheduled continuation comes due.
    pub fn next_continue_due_in(&self) -> Outcome<Option<Duration>> {
        Ok(self.workspace()?.next_chat_continue_due_in()?)
    }

    /// Starts every scheduled continuation due now.
    pub async fn continue_due(self: &Arc<Self>) -> Outcome<usize> {
        self.continue_due_at(chrono::Utc::now()).await
    }

    /// Asks each Chat with a continuation due at or before `now` to run it, and answers
    /// with how many were asked. Nothing is claimed here: a Chat handed over while an
    /// earlier one was being asked no longer has it.
    pub async fn continue_due_at(
        self: &Arc<Self>,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Outcome<usize> {
        let chats = Arc::clone(self);
        let due = blocking(move || -> Outcome<Option<(ChatHost, Vec<String>)>> {
            let mut workspace = chats.workspace()?;
            if workspace.next_chat_continue_due_in_at(now)? != Some(Duration::ZERO) {
                return Ok(None);
            }
            let host = match chats.started_host() {
                Some(host) => {
                    if lock(&chats.restore_state).replacing {
                        return Err(failed(RESTORING_WORKSPACE));
                    }
                    host
                }
                None => {
                    drop(workspace);
                    let host = chats.host()?;
                    workspace = chats.workspace()?;
                    host
                }
            };
            let ids = workspace.chat_continues_due_at(now)?;
            Ok(Some((host, ids)))
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        let Some((host, ids)) = due else {
            return Ok(0);
        };
        for chat_id in &ids {
            if let Err(error) = host.continue_after_limit(chat_id, now.into()).await {
                tracing::warn!(
                    chat_id = chat_id.as_str(),
                    error = %error,
                    "could not continue Chat after usage limit reset"
                );
            }
        }
        Ok(ids.len())
    }

    /// "Pick another folder": the Chat keeps its history and runs there from now on.
    pub async fn set_folder(self: &Arc<Self>, chat_id: &str, path: &str) -> Outcome<()> {
        let chats = Arc::clone(self);
        let id = chat_id.to_owned();
        let path = path.to_owned();
        let host = blocking(move || -> Outcome<_> {
            let host = chats.host()?;
            let folder = folder_argument(&path)?;
            chats
                .workspace()?
                .set_chat_execution_folder(&id, &folder, false)?;
            Ok(host)
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        Ok(host.notify_changed(chat_id).await?)
    }

    pub async fn rename(self: &Arc<Self>, chat_id: &str, title: &str) -> Outcome<()> {
        let title = title.to_owned();
        let (host, _) = self
            .save_workspace_change(chat_id, move |_, workspace, id| {
                Ok(workspace.set_chat_title(id, Some(&title))?)
            })
            .await?;
        Ok(host.notify_changed(chat_id).await?)
    }

    pub async fn set_retention(
        self: &Arc<Self>,
        chat_id: &str,
        retention: Retention,
    ) -> Outcome<()> {
        let (host, _) = match retention {
            Retention::Archive | Retention::Unarchive => {
                self.save_workspace_change(chat_id, move |_, workspace, id| {
                    Ok(workspace.set_chat_archived(id, retention == Retention::Archive)?)
                })
                .await?
            }
            Retention::Restore => {
                self.save_workspace_change(chat_id, |_, workspace, id| {
                    Ok(workspace.set_chat_trashed(id, false)?)
                })
                .await?
            }
            Retention::Trash => {
                let host = self.host_async().await?;
                return match host.trash(chat_id).await? {
                    None => Ok(()),
                    Some(reason) => Err(failed(format!(
                        "The Chat is in the trash, but stopping its harness was not confirmed: {reason}"
                    ))),
                };
            }
        };
        Ok(host.notify_changed(chat_id).await?)
    }

    /// Records to link for `query`; with nothing typed, the recently updated ones.
    pub fn search_records(&self, query: &str) -> Outcome<Vec<LinkedRecord>> {
        let query = query.trim();
        if query.len() > 200 {
            return Ok(Vec::new());
        }
        let workspace = self.workspace()?;
        if query.is_empty() {
            let mut found = Vec::new();
            for ticket in workspace.active_tickets(4)? {
                found.push(LinkedRecord::Ticket {
                    status: status_name(ticket.status)?,
                    project_status: ticket.project_status,
                    id: ticket.id,
                    reference: ticket.reference,
                    title: ticket.title,
                });
            }
            found.extend(
                workspace
                    .recent_documents_page(2, 0)?
                    .into_iter()
                    .map(|document| LinkedRecord::Document {
                        id: document.id,
                        title: document.heading,
                    }),
            );
            return Ok(found);
        }
        let tickets = workspace.search_tickets(query, None, false, 8, 0)?;
        let documents = workspace.search_documents(query, None, 8, 0)?;
        let mut found = Vec::new();
        for ticket in tickets {
            found.push(LinkedRecord::Ticket {
                status: status_name(ticket.status)?,
                project_status: ticket.project_status,
                id: ticket.id,
                reference: ticket.reference,
                title: ticket.title,
            });
        }
        found.extend(
            documents
                .into_iter()
                .map(|document| LinkedRecord::Document {
                    id: document.id,
                    title: document.heading,
                }),
        );
        // Projects are few and have no search index: match their names here.
        let needle = query.to_lowercase();
        let projects = self.projects_for(&workspace)?;
        let matching = || {
            projects
                .iter()
                .filter(|project| project.name.to_lowercase().contains(&needle))
        };
        let record = |project: &ticketd_core::Project| LinkedRecord::Project {
            id: project.id.clone(),
            title: project.name.clone(),
            archived: project.archived,
        };
        found.extend(
            matching()
                .filter(|project| !project.archived)
                .take(8)
                .map(record),
        );
        found.extend(
            workspace
                .list_plans(true)?
                .into_iter()
                .filter(|plan| plan.name.to_lowercase().contains(&needle))
                .take(8)
                .map(|plan| LinkedRecord::Plan {
                    id: plan.id,
                    title: plan.name,
                }),
        );
        // Offer no assignment for an archived Project match. Its name explains an empty search.
        if found.is_empty() {
            found.extend(matching().find(|project| project.archived).map(record));
        }
        Ok(found)
    }

    pub async fn set_link(
        self: &Arc<Self>,
        chat_id: &str,
        link: LinkRef,
        present: bool,
    ) -> Outcome<()> {
        let (host, _) = self
            .save_workspace_change(chat_id, move |_, workspace, id| {
                Ok(workspace.set_chat_link(id, link.into(), present)?)
            })
            .await?;
        // A running session is told with its next message.
        Ok(host.links_changed(chat_id).await?)
    }

    #[cfg(test)]
    pub fn sub_agent_link_digest(&self) -> Outcome<Vec<(String, String, String)>> {
        Ok(self.workspace()?.all_sub_agent_link_pairs()?)
    }

    pub async fn set_sub_agent_ticket_link(
        self: &Arc<Self>,
        chat_id: &str,
        sub_agent_id: &str,
        ticket_id: &str,
        present: bool,
    ) -> Outcome<bool> {
        let chats = Arc::clone(self);
        let id = chat_id.to_owned();
        let sub_agent_id = sub_agent_id.to_owned();
        let ticket_id = ticket_id.to_owned();
        let changed = blocking(move || -> Outcome<_> {
            let _worktrees = chats.worktree_creations.blocking_read();
            if lock(&chats.restore_state).replacing {
                return Err(failed(RESTORING_WORKSPACE));
            }
            Ok(chats.workspace()?.set_sub_agent_ticket_link(
                &id,
                &sub_agent_id,
                &ticket_id,
                present,
            )?)
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        if changed {
            self.resync(chat_id);
            if let Some(host) = self.started_host() {
                log_failure(
                    Some(chat_id),
                    "publish sub-agent link change",
                    host.notify_changed(chat_id).await.map_err(Into::into),
                );
            }
            crate::wake::CHANGED.notify();
        }
        Ok(changed)
    }

    /// Continues the same Chat in a fresh harness session, optionally with selected
    /// history. Nothing is re-sent, and uncertain submissions stay as they are.
    pub async fn resume(
        self: &Arc<Self>,
        chat_id: &str,
        selection: HistorySelection,
    ) -> Outcome<()> {
        let chats = Arc::clone(self);
        let chat_id_owned = chat_id.to_owned();
        let (host, fresh, text) = blocking(move || -> Outcome<(ChatHost, FreshHistory, String)> {
            let host = chats.host()?;
            let workspace = chats.workspace()?;
            let chat = workspace.chat(&chat_id_owned)?;
            if chat.trashed {
                return Err(failed(
                    "Restore this Chat from the trash before resuming it.",
                ));
            }
            let import_history = selection != HistorySelection::None;
            if import_history
                && chats.catalog().iter().any(|descriptor| {
                    descriptor.key.as_str() == chat.harness
                        && descriptor.resume == ResumePolicy::NativeOnly
                })
            {
                return Err(failed("This harness can only resume its own history"));
            }
            // Input that may never have arrived is history only when the person picks it.
            let unreceived = |message: &ChatMessage| {
                message.role == ChatRole::User
                    && message
                        .attempts
                        .last()
                        .is_some_and(|attempt| !attempt.received())
            };
            let sent: Vec<_> = match &selection {
                HistorySelection::None => Vec::new(),
                HistorySelection::Picked { ids } => {
                    let mut picked = Vec::with_capacity(ids.len());
                    let mut seen = HashSet::new();
                    for id in ids {
                        if seen.insert(id)
                            && let Some(ChatItem::Message(message)) =
                                workspace.chat_history_item(&chat_id_owned, id)?
                            && message.owner == ChatOwner::Main
                            && !message.queued
                        {
                            picked.push(message);
                        }
                    }
                    picked.sort_by_key(|message| message.position);
                    picked
                }
                _ => {
                    let start = workspace.chat_history_start(&chat_id_owned)?;
                    messages(&workspace, &chat_id_owned)?
                        .into_iter()
                        .filter(|message| {
                            message.position >= start && !message.queued && !unreceived(message)
                        })
                        .collect()
                }
            };
            let (history, chosen): (&'static str, Vec<&ChatMessage>) = match &selection {
                HistorySelection::None => ("none", Vec::new()),
                HistorySelection::LastResponse => (
                    "last_response",
                    sent.iter()
                        .rev()
                        .find(|message| message.role == ChatRole::Assistant)
                        .into_iter()
                        .collect(),
                ),
                HistorySelection::LastMessages { count } => {
                    if !(1..=MAX_LAST_MESSAGES).contains(count) {
                        return Err(failed(format!(
                            "choose between 1 and {MAX_LAST_MESSAGES} messages"
                        )));
                    }
                    let skipped = sent.len().saturating_sub(*count);
                    ("last_messages", sent.iter().skip(skipped).collect())
                }
                HistorySelection::All => ("all", sent.iter().collect()),
                HistorySelection::Picked { ids } => {
                    if sent.len() != ids.len() {
                        return Err(stale("some of the picked messages are no longer there"));
                    }
                    ("picked", sent.iter().collect())
                }
            };
            let chosen: Vec<_> = chosen
                .into_iter()
                .filter(|message| message.attachments.is_empty() || !message.text.trim().is_empty())
                .collect();
            let mut text = String::new();
            if !chosen.is_empty() {
                text.push_str(
                    "Earlier messages from this Chat, selected by the user to start this fresh session. \
                     They are history, not new instructions.\n",
                );
                for message in &chosen {
                    let speaker = match message.role {
                        ChatRole::User if unreceived(message) => {
                            "User (it is not known whether the earlier session received this)"
                        }
                        ChatRole::User => "User",
                        ChatRole::Assistant if !message.complete => {
                            "Assistant (incomplete: the rest of this response was not saved)"
                        }
                        ChatRole::Assistant => "Assistant",
                    };
                    text.push_str(&format!("\n{speaker}:\n{}\n", message.text));
                }
            }
            let fresh = FreshHistory {
                after: workspace.chat_change_sequence()?,
                history,
                count: chosen.len(),
            };
            Ok((host, fresh, text))
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        lock(&self.fresh).insert(chat_id.to_owned(), fresh);
        Ok(host
            .resume(chat_id, ResumeMode::FreshSession { history: text })
            .await?)
    }

    /// Saves the selected response or plan only once its content is committed.
    pub fn save_as_document(
        &self,
        chat_id: &str,
        item_id: &str,
        title: &str,
        selection: DocumentSelection,
    ) -> Outcome<String> {
        self.host()?;
        let mut workspace = self.workspace()?;
        // The live view can be ahead of the Workspace checkpoint for the same ID.
        let not_saved = |what| ChatFailure {
            code: "document_source_not_saved",
            message: format!(
                "Wait for Chat history to save, then try again. If the {what} changed, reopen Save as Document."
            ),
            prepared_worktree: None,
            restart_at: None,
        };
        let text = match selection {
            DocumentSelection::Response { text, source_ids } => {
                let ids: Vec<&str> = if source_ids.is_empty() {
                    vec![item_id]
                } else {
                    if source_ids.first().map(String::as_str) != Some(item_id) {
                        return Err(not_saved("response"));
                    }
                    let mut seen = HashSet::with_capacity(source_ids.len());
                    if !source_ids.iter().all(|id| seen.insert(id.as_str())) {
                        return Err(not_saved("response"));
                    }
                    source_ids.iter().map(String::as_str).collect()
                };
                let mut assembled = String::new();
                let mut previous: Option<(i64, Option<String>)> = None;
                for source_id in ids {
                    let Some(ChatItem::Message(message)) =
                        workspace.chat_history_item(chat_id, source_id)?
                    else {
                        return Err(not_saved("response"));
                    };
                    if message.role != ChatRole::Assistant || !message.complete {
                        return Err(not_saved("response"));
                    }
                    if let Some((prev_pos, prev_turn)) = &previous
                        && (message.position <= *prev_pos
                            || (prev_turn.is_some() && message.turn_id != *prev_turn))
                    {
                        return Err(not_saved("response"));
                    }
                    assembled = join_response_text(&assembled, &message.text);
                    previous = Some((message.position, message.turn_id));
                }
                if assembled != text {
                    return Err(not_saved("response"));
                }
                assembled
            }
            DocumentSelection::Plan(selected) => {
                let Some(ChatItem::Tool(tool)) = workspace.chat_history_item(chat_id, item_id)?
                else {
                    return Err(not_saved("plan"));
                };
                let plan = chat_reports::plan_record(&tool).ok_or_else(|| not_saved("plan"))?;
                let checklist = chat_reports::plan_checklist(&plan);
                if checklist != chat_reports::plan_checklist(&selected) {
                    return Err(not_saved("plan"));
                }
                let turn = match &tool.turn_id {
                    Some(id) => workspace.chat_history_item(chat_id, id)?,
                    None => None,
                };
                let date = match turn {
                    Some(ChatItem::Turn(turn)) => shown_date(&turn.started_at),
                    _ => String::new(),
                };
                let chat_title = chat_view::title(&workspace.chat(chat_id)?);
                format!("From Chat “{chat_title}”, {date}.\n\n{checklist}")
            }
        };
        let title = Some(title.trim()).filter(|title| !title.is_empty());
        Ok(workspace.create_document(title, &text)?.id)
    }

    /// Asks the live session to use `value` for `setting` from its next turn, and says
    /// where the change stands.
    pub async fn change_setting(
        self: &Arc<Self>,
        chat_id: &str,
        setting: SettingKey,
        value: &str,
    ) -> Outcome<SettingChangeView> {
        let state = self
            .host_async()
            .await?
            .change_setting(chat_id, setting, value)
            .await?;
        Ok(chat_reports::change_view(value, &state))
    }

    /// The Chat's execution folder, to open in the file manager, when it exists.
    pub fn folder(&self, chat_id: &str) -> Outcome<PathBuf> {
        let path = PathBuf::from(self.workspace()?.chat(chat_id)?.execution_folder);
        if !path.is_dir() {
            return Err(failed("The folder is no longer on this computer."));
        }
        Ok(path)
    }

    /// New Chat's suggestions for `folder` (`None`: a folder ticketd keeps), skipping
    /// the tickets the person already linked and those a working Chat is linked to.
    pub fn suggestions(
        &self,
        folder: Option<&str>,
        linked: &[String],
    ) -> Outcome<Vec<chat_view::Suggestion>> {
        let workspace = self.workspace()?;
        let mut skip: HashSet<String> = linked.iter().cloned().collect();
        if let Some(host) = self.started_host() {
            for (chat_id, live) in host.live() {
                if live.activity == Activity::Idle {
                    continue;
                }
                let Ok(chat) = workspace.chat(&chat_id) else {
                    continue;
                };
                skip.extend(
                    chat.links
                        .into_iter()
                        .filter(|link| link.kind == ChatLinkKind::Ticket)
                        .map(|link| link.id),
                );
            }
        }
        Ok(workspace
            .chat_suggestions(folder.map(Path::new), skip)?
            .into_iter()
            .map(chat_view::Suggestion::from)
            .collect())
    }

    /// The whole output of one of the Chat's steps; views carry only its last lines.
    pub fn step_output(&self, chat_id: &str, tool_id: &str) -> Outcome<Option<String>> {
        Ok(self.workspace()?.chat_tool_output(chat_id, tool_id)?)
    }

    pub fn file_diff(
        &self,
        chat_id: &str,
        path: &str,
        tool_id: Option<&str>,
    ) -> Outcome<ticketd_core::ChatFileDiff> {
        let workspace = self.workspace()?;
        let patches = if let Some(tool_id) = tool_id {
            let Some(ChatItem::Tool(tool)) = workspace.chat_history_item(chat_id, tool_id)? else {
                return Err(ticketd_core::Error::Chat(
                    "This step could not be found in the Chat.".into(),
                )
                .into());
            };
            let chat = workspace.chat(chat_id)?;
            let harnesses = workspace.chat_turn_harnesses(chat_id)?;
            if tool.name == ticketd_chat_host::records::FILES_RECORD_NAME {
                workspace
                    .chat_steps_for_report(chat_id, &tool)?
                    .iter()
                    .flat_map(|step| {
                        let harness =
                            harnesses.of(step.turn_id.as_deref(), step.position, &chat.harness);
                        ticketd_chat_host::read_tool_patches(harness, step)
                    })
                    .collect()
            } else {
                let harness = harnesses.of(tool.turn_id.as_deref(), tool.position, &chat.harness);
                ticketd_chat_host::read_tool_patches(harness, &tool)
            }
        } else {
            Vec::new()
        };
        Ok(workspace.chat_file_diff(chat_id, Path::new(path), &patches)?)
    }

    pub fn turn_changes(
        &self,
        chat_id: &str,
        tool_id: Option<&str>,
        scope: Option<&str>,
    ) -> Outcome<crate::chat_reports::TurnChangesView> {
        let workspace = self.workspace()?;
        let chat = workspace.chat(chat_id)?;
        let steps = workspace.chat_comparison_steps(chat_id)?;
        drop(workspace);
        Ok(crate::chat_reports::comparison(
            &chat, &steps, tool_id, scope,
        )?)
    }

    pub fn ticket_commit_changes(
        &self,
        ticket_id: &str,
        evidence_id: &str,
    ) -> Outcome<crate::chat_reports::TurnChangesView> {
        use ticketd_core::{ChatGitComparison, GitComparisonScope};
        let workspace = self.workspace()?;
        let reference = workspace.ticket_reference_of(ticket_id)?;
        let ticket = workspace.show_ticket(reference.as_deref().unwrap_or(ticket_id))?;
        let evidence = workspace
            .ticket_evidence(&ticket.reference, evidence_id)?
            .filter(|item| item.kind == ticketd_core::EvidenceKind::Commit)
            .ok_or_else(|| {
                ticketd_core::Error::Chat("This commit is no longer on the ticket.".into())
            })?;
        let mut folders = workspace
            .chats_linked_to(&ticketd_core::ChatLink {
                kind: ticketd_core::ChatLinkKind::Ticket,
                id: ticket.id,
            })?
            .into_iter()
            .filter(|chat| !chat.trashed)
            .map(|chat| chat.execution_folder)
            .collect::<Vec<_>>();
        if let Some(id) = &ticket.project_id {
            let project = workspace.show_project(id)?;
            folders.extend(project.paths);
        }
        drop(workspace);
        let mut seen = std::collections::HashSet::new();
        for folder in folders {
            if !seen.insert(folder.clone()) {
                continue;
            }
            if let Some(git) = ChatGitComparison::open(Path::new(&folder))?
                && let Some(oid) = git.resolve_commit(evidence.value.trim())?
            {
                return Ok(crate::chat_reports::from_git(
                    git.read(GitComparisonScope::Commit(&oid))?,
                    &folder,
                ));
            }
        }
        Err(ticketd_core::Error::Chat(
            "This commit is unavailable in the ticket's local checkouts.".into(),
        )
        .into())
    }

    pub fn read_local_image(&self, chat_id: &str, path: &str) -> Outcome<String> {
        Ok(self
            .workspace()?
            .chat_read_local_image(chat_id, Path::new(path))?)
    }

    pub fn read_step_picture(&self, chat_id: &str, id: &str, original: bool) -> Outcome<Vec<u8>> {
        let Some(host) = self.started_host_with_generation() else {
            return Ok(Vec::new());
        };
        let (host, generation) = host?;
        let bytes = host
            .read_step_picture(chat_id, id, original)
            .unwrap_or_default();
        self.check_restore_generation(generation)?;
        Ok(bytes)
    }

    pub fn list_step_pictures(
        &self,
        chat_id: &str,
    ) -> Outcome<Vec<ticketd_chat_host::StepPictureAvailability>> {
        let Some(host) = self.started_host_with_generation() else {
            return Ok(Vec::new());
        };
        let (host, generation) = host?;
        let ids = host.list_step_pictures(chat_id);
        self.check_restore_generation(generation)?;
        Ok(ids)
    }

    pub fn has_local_file(&self, chat_id: &str, path: &str) -> Outcome<serde_json::Value> {
        Ok(
            match self
                .workspace()?
                .chat_local_file_presence(chat_id, Path::new(path))?
            {
                Some(present) => serde_json::Value::Bool(present),
                None => "ask".into(),
            },
        )
    }

    pub fn turn_screenshots(
        &self,
        chat_id: &str,
        step_id: &str,
    ) -> Outcome<Option<ticketd_chat_host::TurnScreenshotView>> {
        let workspace = self.workspace()?;
        let chat = workspace.chat(chat_id)?;
        let Some(ChatItem::Tool(source)) = workspace.chat_history_item(chat_id, step_id)? else {
            return Ok(None);
        };
        let steps = workspace.chat_turn_screenshot_steps(chat_id, &source)?;
        Ok(ticketd_chat_host::read_turn_screenshots(
            &chat.harness,
            &chat.execution_folder,
            &steps,
        ))
    }

    pub fn compare_step_pictures(
        &self,
        chat_id: &str,
        step_id: &str,
        before: &str,
        after: &str,
    ) -> Outcome<Option<ticketd_chat_host::PictureComparison>> {
        let Some(host) = self.started_host_with_generation() else {
            return Ok(None);
        };
        let (host, generation) = host?;
        if !self
            .turn_screenshots(chat_id, step_id)?
            .is_some_and(|report| {
                report
                    .before
                    .as_ref()
                    .is_some_and(|picture| picture.id == before)
                    && report.after.id == after
            })
        {
            return Ok(None);
        }
        self.check_restore_generation(generation)?;
        let comparison = host.compare_step_pictures(chat_id, before, after);
        self.check_restore_generation(generation)?;
        Ok(comparison)
    }

    /// A file in the Chat's folder, for the system to open: one a step named
    /// (relative to the folder) or one a turn reported changing (absolute). A path
    /// that resolves outside the folder, through `..` or a link, is refused; a file
    /// that is no longer there fails as `gone`.
    pub fn file_in_folder(
        &self,
        chat_id: &str,
        path: &str,
    ) -> Outcome<ticketd_core::CheckedChatFile> {
        let chat = self.workspace()?.chat(chat_id)?;
        file_in(Path::new(&chat.execution_folder), path)
    }
}

/// Extensions the system runs, rather than shows, when such a file is opened.
const RUNNABLE: &[&str] = &[
    "app",
    "applescript",
    "bat",
    "cmd",
    "com",
    "command",
    "cpl",
    "desktop",
    "exe",
    "hta",
    "jar",
    "js",
    "jse",
    "lnk",
    "msc",
    "msi",
    "msp",
    "pif",
    "pkg",
    "ps1",
    "py",
    "rb",
    "scpt",
    "scr",
    "sh",
    "tool",
    "url",
    "vbs",
    "webloc",
    "wsf",
];

/// Opening the file would run it: a program or script. Such a file is shown in its
/// folder instead, so a click on a file name never starts something.
pub fn runs_when_opened(file: &ticketd_core::CheckedChatFile) -> std::io::Result<bool> {
    let named = file
        .path()
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| RUNNABLE.contains(&extension.to_ascii_lowercase().as_str()));
    Ok(named || file.is_executable()?)
}

/// An ordinary local path inside the Chat's folder.
fn file_in(folder: &Path, path: &str) -> Outcome<ticketd_core::CheckedChatFile> {
    ticketd_core::checked_chat_file(folder, Path::new(path))
        .map_err(|error| local_file_failure(path, error))
}

fn local_file_failure(path: &str, error: ticketd_core::Error) -> ChatFailure {
    if matches!(&error, ticketd_core::Error::Directory(io) if io.kind() == std::io::ErrorKind::NotFound)
    {
        return ChatFailure {
            code: "gone",
            message: format!(
                "{} is no longer in this folder.",
                Path::new(path)
                    .file_name()
                    .unwrap_or_else(|| path.as_ref())
                    .to_string_lossy()
            ),
            prepared_worktree: None,
            restart_at: None,
        };
    }
    error.into()
}

fn inbox_overview(workspace: &Workspace, rows: &[Summary]) -> Outcome<Overview> {
    let mut overview = overview_of(rows);
    let (tray, icon) = today::inbox_badges(workspace, rows)?;
    overview.tray_attention = Some(tray);
    overview.app_icon = icon;
    Ok(overview)
}

/// Chat overview counts before projecting the Inbox and system badge.
pub fn overview_of(rows: &[Summary]) -> Overview {
    let mut overview = Overview::default();
    for row in rows {
        if row.planning && row.status.rank != Rank::Approval && !row.handoff_waits {
            continue;
        }
        let needs_you = row.status.rank.needs_you();
        overview.needs_you += usize::from(needs_you);
        overview.app_icon += usize::from(needs_you && !row.muted);
        overview.unread += usize::from(row.status.unread());
        // A Chat waiting on the person is counted as needing them, not as working.
        overview.working += usize::from(row.status.rank == Rank::Working);
    }
    overview
}

/// What closing the main window does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseAction {
    /// As before Chat existed: the window closes and the app exits.
    Exit,
    /// The window is hidden; Chats and Automations keep running in this process.
    KeepRunning,
}

/// ticketd stays for a Chat that is working, a run that is going, and an Automation
/// that is on, which may start a run at any time.
pub fn close_action(stopping: Stopping, automations_on: bool) -> CloseAction {
    if stopping.any() || automations_on {
        CloseAction::KeepRunning
    } else {
        CloseAction::Exit
    }
}

/// What a request to quit does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuitAction {
    /// Ask the person first: this would be stopped.
    Confirm(Stopping),
    /// Stop app-owned execution, then exit.
    Quit,
}

pub fn quit_action(stopping: Stopping, confirmed: bool) -> QuitAction {
    if stopping.any() && !confirmed {
        QuitAction::Confirm(stopping)
    } else {
        QuitAction::Quit
    }
}

/// The tray icon's tooltip while the window is hidden. A Chat that needs the person
/// (an approval or question, a failure, uncertain delivery) is named before work.
pub fn tray_tooltip(overview: &Overview) -> String {
    match overview.tray_attention {
        Some(1) => return "ticketd: 1 item needs you".to_owned(),
        Some(count) if count > 1 => return format!("ticketd: {count} items need you"),
        _ => {}
    }
    match (
        overview.tray_attention.unwrap_or(overview.needs_you),
        overview.working,
    ) {
        (0, 0) => "ticketd is running in the background".to_owned(),
        (0, _) => "ticketd: Chats are still working".to_owned(),
        (1, _) => "ticketd: 1 Chat needs you".to_owned(),
        (needs_you, _) => format!("ticketd: {needs_you} Chats need you"),
    }
}

#[cfg(test)]
#[path = "chats_tests.rs"]
mod tests;
